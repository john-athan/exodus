//! File import uses the same bounds for keyboard reveal, drawing and hits.
//! The header and actions stay put. Settings wrap and scroll with the table.
//! Even on a very wide sheet only the visible page of columns is formatted.
use crate::importview::{Chip, Dest, ImportSheet, Multi, file_name};
use crate::inspector::{capsule, scroll_thumb, short};
use crate::layout::contains;
use crate::paint::{Painter, inset, round_path, sans, stroke, with_alpha, wrap_width};
use crate::platform::{Cursor, Event, MouseButton, Redraw};
use crate::sheets::Reading;
use crate::studio::rect;
use crate::textedit::{KEY_ENTER, KEY_ESC, KEY_RETURN, KEY_TAB};
use crate::view::Viewer;
use exodus_import::{ColType, Decimal, Delimiter, Encoding, Shown, Table};
use exodus_scene::{Color, HAlign, Point, Rect, TextMetrics};

const ROW: f64 = 24.;
const GUTTER: f64 = 88.;
const HEIGHT: f64 = 28.;

#[derive(Default)]
pub struct SheetUi {
    pub col: usize,
    read: Reading,
    focus: Option<Chip>,
    hover: Option<Chip>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    Guess,
    Set,
    Off,
    Primary,
}

fn look(on: bool, auto: bool) -> Look {
    match (on, auto) {
        (false, _) => Look::Plain,
        (true, true) => Look::Guess,
        (true, false) => Look::Set,
    }
}

struct Button {
    chip: Chip,
    rect: Rect,
    label: String,
    look: Look,
}
impl Button {
    fn fixed(&self) -> bool {
        matches!(self.chip, Chip::Cancel | Chip::Import)
    }

    fn draw(&self, p: &mut Painter<'_>, ui: &SheetUi) {
        let th = p.th;
        let r = self.rect;
        let over = ui.hover == Some(self.chip);
        let radius = r.height / 2.;
        if ui.focus == Some(self.chip) && self.look != Look::Off {
            p.path(
                round_path(inset(r, -2.), radius + 2.),
                None,
                Some(stroke(th.focus, 2.)),
            )
        }
        let color = match self.look {
            Look::Primary => {
                p.primary(r, over);
                th.on_accent
            }
            Look::Set => {
                p.round(
                    r,
                    radius,
                    Some(if over { th.link } else { th.accent }),
                    None,
                );
                th.on_accent
            }
            Look::Guess => {
                p.round(
                    r,
                    radius,
                    Some(if over { th.selected } else { th.soft }),
                    Some(with_alpha(th.accent, 0.62)),
                );
                th.link
            }
            Look::Off => {
                p.round(r, radius, Some(th.inset), None);
                th.muted
            }
            Look::Plain => {
                if self.fixed() {
                    capsule(p, r, over);
                } else {
                    p.round(
                        r,
                        radius,
                        Some(if over { th.selected } else { th.field }),
                        Some(th.line),
                    );
                }
                th.text
            }
        };
        let size = if self.fixed() {
            14.
        } else if r.height < HEIGHT {
            11.
        } else {
            12.
        };
        short(
            p,
            rect(r.x + 5., r.y, r.width - 10., r.height),
            &self.label,
            size,
            self.look == Look::Primary,
            color,
            HAlign::Center,
        );
    }
}

struct Label {
    area: Rect,
    text: String,
    warn: bool,
}

struct Geom {
    panel: Rect,
    clip: Rect,
    left: f64,
    width: f64,
    labels: Vec<Label>,
    buttons: Vec<Button>,
    table_y: f64,
    header_h: f64,
    pinned: f64,
    columns: std::ops::Range<usize>,
    col_w: f64,
    max: f64,
    offset: f64,
}

impl Geom {
    fn add(&mut self, chip: Chip, rect: Rect, label: String, look: Look) {
        self.buttons.push(Button {
            chip,
            rect,
            label,
            look,
        })
    }

    fn hit(&self, p: Point) -> Option<Chip> {
        self.buttons
            .iter()
            .find(|b| {
                b.look != Look::Off && contains(b.rect, p) && (b.fixed() || contains(self.clip, p))
            })
            .map(|b| b.chip)
    }

