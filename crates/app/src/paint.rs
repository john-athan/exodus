//! Drawing primitives for the chrome: everything goes into a scene item list.

use crate::theme::Theme;
use exodus_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Shift, Stroke,
    TextMetrics, TextRun, VAlign,
};

const KAPPA: f64 = 0.552_284_749_8;

pub fn run(text: &str, family: FontFamily, size: f64, bold: bool, color: Color) -> TextRun {
    TextRun {
        text: text.to_string(),
        family,
        size,
        bold,
        italic: false,
        underline: false,
        shift: Shift::None,
        color,
    }
}

pub fn sans(text: &str, size: f64, bold: bool, color: Color) -> TextRun {
    run(text, FontFamily::Sans, size, bold, color)
}

pub fn mono(text: &str, size: f64, color: Color) -> TextRun {
    run(text, FontFamily::Mono, size, false, color)
}

pub fn stroke(color: Color, width: f64) -> Stroke {
    Stroke {
        color,
        width,
        dash: Vec::new(),
        cap: LineCap::Butt,
        join: LineJoin::Miter,
    }
}

pub fn with_alpha(c: Color, a: f64) -> Color {
    Color {
        a: (f64::from(c.a) * a).round().clamp(0.0, 255.0) as u8,
        ..c
    }
}

pub fn inset(r: Rect, d: f64) -> Rect {
    Rect {
        x: r.x + d,
        y: r.y + d,
        width: (r.width - 2.0 * d).max(0.0),
        height: (r.height - 2.0 * d).max(0.0),
    }
}

fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

pub fn rect_path(r: Rect) -> Vec<PathCommand> {
    vec![
        PathCommand::MoveTo(pt(r.x, r.y)),
        PathCommand::LineTo(pt(r.x + r.width, r.y)),
        PathCommand::LineTo(pt(r.x + r.width, r.y + r.height)),
        PathCommand::LineTo(pt(r.x, r.y + r.height)),
        PathCommand::Close,
    ]
}

pub fn round_path(r: Rect, rad: f64) -> Vec<PathCommand> {
    let k = rad.min(r.width / 2.0).min(r.height / 2.0).max(0.0);
    if k == 0.0 {
        return rect_path(r);
    }
    let c = k * KAPPA;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.width, r.y + r.height);
    vec![
        PathCommand::MoveTo(pt(x0 + k, y0)),
        PathCommand::LineTo(pt(x1 - k, y0)),
        PathCommand::CubicTo(pt(x1 - k + c, y0), pt(x1, y0 + k - c), pt(x1, y0 + k)),
        PathCommand::LineTo(pt(x1, y1 - k)),
        PathCommand::CubicTo(pt(x1, y1 - k + c), pt(x1 - k + c, y1), pt(x1 - k, y1)),
        PathCommand::LineTo(pt(x0 + k, y1)),
        PathCommand::CubicTo(pt(x0 + k - c, y1), pt(x0, y1 - k + c), pt(x0, y1 - k)),
        PathCommand::LineTo(pt(x0, y0 + k)),
        PathCommand::CubicTo(pt(x0, y0 + k - c), pt(x0 + k - c, y0), pt(x0 + k, y0)),
        PathCommand::Close,
    ]
}

pub fn circle_path(c: Point, r: f64) -> Vec<PathCommand> {
    round_path(
        Rect {
            x: c.x - r,
            y: c.y - r,
            width: 2.0 * r,
            height: 2.0 * r,
        },
        r,
    )
}

/// Collects the items of one frame.
pub struct Painter<'a> {
    pub items: Vec<Item>,
    /// Item ranges that are figure content, drawn in the document's own fonts.
    pub doc: Vec<std::ops::Range<usize>>,
    pub pages: Vec<crate::pagecache::Drawing>,
    pub th: Theme,
    pub metrics: &'a dyn TextMetrics,
}

