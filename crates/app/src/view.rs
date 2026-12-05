//! The window: sidebar of folders and windows, the selected graph or worksheet, and a strip
//! with the warnings.

use crate::rows::{self, Kind, Row};
use crate::table::{self, Table};
use ordinate_model::{Project, Window};
use ordinate_platform_mac::{
    App, Appearance, CoreTextMetrics, Event, MouseButton, Redraw, Size, quit_after, run,
};
use ordinate_plot::{ProjectData, layout_with_warnings};
use ordinate_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextMetrics, TextRun, VAlign,
};
use std::collections::HashMap;

const SIDE: f64 = 260.0;
const ROW: f64 = 20.0;
const STRIP: f64 = 26.0;
const MARGIN: f64 = 24.0;
const COL_W: f64 = 120.0;
const NUM_W: f64 = 52.0;
const CELL_H: f64 = 18.0;
const HEAD_H: f64 = 17.0;
const KEY_UP: u16 = 126;
const KEY_DOWN: u16 = 125;
const KEY_ESC: u16 = 53;

fn rgb(v: u8) -> Color {
    Color {
        r: v,
        g: v,
        b: v,
        a: 255,
    }
}

fn rgb3(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

struct Theme {
    bg: Color,
    side: Color,
    text: Color,
    dim: Color,
    select: Color,
    select_text: Color,
    line: Color,
    warn: Color,
}

impl Theme {
    fn new(dark: bool) -> Theme {
        if dark {
            Theme {
                bg: rgb(30),
                side: rgb(40),
                text: rgb(232),
                dim: rgb(150),
                select: rgb3(10, 88, 178),
                select_text: rgb(255),
                line: rgb(70),
                warn: rgb3(240, 180, 60),
            }
        } else {
            Theme {
                bg: rgb(244),
                side: rgb(232),
                text: rgb(28),
                dim: rgb(118),
                select: rgb3(0, 102, 204),
                select_text: rgb(255),
                line: rgb(200),
                warn: rgb3(170, 90, 0),
            }
        }
    }
}

enum Rendered {
    Scene(Box<Scene>, Vec<String>),
    Failed(String),
}

struct Viewer {
    title: String,
    project: Project,
    rows: Vec<Row>,
    reader_warnings: Vec<String>,
    selected: Option<usize>,
    size: Size,
    dark: bool,
    side_scroll: f64,
    scroll_x: f64,
    scroll_y: f64,
    show_warnings: bool,
    cache: HashMap<usize, Rendered>,
    table: Option<Table>,
    metrics: CoreTextMetrics,
}

/// Collects the items of one frame.
struct Painter<'a> {
    items: Vec<Item>,
    th: &'a Theme,
    metrics: &'a CoreTextMetrics,
}

fn run_of(text: &str, size: f64, bold: bool, color: Color) -> TextRun {
    TextRun {
        text: text.to_string(),
        family: FontFamily::Sans,
        size,
        bold,
        italic: false,
        underline: false,
        shift: Shift::None,
        color,
    }
}

fn rect_path(r: Rect) -> Vec<PathCommand> {
    let p = |x: f64, y: f64| Point { x, y };
    vec![
        PathCommand::MoveTo(p(r.x, r.y)),
        PathCommand::LineTo(p(r.x + r.width, r.y)),
        PathCommand::LineTo(p(r.x + r.width, r.y + r.height)),
        PathCommand::LineTo(p(r.x, r.y + r.height)),
        PathCommand::Close,
    ]
}

fn hairline(color: Color, width: f64) -> Stroke {
    Stroke {
        color,
        width,
        dash: Vec::new(),
        cap: LineCap::Butt,
        join: LineJoin::Miter,
    }
}