    fn choices(
        &mut self,
        metrics: &dyn TextMetrics,
        y: &mut f64,
        title: &str,
        items: impl IntoIterator<Item = (Chip, String, Look)>,
    ) {
        let stack = self.width < 450.;
        let label_w = if stack { self.width } else { 106. };
        self.labels.push(Label {
            area: rect(self.left, *y, label_w, if stack { 22. } else { HEIGHT }),
            text: title.into(),
            warn: false,
        });
        if stack {
            *y += 25.
        }
        let start = if stack {
            self.left
        } else {
            self.left + label_w
        };
        let mut x = start;
        let right = self.left + self.width;
        for (chip, label, look) in items {
            let w = (metrics
                .width(&sans(&label, 12., false, Color::BLACK))
                .ceil()
                + 24.)
                .max(40.)
                .min(right - start);
            if x + w > right + 0.01 {
                x = start;
                *y += HEIGHT + 6.;
            }
            self.add(chip, rect(x, *y, w, HEIGHT), label, look);
            x += w + 6.;
        }
        *y += HEIGHT + 10.;
    }

    fn note(&mut self, metrics: &dyn TextMetrics, y: &mut f64, text: &str, warn: bool) {
        for line in wrap_width(text, self.width, &|s| {
            metrics.width(&sans(s, 12., false, Color::BLACK))
        }) {
            self.labels.push(Label {
                area: rect(self.left, *y, self.width, 17.),
                text: line,
                warn,
            });
            *y += 17.;
        }
        *y += 5.;
    }

    fn table(&mut self, t: &Table, start: usize, y: &mut f64) {
        let width = self.width - GUTTER;
        let visible = ((width / 105.).floor() as usize).max(1);
        let count = t.columns.len();
        let first = if visible >= count {
            0
        } else {
            start.min(count.saturating_sub(1))
        };
        self.columns = first..(first + visible).min(count);
        self.col_w = (width / self.columns.len().max(1) as f64).min(240.);
        self.table_y = *y;
        let more = visible < count;
        let mut summary = if more {
            format!(
                "{}–{} of {} columns",
                exodus_import::column_name(first),
                exodus_import::column_name(self.columns.end - 1),
                count
            )
        } else {
            format!("{} rows  ·  {} columns", t.rows, count)
        };
        if more {
            for (prev, target, enabled) in [
                (true, first.saturating_sub(visible), first > 0),
                (false, self.columns.end, self.columns.end < count),
            ] {
                let x = self.left + self.width - if prev { 82. } else { 38. };
                self.add(
                    Chip::Columns(target),
                    rect(x, *y, 38., HEIGHT),
                    if prev { "←" } else { "→" }.into(),
                    if enabled { Look::Plain } else { Look::Off },
                );
            }
        }
        if t.truncated && !more {
            summary.insert_str(0, "Preview  ·  ")
        }
        self.labels.push(Label {
            area: rect(
                self.left,
                *y,
                self.width - if more { 90. } else { 0. },
                HEIGHT,
            ),
            text: summary,
            warn: false,
        });
        *y += 37.;
        for ci in self.columns.clone() {
            let c = &t.columns[ci];
            let x = self.left + GUTTER + (ci - first) as f64 * self.col_w;
            let name = if c.mixed { "Mixed" } else { c.ty.label() };
            self.add(
                Chip::Type(ci),
                rect(x + 5., *y + 22., self.col_w - 10., 23.),
                name.into(),
                look(true, c.auto),
            );
        }
        *y += 49.;
        for (i, role) in t.roles().iter().enumerate() {
            self.add(
                Chip::Role(i),
                rect(self.left, *y + 2., GUTTER - 7., ROW - 4.),
                role.label().into(),
                look(true, t.resolved.as_ref().is_none_or(|r| r.header_auto)),
            );
            *y += ROW;
        }
        self.header_h = *y + 6. - self.table_y;
        *y += 6. + t.rows as f64 * ROW;
    }