impl<'a> Painter<'a> {
    pub fn new(th: Theme, metrics: &'a dyn TextMetrics) -> Painter<'a> {
        Painter {
            items: Vec::new(),
            doc: Vec::new(),
            pages: Vec::new(),
            th,
            metrics,
        }
    }

    /// Vertical extent of an inspector, including text and the bottom
    /// edges of controls. Content inside a clip can't move its parent.
    pub fn panel_height(&self, start: usize, top: f64) -> f64 {
        let mut bottom = top;
        let mut depth = 0;
        for i in &self.items[start..] {
            match i {
                Item::PushClip(r) => {
                    if depth == 0 {
                        bottom = bottom.max(r.y + r.height);
                    }
                    depth += 1;
                }
                Item::PopClip => depth -= 1,
                _ if depth > 0 => (),
                Item::Text { at, runs, .. } => {
                    let h = runs.iter().map(|r| r.size).fold(0., f64::max);
                    bottom = bottom.max(at.y + h * 0.65);
                }
                Item::Path { commands, .. } => {
                    for command in commands {
                        match *command {
                            PathCommand::MoveTo(p)
                            | PathCommand::LineTo(p)
                            | PathCommand::CubicTo(_, _, p) => bottom = bottom.max(p.y),
                            PathCommand::Close => (),
                        }
                    }
                }
                Item::Image { rect, .. } => bottom = bottom.max(rect.y + rect.height),
            }
        }
        bottom - top + 20.
    }

    pub fn path(
        &mut self,
        commands: Vec<PathCommand>,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    ) {
        if commands.is_empty() {
            return;
        }
        self.items.push(Item::Path {
            commands,
            stroke,
            fill,
        });
    }

    pub fn fill(&mut self, r: Rect, c: Color) {
        if r.width > 0.0 && r.height > 0.0 {
            self.path(rect_path(r), Some(c), None);
        }
    }

    pub fn round(&mut self, r: Rect, rad: f64, fill: Option<Color>, border: Option<Color>) {
        // A 1 pt border sits on the half pixel inside the rectangle, so it stays crisp.
        match border {
            Some(b) => {
                let ir = inset(r, 0.5);
                self.path(
                    round_path(ir, (rad - 0.5).max(0.0)),
                    fill,
                    Some(stroke(b, 1.0)),
                );
            }
            None => self.path(round_path(r, rad), fill, None),
        }
    }

    pub fn circle(&mut self, c: Point, r: f64, fill: Option<Color>, line: Option<Stroke>) {
        self.path(circle_path(c, r), fill, line);
    }

    /// A horizontal hairline at `y` (top edge of the 1 pt line).
    pub fn hline(&mut self, x0: f64, x1: f64, y: f64, c: Color) {
        self.fill(
            Rect {
                x: x0,
                y,
                width: x1 - x0,
                height: 1.0,
            },
            c,
        );
    }

    pub fn vline(&mut self, x: f64, y0: f64, y1: f64, c: Color) {
        self.fill(
            Rect {
                x,
                y: y0,
                width: 1.0,
                height: y1 - y0,
            },
            c,
        );
    }

    pub fn line(&mut self, a: Point, b: Point, s: Stroke) {
        self.path(
            vec![PathCommand::MoveTo(a), PathCommand::LineTo(b)],
            None,
            Some(s),
        );
    }

    pub fn runs(&mut self, x: f64, y: f64, runs: Vec<TextRun>, h: HAlign) {
        if runs.iter().all(|r| r.text.is_empty()) {
            return;
        }
        self.items.push(Item::Text {
            at: pt(x, y),
            runs,
            h,
            v: VAlign::Middle,
            rotation: 0.0,
        });
    }

    /// One line of sans text, vertically centred on `y`.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, x: f64, y: f64, s: &str, size: f64, bold: bool, c: Color, h: HAlign) {
        self.runs(x, y, vec![sans(s, size, bold, c)], h);
    }

    pub fn width(&self, r: &TextRun) -> f64 {
        self.metrics.width(r)
    }

    pub fn text_width(&self, s: &str, size: f64, bold: bool) -> f64 {
        self.metrics.width(&sans(s, size, bold, self.th.text))
    }