impl Painter<'_> {
    fn rect(&mut self, r: Rect, fill: Option<Color>, stroke: Option<Stroke>) {
        self.items.push(Item::Path {
            commands: rect_path(r),
            stroke,
            fill,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f64, y: f64, s: &str, size: f64, bold: bool, color: Color, h: HAlign) {
        if s.is_empty() {
            return;
        }
        self.items.push(Item::Text {
            at: Point { x, y },
            runs: vec![run_of(s, size, bold, color)],
            h,
            v: VAlign::Middle,
            rotation: 0.0,
        });
    }

    /// `s` cut with "..." so that it is at most `max` points wide.
    fn fit(&self, s: &str, size: f64, bold: bool, max: f64) -> String {
        if max <= 0.0 || s.is_empty() {
            return String::new();
        }
        let width = |t: &str| self.metrics.width(&run_of(t, size, bold, self.th.text));
        if width(s) <= max {
            return s.to_string();
        }
        let chars: Vec<char> = s.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let t: String = chars[..mid].iter().collect::<String>() + "...";
            if width(&t) <= max {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo].iter().collect::<String>() + "..."
    }

    fn clip(&mut self, r: Rect) {
        self.items.push(Item::PushClip(r));
    }

    fn unclip(&mut self) {
        self.items.push(Item::PopClip);
    }
}

/// Copies `items` scaled by `s` and moved by (`ox`, `oy`).
fn place(items: &[Item], s: f64, ox: f64, oy: f64, out: &mut Vec<Item>) {
    let pt = |p: Point| Point {
        x: p.x * s + ox,
        y: p.y * s + oy,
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
                        PathCommand::MoveTo(a) => PathCommand::MoveTo(pt(a)),
                        PathCommand::LineTo(a) => PathCommand::LineTo(pt(a)),
                        PathCommand::CubicTo(a, b, c) => PathCommand::CubicTo(pt(a), pt(b), pt(c)),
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
                at: pt(*at),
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
        });
    }
}