    fn place(&mut self, end: f64, scroll: f64) {
        self.max = (end - self.clip.y - self.clip.height).max(0.);
        self.offset = scroll.clamp(0., self.max);
        // Keep the column names and roles in view as data rows scroll.
        // On very short screens let the entire header scroll out of the way.
        self.table_y -= self.offset;
        if self.header_h > 0. && self.header_h + ROW * 2.5 < self.clip.height {
            self.pinned = (self.clip.y + 5. - self.table_y).max(0.);
            self.table_y += self.pinned;
            if let Some(summary) = self.labels.last_mut() {
                summary.area.y += self.pinned
            }
        }
        for l in &mut self.labels {
            l.area.y -= self.offset
        }
        for b in self.buttons.iter_mut().filter(|b| !b.fixed()) {
            b.rect.y -= self.offset;
            if matches!(b.chip, Chip::Columns(_) | Chip::Role(_) | Chip::Type(_)) {
                b.rect.y += self.pinned
            }
        }
    }
}

fn table(s: &ImportSheet) -> Option<&Table> {
    s.loaded.as_ref().ok()?.tables.get(s.sheet).map(|t| &t.1)
}

// Restrict large lists to the current group, with explicit previous/next
// buttons. In particular every file in a batch can be inspected.
fn group(
    current: usize,
    len: usize,
    chip: fn(usize) -> Chip,
    label: impl Fn(usize) -> String,
) -> Vec<(Chip, String, Look)> {
    let first = current / 5 * 5;
    let end = (first + 5).min(len);
    let mut group = vec![];
    if first > 0 {
        group.push((chip(first - 1), "←".into(), Look::Plain))
    }
    group.extend((first..end).map(|i| (chip(i), label(i), look(i == current, true))));
    if end < len {
        group.push((chip(end), "→".into(), Look::Plain))
    }
    group
}