    /// `r`'s text cut with an ellipsis so that it is at most `max` points wide.
    pub fn fit_run(&self, mut r: TextRun, max: f64) -> TextRun {
        r.text = fit_text(self.metrics, &r, max);
        r
    }

    /// Figure items scaled by `s` and moved by (`ox`, `oy`), marked as document text.
    pub fn document(&mut self, items: &[Item], s: f64, ox: f64, oy: f64) {
        let start = self.items.len();
        place(items, s, ox, oy, &mut self.items);
        self.doc.push(start..self.items.len());
    }

    /// Figure items already placed (by [`place`]), drawn in the document's own fonts.
    pub fn document_placed(&mut self, placed: &[Item]) {
        let start = self.items.len();
        self.items.extend_from_slice(placed);
        self.doc.push(start..self.items.len());
    }

    pub fn clip(&mut self, r: Rect) {
        self.items.push(Item::PushClip(r));
    }

    pub fn unclip(&mut self) {
        self.items.push(Item::PopClip);
    }

    /// Cut out the part hidden behind opaque paper. Filling the whole
    /// page for every shadow pass can cost more than drawing the UI.
    pub fn shadow_pass(&mut self, r: Rect, radius: f64, ink: Color, inside: Rect) {
        if inside.width <= 48. || inside.height <= 48. {
            self.round(r, radius, Some(ink), None);
            return;
        }
        // Renderers can allocate a coverage mask as large as the bounding
        // box of a hollow path. Split the shadow into two rounded ends and
        // two straight rails, snapped where the edges are already square.
        let top = inside.y.floor();
        let bottom = (inside.y + inside.height).ceil();
        let left = inside.x;
        let right = left + inside.width;
        let end = r.y + r.height;
        for (y, h) in [(r.y, top - r.y), (bottom, end - bottom)] {
            if h > 0. {
                self.clip(Rect { y, height: h, ..r });
                self.round(r, radius, Some(ink), None);
                self.unclip()
            }
        }
        for (x, w) in [(r.x, left - r.x), (right, r.x + r.width - right)] {
            self.fill(
                Rect {
                    x,
                    y: top,
                    width: w,
                    height: bottom - top,
                },
                ink,
            );
        }
    }

    /// A broad, feathered penumbra under paper and a small contact shadow
    /// under controls. Drawn with paths, off the document's item list.
    pub fn lift(&mut self, r: Rect, radius: f64, paper: bool) {
        if self.th.contrast {
            return;
        }
        if r.width <= 0.0 || r.height <= 0.0 {
            return;
        }
        let c = if self.th.dark {
            crate::theme::hex(0x040510)
        } else {
            crate::theme::hex(0x17243b)
        };
        let (reach, drop, strength) = if paper {
            (21.0, 12.0, if self.th.dark { 0.42 } else { 0.14 })
        } else {
            (7.0, 2.0, if self.th.dark { 0.22 } else { 0.085 })
        };
        let n = if paper { 16 } else { 6 };
        let inside = inset(r, radius + drop + 2.);
        for i in (0..n).rev() {
            let f = (f64::from(i) + 0.5) / f64::from(n);
            let d = reach * f * f;
            let mut s = inset(r, -d);
            s.y += drop * (0.6 + 0.4 * f);
            self.shadow_pass(
                s,
                radius + d,
                with_alpha(c, strength * (1.55 - 1.1 * f) / f64::from(n)),
                inside,
            );
        }
        let mut contact = inset(r, -1.);
        contact.y += 1.;
        self.shadow_pass(
            contact,
            radius + 1.,
            with_alpha(c, if self.th.dark { 0.10 } else { 0.035 }),
            inside,
        );
    }

    /// The small amount of shading on a primary button is independent of
    /// appearance so the white label always has enough contrast.
    pub fn primary(&mut self, r: Rect, hover: bool) {
        let radius = r.height / 2.0;
        if self.th.contrast {
            let fill = if hover {
                crate::theme::hex(0x003164)
            } else {
                self.th.accent
            };
            self.round(r, radius, Some(fill), Some(self.th.text));
            return;
        }
        let (top, bottom) = if hover {
            (0x1175e5, 0x0665d5)
        } else {
            (0x006ce0, 0x005dce)
        };
        self.round(r, radius, Some(crate::theme::hex(bottom)), None);
        for i in 0..10 {
            let mut band = r;
            band.height = r.height * (1.0 - f64::from(i) * 0.092);
            self.clip(band);
            self.round(
                r,
                radius,
                Some(with_alpha(crate::theme::hex(top), 0.17)),
                None,
            );
            self.unclip();
        }
    }