/// Breaks `s` into lines of at most `cols` characters, on spaces where possible.
fn wrap(s: &str, cols: usize) -> Vec<String> {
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

impl Viewer {
    fn warning_lines(&self) -> Vec<String> {
        let mut v = self.reader_warnings.clone();
        if let Some(Rendered::Scene(_, w)) = self.selected.and_then(|i| self.cache.get(&i)) {
            v.extend(w.iter().cloned());
        }
        v
    }

    fn select(&mut self, idx: usize) {
        if !self.rows.get(idx).is_some_and(|r| r.is_window) {
            return;
        }
        self.selected = Some(idx);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
        let row = &self.rows[idx];
        let win = rows::window(&self.project, row);
        self.table = win.and_then(table::of_window);
        if row.kind == Kind::Graph && !self.cache.contains_key(&idx) {
            let rendered = match win {
                Some(Window::Graph(g)) => {
                    let data = ProjectData::from_project(&self.project);
                    match layout_with_warnings(g, &data, &self.metrics) {
                        Ok(l) => Rendered::Scene(
                            Box::new(l.scene),
                            l.warnings
                                .iter()
                                .map(|w| format!("{}: {}: {}", g.name, w.context, w.message))
                                .collect(),
                        ),
                        Err(e) => Rendered::Failed(e.to_string()),
                    }
                }
                _ => Rendered::Failed("not a graph".to_string()),
            };
            self.cache.insert(idx, rendered);
        }
        // Keep the row on screen.
        let view_h = (self.size.height - STRIP).max(ROW);
        let y = idx as f64 * ROW;
        if y < self.side_scroll {
            self.side_scroll = y;
        } else if y + ROW > self.side_scroll + view_h {
            self.side_scroll = y + ROW - view_h;
        }
    }

    fn step(&mut self, dir: i32) {
        let graphs_only = self.rows.iter().any(|r| r.kind == Kind::Graph);
        let ok = |r: &Row| {
            if graphs_only {
                r.kind == Kind::Graph
            } else {
                r.is_window
            }
        };
        let cur = self.selected;
        let next = match (cur, dir > 0) {
            (None, _) => self.rows.iter().position(ok),
            (Some(c), true) => (c + 1..self.rows.len()).find(|&i| ok(&self.rows[i])),
            (Some(c), false) => (0..c).rev().find(|&i| ok(&self.rows[i])),
        };
        if let Some(n) = next {
            self.select(n);
        }
    }

    fn sidebar(&self, p: &mut Painter<'_>, h: f64) {
        let th = p.th;
        let r = Rect {
            x: 0.0,
            y: 0.0,
            width: SIDE,
            height: h,
        };
        p.rect(r, Some(th.side), None);
        p.clip(r);
        let first = (self.side_scroll / ROW) as usize;
        let last = ((self.side_scroll + h) / ROW) as usize + 1;
        for i in first..self.rows.len().min(last) {
            let row = &self.rows[i];
            let y = i as f64 * ROW - self.side_scroll;
            let sel = self.selected == Some(i);
            if sel {
                p.rect(
                    Rect {
                        x: 0.0,
                        y,
                        width: SIDE,
                        height: ROW,
                    },
                    Some(th.select),
                    None,
                );
            }
            let (tag, bold) = match row.kind {
                Kind::Folder => ("", true),
                Kind::Workbook => ("W", false),
                Kind::Matrix => ("M", false),
                Kind::Graph => ("G", false),
                Kind::Note => ("N", false),
            };
            let x = 10.0 + row.depth as f64 * 12.0;
            let (fg, dim) = if sel {
                (th.select_text, th.select_text)
            } else {
                (th.text, th.dim)
            };
            let mut tx = x;
            if !tag.is_empty() {
                p.text(x, y + ROW / 2.0, tag, 10.0, true, dim, HAlign::Left);
                tx += 16.0;
            }
            let s = p.fit(&row.text, 12.0, bold, SIDE - tx - 8.0);
            p.text(tx, y + ROW / 2.0, &s, 12.0, bold, fg, HAlign::Left);
        }
        p.unclip();
        p.items.push(Item::Path {
            commands: vec![
                PathCommand::MoveTo(Point { x: SIDE, y: 0.0 }),
                PathCommand::LineTo(Point { x: SIDE, y: h }),
            ],
            stroke: Some(hairline(th.line, 1.0)),
            fill: None,
        });
    }

    fn graph(&self, p: &mut Painter<'_>, area: Rect) {
        let Some(sel) = self.selected else { return };
        match self.cache.get(&sel) {
            Some(Rendered::Scene(scene, _)) => {
                let (sw, sh) = (scene.width.max(1.0), scene.height.max(1.0));
                let s = ((area.width - 2.0 * MARGIN) / sw)
                    .min((area.height - 2.0 * MARGIN) / sh)
                    .max(0.01);
                let (pw, ph) = (sw * s, sh * s);
                let page = Rect {
                    x: area.x + (area.width - pw) / 2.0,
                    y: area.y + (area.height - ph) / 2.0,
                    width: pw,
                    height: ph,
                };
                p.rect(page, Some(Color::WHITE), None);
                p.clip(page);
                place(&scene.items, s, page.x, page.y, &mut p.items);
                p.unclip();
                p.rect(page, None, Some(hairline(rgb(150), 0.75)));
            }
            Some(Rendered::Failed(msg)) => {
                let name = &self.rows[sel].text;
                let th = p.th;
                p.text(
                    area.x + MARGIN,
                    area.y + MARGIN,
                    &format!("Cannot lay out graph {name}"),
                    15.0,
                    true,
                    th.warn,
                    HAlign::Left,
                );
                let cols = ((area.width - 2.0 * MARGIN) / 7.0) as usize;
                for (i, line) in wrap(msg, cols).iter().enumerate() {
                    p.text(
                        area.x + MARGIN,
                        area.y + MARGIN + 28.0 + i as f64 * 18.0,
                        line,
                        13.0,
                        false,
                        th.text,
                        HAlign::Left,
                    );
                }
            }
            None => {}
        }
    }

    fn grid(&mut self, p: &mut Painter<'_>, area: Rect) {
        let Some(sel) = self.selected else { return };
        let Some(win) = rows::window(&self.project, &self.rows[sel]) else {
            return;
        };
        let th = p.th;
        if let Window::Note(n) = win {
            let lines = wrap(&n.text, ((area.width - 2.0 * MARGIN) / 7.0) as usize);
            let content = lines.len() as f64 * 18.0;
            let max = (content + 2.0 * MARGIN - area.height).max(0.0);
            self.scroll_y = self.scroll_y.clamp(0.0, max);
            p.clip(area);
            for (i, l) in lines.iter().enumerate() {
                let y = area.y + MARGIN + i as f64 * 18.0 - self.scroll_y;
                p.text(area.x + MARGIN, y, l, 13.0, false, th.text, HAlign::Left);
            }
            p.unclip();
            return;
        }
        let Some(t) = &self.table else { return };
        let cap_h = 30.0;
        let head_h = HEAD_H * 3.0 + 6.0;
        let body = Rect {
            x: area.x,
            y: area.y + cap_h + head_h,
            width: area.width,
            height: (area.height - cap_h - head_h).max(0.0),
        };
        let max_x = (NUM_W + t.heads.len() as f64 * COL_W - area.width).max(0.0);
        let max_y = (t.rows as f64 * CELL_H - body.height).max(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        let (sx, sy) = (self.scroll_x, self.scroll_y);
        let t = self.table.as_ref().expect("checked above");
        p.clip(area);
        p.text(
            area.x + 12.0,
            area.y + cap_h / 2.0,
            &t.caption,
            13.0,
            true,
            th.text,
            HAlign::Left,
        );
        let first_col = (sx / COL_W) as usize;
        let last_col = (((sx + area.width) / COL_W) as usize + 1).min(t.heads.len());
        // Body first, headers over it.
        p.clip(body);
        let first_row = (sy / CELL_H) as usize;
        let last_row = (((sy + body.height) / CELL_H) as usize + 1).min(t.rows);
        for r in first_row..last_row {
            let y = body.y + r as f64 * CELL_H - sy;
            if r % 2 == 1 {
                p.rect(
                    Rect {
                        x: area.x,
                        y,
                        width: area.width,
                        height: CELL_H,
                    },
                    Some(th.side),
                    None,
                );
            }
            p.text(
                area.x + NUM_W - 8.0 - sx.min(NUM_W),
                y + CELL_H / 2.0,
                &(r + 1).to_string(),
                11.0,
                false,
                th.dim,
                HAlign::Right,
            );
            for c in first_col..last_col {
                let s = table::cell(win, c, r);
                let x = area.x + NUM_W + c as f64 * COL_W - sx;
                let s = p.fit(&s, 12.0, false, COL_W - 14.0);
                if t.right_align {
                    p.text(
                        x + COL_W - 8.0,
                        y + CELL_H / 2.0,
                        &s,
                        12.0,
                        false,
                        th.text,
                        HAlign::Right,
                    );
                } else {
                    p.text(
                        x + 8.0,
                        y + CELL_H / 2.0,
                        &s,
                        12.0,
                        false,
                        th.text,
                        HAlign::Left,
                    );
                }
            }
        }
        p.unclip();
        let head = Rect {
            x: area.x,
            y: area.y + cap_h,
            width: area.width,
            height: head_h,
        };
        p.rect(head, Some(th.bg), None);
        for c in first_col..last_col {
            let x = area.x + NUM_W + c as f64 * COL_W - sx;
            for (k, line) in t.heads.get(c).into_iter().flatten().enumerate() {
                let s = p.fit(line, 12.0, k == 0, COL_W - 14.0);
                let color = if k == 2 { th.dim } else { th.text };
                p.text(
                    x + 8.0,
                    head.y + 3.0 + HEAD_H * (k as f64 + 0.5),
                    &s,
                    12.0,
                    k == 0,
                    color,
                    HAlign::Left,
                );
            }
        }
        p.items.push(Item::Path {
            commands: vec![
                PathCommand::MoveTo(Point {
                    x: area.x,
                    y: head.y + head_h,
                }),
                PathCommand::LineTo(Point {
                    x: area.x + area.width,
                    y: head.y + head_h,
                }),
            ],
            stroke: Some(hairline(th.line, 1.0)),
            fill: None,
        });
        p.unclip();
    }

    fn warnings_panel(&mut self, p: &mut Painter<'_>, area: Rect) {
        let th = p.th;
        p.rect(area, Some(th.bg), None);
        let lines = self.warning_lines();
        let cols = ((area.width - 2.0 * MARGIN) / 6.6) as usize;
        let mut wrapped = Vec::new();
        for l in &lines {
            wrapped.extend(wrap(l, cols));
        }
        let content = wrapped.len() as f64 * 17.0 + 40.0;
        self.scroll_y = self.scroll_y.clamp(0.0, (content - area.height).max(0.0));
        p.clip(area);
        let head = format!("{} warnings (w or Esc to close)", lines.len());
        p.text(
            area.x + MARGIN,
            area.y + 18.0 - self.scroll_y,
            &head,
            13.0,
            true,
            th.text,
            HAlign::Left,
        );
        for (i, l) in wrapped.iter().enumerate() {
            let y = area.y + 44.0 + i as f64 * 17.0 - self.scroll_y;
            p.text(area.x + MARGIN, y, l, 12.0, false, th.text, HAlign::Left);
        }
        p.unclip();
    }
}

impl App for Viewer {
    fn scene(&mut self, size: Size) -> Scene {
        self.size = size;
        let th = Theme::new(self.dark);
        let metrics = self.metrics;
        let mut p = Painter {
            items: Vec::new(),
            th: &th,
            metrics: &metrics,
        };
        let body_h = (size.height - STRIP).max(0.0);
        let max_side = (self.rows.len() as f64 * ROW - body_h).max(0.0);
        self.side_scroll = self.side_scroll.clamp(0.0, max_side);
        let area = Rect {
            x: SIDE,
            y: 0.0,
            width: (size.width - SIDE).max(0.0),
            height: body_h,
        };
        p.clip(area);
        if self.show_warnings {
            self.warnings_panel(&mut p, area);
        } else {
            match self.selected.map(|i| self.rows[i].kind) {
                Some(Kind::Graph) => self.graph(&mut p, area),
                Some(_) => self.grid(&mut p, area),
                None => p.text(
                    area.x + MARGIN,
                    area.y + MARGIN,
                    "No windows in this project",
                    14.0,
                    false,
                    th.dim,
                    HAlign::Left,
                ),
            }
        }
        p.unclip();
        self.sidebar(&mut p, body_h);
        // Strip.
        let n = self.warning_lines().len();
        let strip = Rect {
            x: 0.0,
            y: body_h,
            width: size.width,
            height: STRIP,
        };
        p.rect(strip, Some(th.side), None);
        p.items.push(Item::Path {
            commands: vec![
                PathCommand::MoveTo(Point { x: 0.0, y: body_h }),
                PathCommand::LineTo(Point {
                    x: size.width,
                    y: body_h,
                }),
            ],
            stroke: Some(hairline(th.line, 1.0)),
            fill: None,
        });
        let msg = if n == 0 {
            "No warnings".to_string()
        } else {
            format!(
                "{n} warning{}  (w shows them)",
                if n == 1 { "" } else { "s" }
            )
        };
        let color = if n == 0 { th.dim } else { th.warn };
        p.text(
            12.0,
            body_h + STRIP / 2.0,
            &msg,
            12.0,
            n > 0,
            color,
            HAlign::Left,
        );
        Scene {
            width: size.width,
            height: size.height,
            background: Some(th.bg),
            items: p.items,
        }
    }

    fn event(&mut self, event: Event) -> Redraw {
        match event {
            Event::Resize(s) => {
                self.size = s;
                Redraw::Yes
            }
            Event::AppearanceChanged(a) => {
                self.dark = a == Appearance::Dark;
                Redraw::Yes
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if pos.y >= self.size.height - STRIP {
                    self.show_warnings = !self.show_warnings;
                    self.scroll_y = 0.0;
                } else if pos.x < SIDE {
                    let i = ((pos.y + self.side_scroll) / ROW) as usize;
                    self.show_warnings = false;
                    self.select(i);
                }
                Redraw::Yes
            }
            Event::Scroll {
                pos,
                dx,
                dy,
                precise,
                ..
            } => {
                let k = if precise { 1.0 } else { 18.0 };
                if pos.x < SIDE {
                    self.side_scroll -= dy * k;
                } else {
                    self.scroll_x -= dx * k;
                    self.scroll_y -= dy * k;
                }
                Redraw::Yes
            }
            Event::KeyDown { text, key, .. } => match (key, text.as_str()) {
                (KEY_UP, _) => {
                    self.show_warnings = false;
                    self.step(-1);
                    Redraw::Yes
                }
                (KEY_DOWN, _) => {
                    self.show_warnings = false;
                    self.step(1);
                    Redraw::Yes
                }
                (KEY_ESC, _) => {
                    self.show_warnings = false;
                    Redraw::Yes
                }
                (_, "w") => {
                    self.show_warnings = !self.show_warnings;
                    self.scroll_y = 0.0;
                    Redraw::Yes
                }
                _ => Redraw::No,
            },
            _ => Redraw::No,
        }
    }

    fn title(&self) -> String {
        self.title.clone()
    }

    fn initial_size(&self) -> Size {
        Size {
            width: 1200.0,
            height: 800.0,
        }
    }
}

/// Opens `file` in a window and runs until it is closed. Returns the exit code.
pub fn open(file: &str) -> i32 {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("ordinate: cannot read {file}: {e}");
            return 1;
        }
    };
    let decoded = match ordinate_opj::read_project(&bytes) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("ordinate: cannot read {file}: {e}");
            return 1;
        }
    };
    let reader_warnings = decoded
        .warnings
        .iter()
        .map(|w| format!("{}: {} (offset 0x{:x})", w.subject, w.message, w.offset))
        .collect();
    let rows = rows::flatten(&decoded.project);
    let mut viewer = Viewer {
        title: std::path::Path::new(file)
            .file_name()
            .map_or_else(|| file.to_string(), |n| n.to_string_lossy().into_owned()),
        project: decoded.project,
        rows,
        reader_warnings,
        selected: None,
        size: Size {
            width: 1200.0,
            height: 800.0,
        },
        dark: false,
        side_scroll: 0.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
        show_warnings: false,
        cache: HashMap::new(),
        table: None,
        metrics: CoreTextMetrics::new(),
    };
    viewer.step(1);
    // For checks that must not leave a window open.
    if let Some(secs) = std::env::var("ORDINATE_QUIT_AFTER")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
    {
        quit_after(secs);
    }
    match run(viewer) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ordinate: {e}");
            1
        }
    }
}