impl Viewer {
    fn import_geom(&self) -> Option<Geom> {
        let s = self.import.open.as_ref()?;
        let w = (self.size.width - 24.).clamp(236., 938.);
        let h = (self.size.height - 24.).clamp(170., 712.);
        let pad = if w < 500. { 16. } else { 28. };
        let panel = rect(
            (self.size.width - w) / 2.,
            (self.size.height - h) / 2.,
            w,
            h,
        );
        let clip = rect(panel.x + 4., panel.y + 64., w - 8., h - 132.);
        let left = panel.x + pad;
        let width = w - pad * 2.;
        let mut g = Geom {
            panel,
            clip,
            left,
            width,
            labels: vec![],
            buttons: vec![],
            table_y: 0.,
            header_h: 0.,
            pinned: 0.,
            columns: 0..0,
            col_w: 0.,
            offset: 0.,
            max: 0.,
        };
        let mut y = clip.y + 12.;
        let metrics = &self.ui;
        let many = s.files.len() > 1;
        if many {
            g.choices(
                metrics,
                &mut y,
                "Preview file",
                group(s.shown, s.files.len(), Chip::File, |i| {
                    file_name(&s.files[i])
                }),
            );
        }
        let t = table(s);
        if let Some(r) = t.and_then(|t| t.resolved.as_ref()) {
            g.choices(
                metrics,
                &mut y,
                "Encoding",
                Encoding::ALL.into_iter().map(|e| {
                    (
                        Chip::Enc(e),
                        e.label().into(),
                        look(r.encoding == e, r.encoding_auto),
                    )
                }),
            );
            g.choices(
                metrics,
                &mut y,
                "Delimiter",
                Delimiter::ALL.into_iter().map(|d| {
                    (
                        Chip::Delim(d),
                        d.label().into(),
                        look(r.delimiter == d, r.delimiter_auto),
                    )
                }),
            );
            g.choices(
                metrics,
                &mut y,
                "Decimal",
                [
                    (
                        Chip::Dec(Decimal::Point),
                        "Point  1.5".into(),
                        look(r.decimal == Decimal::Point, r.decimal_auto),
                    ),
                    (
                        Chip::Dec(Decimal::Comma),
                        "Comma  1,5".into(),
                        look(r.decimal == Decimal::Comma, r.decimal_auto),
                    ),
                    (
                        Chip::Comments,
                        "Skip # lines".into(),
                        look(r.skip_comments, false),
                    ),
                ],
            );
            g.choices(
                metrics,
                &mut y,
                "Header lines",
                [
                    (
                        Chip::Headers(-1),
                        "−".into(),
                        if r.header_lines > 0 {
                            Look::Plain
                        } else {
                            Look::Off
                        },
                    ),
                    (
                        Chip::Headers(0),
                        r.header_lines.to_string(),
                        look(true, r.header_auto),
                    ),
                    (
                        Chip::Headers(1),
                        "+".into(),
                        if r.header_lines < 20 {
                            Look::Plain
                        } else {
                            Look::Off
                        },
                    ),
                ],
            );
        } else if let Ok(l) = &s.loaded
            && l.tables.len() > 1
        {
            g.choices(
                metrics,
                &mut y,
                "Preview sheet",
                group(s.sheet, l.tables.len(), Chip::Sheet, |i| {
                    l.tables[i].0.clone()
                }),
            );
        }
        let dest = self.import_dest();
        let target = self.import_target().is_some();
        g.choices(
            metrics,
            &mut y,
            "Import into",
            [
                (
                    Chip::Dest(Dest::NewBook),
                    "New workbook".into(),
                    look(dest == Dest::NewBook, false),
                ),
                (
                    Chip::Dest(Dest::NewSheet),
                    "New sheet".into(),
                    if target {
                        look(dest == Dest::NewSheet, false)
                    } else {
                        Look::Off
                    },
                ),
                (
                    Chip::Dest(Dest::Append),
                    "Append columns".into(),
                    if target {
                        look(dest == Dest::Append, false)
                    } else {
                        Look::Off
                    },
                ),
            ],
        );
        if many && dest == Dest::NewBook {
            let multi = self.import_multi();
            g.choices(
                metrics,
                &mut y,
                "Several files",
                [
                    (
                        Chip::Multi(Multi::BookPerFile),
                        "One workbook per file".into(),
                        look(multi == Multi::BookPerFile, false),
                    ),
                    (
                        Chip::Multi(Multi::SheetPerFile),
                        "One sheet per file".into(),
                        look(multi == Multi::SheetPerFile, false),
                    ),
                ],
            );
        }
        if !target {
            g.note(
                metrics,
                &mut y,
                "To add data to an existing book, select a worksheet before importing.",
                false,
            )
        }
        if w < 680. {
            g.note(
                metrics,
                &mut y,
                "Outlined choices are file estimates. Solid blue shows your choices.",
                false,
            )
        }
        match &s.loaded {
            Err(e) => g.note(
                metrics,
                &mut y,
                &format!("This file can’t be imported. {e}"),
                true,
            ),
            Ok(l) => {
                for n in &l.notes {
                    g.note(metrics, &mut y, n, true)
                }
                if let Some(t) = t {
                    for n in t
                        .problems
                        .iter()
                        .filter(|n| !n.starts_with("only the first"))
                    {
                        g.note(metrics, &mut y, n, true)
                    }
                    if t.truncated {
                        g.note(
                            metrics,
                            &mut y,
                            &format!(
                                "Showing the first {} rows. Import reads the whole file.",
                                t.rows
                            ),
                            false,
                        )
                    }
                    y += 5.;
                    g.table(t, s.ui.col, &mut y);
                }
            }
        }
        let label = if many {
            format!("Import {} files", s.files.len())
        } else {
            "Import".into()
        };
        let button_w = if many { 144. } else { 104. };
        let button_w = f64::min(button_w, width - 88.);
        let bottom = panel.y + h - 52.;
        let right = left + width;
        g.add(
            Chip::Cancel,
            rect(right - button_w - 88., bottom, 78., 36.),
            "Cancel".into(),
            Look::Plain,
        );
        g.add(
            Chip::Import,
            rect(right - button_w, bottom, button_w, 36.),
            label,
            if s.loaded.is_ok() {
                Look::Primary
            } else {
                Look::Off
            },
        );
        g.place(y + 7., s.ui.read.offset);
        Some(g)
    }