    /// A soft drop shadow under `r`, the CSS `0 1px 3px` of the mockup in three layers.
    pub fn shadow(&mut self, r: Rect) {
        let c = self.th.shadow;
        for (grow, dy, a) in [(3.0, 1.5, 0.18), (2.0, 1.0, 0.3), (1.0, 1.0, 0.55)] {
            let s = Rect {
                x: r.x - grow,
                y: r.y - grow + dy,
                width: r.width + 2.0 * grow,
                height: r.height + 2.0 * grow,
            };
            self.round(s, grow + 1.0, Some(with_alpha(c, a)), None);
        }
    }
}

/// `r`'s text cut with an ellipsis so that it is at most `max` points wide.
pub fn fit_text(m: &dyn TextMetrics, r: &TextRun, max: f64) -> String {
    let s = &r.text;
    if max <= 0.0 || s.is_empty() {
        return String::new();
    }
    let width = |t: &str| {
        m.width(&TextRun {
            text: t.to_string(),
            ..r.clone()
        })
    };
    if width(s) <= max {
        return s.clone();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "\u{2026}";
        if width(&t) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        return String::new();
    }
    chars[..lo].iter().collect::<String>() + "\u{2026}"
}

/// Joins each run of neighbouring path items that are drawn the same way (one symbol per
/// point of a scatter) into one item, when there are enough items to matter. Only opaque
/// colours are joined, so overlapping marks look as they did. A million symbols become a few
/// items: copying them for every frame no longer costs a million allocations.
pub fn merge_alike(items: &mut Vec<Item>) {
    const MANY: usize = 20_000;
    if items.len() < MANY {
        return;
    }
    let opaque = |st: &Option<Stroke>, fill: &Option<Color>| {
        st.as_ref().is_none_or(|s| s.color.a == 255) && fill.is_none_or(|c| c.a == 255)
    };
    let mut out: Vec<Item> = Vec::with_capacity(items.len() / 64 + 16);
    for item in items.drain(..) {
        if let Item::Path {
            commands,
            stroke,
            fill,
        } = &item
            && opaque(stroke, fill)
            && let Some(Item::Path {
                commands: prev,
                stroke: ps,
                fill: pf,
            }) = out.last_mut()
            && ps == stroke
            && pf == fill
        {
            prev.extend_from_slice(commands);
            continue;
        }
        out.push(item);
    }
    *items = out;
}

/// Copies `items` scaled by `s` and moved by (`ox`, `oy`).
pub fn place(items: &[Item], s: f64, ox: f64, oy: f64, out: &mut Vec<Item>) {
    let p = |a: Point| Point {
        x: a.x * s + ox,
        y: a.y * s + oy,
    };
    for item in items {
        out.push(match item {
            Item::Path {
                commands,
                stroke,
                fill,
            } => Item::Path {
                commands: commands
                    .iter()
                    .map(|c| match *c {
                        PathCommand::MoveTo(a) => PathCommand::MoveTo(p(a)),
                        PathCommand::LineTo(a) => PathCommand::LineTo(p(a)),
                        PathCommand::CubicTo(a, b, c) => PathCommand::CubicTo(p(a), p(b), p(c)),
                        PathCommand::Close => PathCommand::Close,
                    })
                    .collect(),
                stroke: stroke.as_ref().map(|st| Stroke {
                    width: st.width * s,
                    dash: st.dash.iter().map(|d| d * s).collect(),
                    ..st.clone()
                }),
                fill: *fill,
            },
            Item::Text {
                at,
                runs,
                h,
                v,
                rotation,
            } => Item::Text {
                at: p(*at),
                runs: runs
                    .iter()
                    .map(|r| TextRun {
                        size: r.size * s,
                        ..r.clone()
                    })
                    .collect(),
                h: *h,
                v: *v,
                rotation: *rotation,
            },
            Item::PushClip(r) => Item::PushClip(Rect {
                x: r.x * s + ox,
                y: r.y * s + oy,
                width: r.width * s,
                height: r.height * s,
            }),
            Item::PopClip => Item::PopClip,
            Item::Image {
                rect,
                width,
                height,
                rgba,
            } => Item::Image {
                rect: Rect {
                    x: rect.x * s + ox,
                    y: rect.y * s + oy,
                    width: rect.width * s,
                    height: rect.height * s,
                },
                width: *width,
                height: *height,
                rgba: rgba.clone(),
            },
        });
    }
}