    pub fn draw_import_sheet(&self, p: &mut Painter<'_>) {
        let (Some(g), Some(s)) = (self.import_geom(), &self.import.open) else {
            return;
        };
        self.modal(p, g.panel, 23.);
        let th = p.th;
        let title = if s.files.len() > 1 {
            format!(
                "{} of {}   ·   {}",
                s.shown + 1,
                s.files.len(),
                file_name(&s.files[s.shown])
            )
        } else {
            file_name(&s.files[s.shown])
        };
        let top = g.panel.y;
        p.text(
            g.left,
            top + 34.,
            "Import",
            21.,
            true,
            th.text,
            HAlign::Left,
        );
        short(
            p,
            rect(g.left + 86., top + 3., g.width - 86., 62.),
            &title,
            14.,
            false,
            th.muted,
            HAlign::Left,
        );
        let right = g.left + g.width;
        for y in [g.clip.y, g.clip.y + g.clip.height] {
            p.hline(g.left, right, y, th.line);
        }
        p.clip(g.clip);
        if let Some(t) = table(s) {
            g.draw_table(p, t)
        }
        for label in &g.labels {
            short(
                p,
                label.area,
                &label.text,
                12.,
                false,
                if label.warn { th.warn } else { th.muted },
                HAlign::Left,
            )
        }
        for b in g.buttons.iter().filter(|b| !b.fixed()) {
            b.draw(p, &s.ui)
        }
        p.unclip();
        scroll_thumb(p, g.clip, g.offset, g.max);
        for b in g.buttons.iter().filter(|b| b.fixed()) {
            b.draw(p, &s.ui)
        }
        if g.panel.width >= 680. {
            let y = g.panel.y + g.panel.height - 34.;
            for (dx, label, guess) in [
                (0., "Detected from file", true),
                (151., "Your choice", false),
            ] {
                let x = g.left + dx;
                p.round(
                    rect(x, y - 6., 19., 12.),
                    6.,
                    Some(if guess { th.soft } else { th.accent }),
                    Some(th.accent),
                );
                p.text(x + 26., y, label, 12., false, th.muted, HAlign::Left)
            }
        }
    }

    pub fn describe_import(&self) -> String {
        let Some(s) = &self.import.open else {
            return String::new();
        };
        if let Some(chip) = s.ui.focus
            && let Some(g) = self.import_geom()
            && let Some(b) = g.buttons.iter().find(|b| b.chip == chip)
        {
            let name = match chip {
                Chip::Type(c) => format!("Column {}", exodus_import::column_name(c)),
                Chip::Role(i) => format!("Header line {}", i + 1),
                Chip::Headers(-1) => "Remove a header line".into(),
                Chip::Headers(1) => "Add a header line".into(),
                _ => "Import".into(),
            };
            return format!("{name}. {}", b.label);
        }
        let name = file_name(&s.files[s.shown]);
        match &s.loaded {
            Err(e) => format!("Cannot import {name}. {e}"),
            Ok(_) => {
                format!("Import {name}. Tab to change options. Return to import, Escape to cancel.")
            }
        }
    }

    fn import_focus(&mut self, reverse: bool) {
        let Some(g) = self.import_geom() else { return };
        let buttons: Vec<_> = g.buttons.iter().filter(|b| b.look != Look::Off).collect();
        let Some(s) = self.import.open.as_mut() else {
            return;
        };
        let at = buttons.iter().position(|b| Some(b.chip) == s.ui.focus);
        // The fixed Cancel button is always enabled.
        let n = buttons.len();
        let i = if reverse {
            (at.unwrap_or(0) + n - 1) % n
        } else {
            at.map_or(0, |i| (i + 1) % n)
        };
        let next = buttons[i];
        s.ui.focus = Some(next.chip);
        s.ui.hover = None;
        if !next.fixed() {
            let b = next.rect;
            let delta = (b.y - g.clip.y - 6.).min(0.)
                + (b.y + b.height + 6. - (g.clip.y + g.clip.height)).max(0.);
            s.ui.read.offset = (g.offset + delta).clamp(0., g.max)
        }
    }

    pub fn import_sheet_event(&mut self, e: &Event) -> Option<Redraw> {
        let s = self.import.open.as_ref()?;
        match e {
            Event::KeyDown { key, mods, .. } => match *key {
                KEY_ESC => self.press_import(Chip::Cancel),
                KEY_TAB => self.import_focus(mods.shift),
                KEY_RETURN | KEY_ENTER | 49 => {
                    let chosen = s.ui.focus;
                    if mods.cmd || chosen.is_none() && *key != 49 {
                        self.press_import(Chip::Import)
                    } else if let Some(chip) = chosen
                        && self
                            .import_geom()?
                            .buttons
                            .iter()
                            .any(|b| b.look != Look::Off && b.chip == chip)
                    {
                        self.press_import(chip)
                    }
                }
                _ => self.import_scroll(e),
            },
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let hit = self.import_geom()?.hit(*pos);
                let ui = &mut self.import.open.as_mut()?.ui;
                ui.focus = None;
                ui.hover = None;
                if let Some(chip) = hit {
                    self.press_import(chip)
                }
            }
            Event::MouseMove { pos, .. } => {
                let hit = self.import_geom()?.hit(*pos);
                self.cursor = if hit.is_some() {
                    Cursor::PointingHand
                } else {
                    Cursor::Arrow
                };
                let ui = &mut self.import.open.as_mut()?.ui;
                if ui.hover == hit {
                    return Some(Redraw::No);
                }
                ui.hover = hit
            }
            Event::Scroll { .. } => self.import_scroll(e),
            Event::Files(paths) => self.open_import(paths.clone()),
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => return None,
            _ => return Some(Redraw::No),
        }
        Some(Redraw::Yes)
    }

    fn import_scroll(&mut self, e: &Event) {
        if let Some(g) = self.import_geom()
            && let Some(s) = &mut self.import.open
        {
            let ui = &mut s.ui;
            ui.read.max = g.max;
            ui.read.offset = g.offset;
            if ui.read.scroll(e) {
                ui.hover = None;
                ui.focus = None;
            }
        }
    }
}

fn shown_text(c: Shown<'_>) -> (String, bool) {
    match c {
        Shown::Empty => (String::new(), false),
        Shown::Missing => ("--".into(), false),
        Shown::Number(x) => (crate::numfmt::value(x), true),
        Shown::Date(x) => (
            exodus_import::value::format_day(x).unwrap_or_else(|| crate::numfmt::value(x)),
            false,
        ),
        Shown::Text(s) => (s.chars().take(80).collect(), false),
    }
}

impl Geom {
    fn draw_table(&self, p: &mut Painter<'_>, t: &Table) {
        let th = p.th;
        let y = self.table_y + 37.;
        let header_end = self.table_y + self.header_h;
        let data = header_end - self.pinned;
        let end = self.clip.y + self.clip.height;
        if self.table_y > end {
            return;
        }
        let left = self.left;
        let right = left + self.width;
        p.hline(left, right, self.table_y - 5., th.line);
        if header_end > self.clip.y {
            p.round(
                rect(left, y, self.width, header_end - y - 3.),
                9.,
                Some(th.inset),
                None,
            );
            p.hline(left, right, header_end - 1., th.line);
        }
        let first_y = header_end.max(self.clip.y);
        let first = ((first_y - data) / ROW).floor().max(0.) as usize;
        let last = (((end - data) / ROW).ceil().max(0.) as usize).min(t.rows);
        for (index, col) in self.columns.clone().enumerate() {
            let x = left + GUTTER + index as f64 * self.col_w;
            let w = self.col_w - 14.;
            if header_end > self.clip.y {
                p.text(
                    x + self.col_w / 2.,
                    y + 11.,
                    &exodus_import::column_name(col),
                    12.,
                    true,
                    th.text,
                    HAlign::Center,
                );
                for (i, h) in t.header.iter().enumerate() {
                    let area = rect(x + 7., y + 49. + i as f64 * ROW, w, ROW);
                    short(
                        p,
                        area,
                        h.get(col).map_or("", String::as_str),
                        12.,
                        false,
                        th.muted,
                        HAlign::Left,
                    );
                }
            }
        }
        if first >= last {
            return;
        }
        p.clip(rect(left, first_y, self.width, end - first_y));
        for i in first..last {
            let top = data + i as f64 * ROW;
            p.text(
                left + GUTTER - 16.,
                top + ROW / 2.,
                &(i + 1).to_string(),
                11.,
                false,
                th.muted,
                HAlign::Right,
            );
            p.hline(left, right, top + ROW, with_alpha(th.line, 0.65));
        }
        for (index, col) in self.columns.clone().enumerate() {
            let x = left + GUTTER + index as f64 * self.col_w;
            let w = self.col_w - 14.;
            let numeric = t.columns[col].ty == ColType::Numeric;
            for row in first..last {
                let top = data + row as f64 * ROW;
                let (s, num) = shown_text(t.shown(row, col));
                let missing = s == "--";
                let align = if num || numeric && missing {
                    HAlign::Right
                } else {
                    HAlign::Left
                };
                short(
                    p,
                    rect(x + 7., top, w, ROW),
                    &s,
                    12.,
                    false,
                    if missing { th.muted } else { th.text },
                    align,
                );
            }
        }
        p.unclip();
    }
}