/// Breaks `s` into lines of at most `cols` characters, on spaces where possible.
pub fn wrap(s: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(8);
    let mut lines = Vec::new();
    for para in s.split('\n') {
        let mut cur = String::new();
        for word in para.split(' ') {
            if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > cols {
                lines.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
            while cur.chars().count() > cols {
                let head: String = cur.chars().take(cols).collect();
                let tail: String = cur.chars().skip(cols).collect();
                lines.push(head);
                cur = tail;
            }
        }
        lines.push(cur);
    }
    lines
}

/// `s` in lines no wider than `max` points as `width` measures them (the scene's text metrics
/// for the run the lines are drawn in): words wrap, a word wider than a line is cut, a line
/// break in `s` stays. Each paragraph that fits is measured once.
pub fn wrap_width(s: &str, max: f64, width: &dyn Fn(&str) -> f64) -> Vec<String> {
    let mut lines = Vec::new();
    for para in s.split('\n') {
        if width(para) <= max {
            lines.push(para.to_string());
            continue;
        }
        let mut cur = String::new();
        for word in para.split(' ') {
            let joined = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            if cur.is_empty() || width(&joined) <= max {
                cur = joined;
            } else {
                lines.push(std::mem::replace(&mut cur, word.to_string()));
            }
            // A word wider than a line: cut where it stops fitting, at least one character.
            while width(&cur) > max && cur.chars().count() > 1 {
                let chars: Vec<char> = cur.chars().collect();
                let mut n = 1;
                while n < chars.len() && width(&chars[..=n].iter().collect::<String>()) <= max {
                    n += 1;
                }
                lines.push(chars[..n].iter().collect());
                cur = chars[n..].iter().collect();
            }
        }
        lines.push(cur);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::ApproxMetrics;

    #[test]
    fn measured_wrap_keeps_every_line_inside_the_width() {
        // Wide letters: a count of characters would let these lines run over.
        let w = |t: &str| {
            t.chars()
                .map(|c| if c == 'W' { 12.0 } else { 5.0 })
                .sum::<f64>()
        };
        let text = "WWWW WWWW WWWW abc de WWWWWWWWWWWWWWWWWWWW fin\nnext";
        let lines = wrap_width(text, 60.0, &w);
        assert!(lines.iter().all(|l| w(l) <= 60.0), "{lines:?}");
        assert_eq!(
            lines.join(" ").replace(' ', ""),
            text.replace(['\n', ' '], "")
        );
        assert_eq!(lines.last().map(String::as_str), Some("next"));
        assert_eq!(wrap_width("short", 60.0, &w), vec!["short"]);
    }

    #[test]
    fn long_text_is_cut_to_fit() {
        let r = sans("A rather long window name", 12.0, false, Color::BLACK);
        let s = fit_text(&ApproxMetrics, &r, 60.0);
        assert!(s.ends_with('\u{2026}'));
        assert!(ApproxMetrics.width(&sans(&s, 12.0, false, Color::BLACK)) <= 60.0);
        assert_eq!(fit_text(&ApproxMetrics, &r, 1000.0), r.text);
    }

    #[test]
    fn wrap_breaks_on_spaces() {
        assert_eq!(wrap("aaaa bbbb cccc", 9), vec!["aaaa bbbb", "cccc"]);
    }
}
