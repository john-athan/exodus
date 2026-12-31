//! A linked view of the selected plot's cells. The workbook owns editing.
use crate::gridsel::GridSel;
use crate::inspector::short;
use crate::paint::Painter;
use crate::studio::{Page, mid, rect};
use crate::symbols::Symbol;
use crate::trace::{ColumnAt, Pair, numeric};
use crate::view::Viewer;
use exodus_scene::{HAlign, Rect};
impl Viewer {
    pub fn source_value(&self, at: Option<ColumnAt>, row: usize) -> String {
        let Some(c) = at else {
            return (row + 1).to_string();
        };
        let Some(column) = self.column_at(c) else {
            return "—".into();
        };
        if let Some(v) = numeric(column, row) {
            if v == 0. || (1e-4..1e5).contains(&v.abs()) {
                return format!("{v:.7}");
            }
            return crate::table::number(v);
        }
        let Some(w) = self.window(c.book) else {
            return "—".into();
        };
        crate::table::cell(w, c.sheet, c.col, row)
    }

    pub fn source_path(&self, p: &mut Painter<'_>, b: Rect, pair: Pair, hover: bool) {
        let th = p.th;
        let y = mid(b).y;
        let color = if hover { th.link } else { th.text };
        let name = self.row_labels(pair.y.book).0;
        let Some(ws) = pair.worksheet(self) else {
            return;
        };
        let w = p
            .text_width(&name, 13., true)
            .min((b.width - 48.).max(0.) * 0.52);
        self.book_mark(p, rect(b.x, y - 9., 18., 18.), crate::rows::Kind::Workbook);
        short(
            p,
            rect(b.x + 25., b.y, w, b.height),
            &name,
            13.,
            true,
            color,
            HAlign::Left,
        );
        p.symbol(Symbol::Right, b.x + w + 36., y, 12., th.muted);
        short(
            p,
            rect(b.x + w + 47., b.y, b.width - w - 47., b.height),
            &ws.name,
            13.,
            true,
            color,
            HAlign::Left,
        );
    }

    pub fn open_plot_book(&mut self) {
        let Some(row) = self.focused_graph() else {
            return;
        };
        let Some(pair) = self.active_trace(row).and_then(|s| s.pair.ok()) else {
            self.flash = Some("The plot has no resolved worksheet.".into());
            return;
        };
        self.open_source_column(pair.y, false);
    }

    pub fn open_source_column(&mut self, at: ColumnAt, one: bool) {
        let Some(row) = self.focused_graph() else {
            return;
        };
        let Some((pair, key)) = self
            .active_trace(row)
            .and_then(|s| Some((s.pair.ok()?, s.key)))
        else {
            self.flash = Some("The plot has no resolved worksheet.".into());
            return;
        };
        self.pick_trace(row, key, None, true);
        let sample = self.studio.traces.sample;
        let y = at;
        self.studio.traces.return_to = Some((self.window_id(row), self.window_id(y.book)));
        self.studio.page = Some((self.window_id(row), Page::Source));
        self.open_row(y.book, false);
        self.focus_page();
        let mut select = GridSel::cell(sample.unwrap_or(0), y.col);
        if !one
            && let Some(x) = pair.x
            && x.book == y.book
            && x.sheet == y.sheet
            && y.col.abs_diff(x.col) == 1
        {
            select.anchor.col = x.col;
        }
        self.select_cells(y.book, y.sheet, select);
        if let Some((key, g, _)) = self.grid_of(y.book, y.sheet) {
            // Show context on every side of the linked values.
            let (mx, my) = g.max_scroll();
            let mid = |c: usize| g.left(c) + g.width(c) * 0.5;
            let x = (mid(select.anchor.col) + mid(select.cursor.col)) * 0.5;
            let y = (select.cursor.row as f64 + 0.5) * crate::layout::GRID_ROW;
            self.scroll.insert(
                key,
                (
                    g.left(g.index_at((x - (g.body.width - g.num_w) * 0.5).max(0.0)))
                        .clamp(0., mx),
                    (((y - g.body.height * 0.5) / crate::layout::GRID_ROW).round()
                        * crate::layout::GRID_ROW)
                        .clamp(0., my),
                ),
            );
            self.reveal_cursor()
        }
    }
}

use crate::layout::contains;
use crate::paint::{inset, mono, with_alpha};
use crate::trace::Key;
use crate::view::Hover;
use exodus_model::Designation;
use exodus_scene::{Color, Point};

const RH: f64 = 26.;
const HEAD: f64 = 31.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Book,
    Close,
    Row(usize),
    Column(usize),
}

pub struct Dock {
    pub row: usize,
    pub key: Key,
    pub pair: Pair,
    pub book: Rect,
    pub close: Rect,
    pub head: Rect,
    pub body: Rect,
    pub scroll: f64,
    pub middle: f64,
    pub max: f64,
    pub cells: Vec<(Rect, Option<ColumnAt>)>,
}

impl Dock {
    pub fn hit(&self, pos: Point) -> Option<Target> {
        if contains(self.book, pos) {
            return Some(Target::Book);
        }
        if contains(self.close, pos) {
            return Some(Target::Close);
        }
        if contains(self.head, pos) {
            return self
                .cells
                .iter()
                .position(|(r, _)| contains(*r, pos))
                .map(Target::Column);
        }
        if contains(self.body, pos) {
            let at = ((pos.y - self.body.y + self.scroll) / RH).floor() as usize;
            return Some(Target::Row(at));
        }
        None
    }
    pub fn row_y(&self, n: usize) -> f64 {
        self.body.y + n as f64 * RH - self.scroll
    }
}

fn default_scroll(row: usize, h: f64, max: f64) -> f64 {
    (row.saturating_sub((h / RH / 2.).floor().max(0.) as usize) as f64 * RH).clamp(0., max)
}

impl Viewer {
    pub fn dock_area(&self) -> Option<Rect> {
        if self.show_warnings || self.page_mode() != Page::Source {
            return None;
        }
        let center = self.chrome().center;
        let mut parts = crate::layout::pane_parts(center, self.graph_has_tabs(), true);
        self.frame_figure(center, &mut parts);
        parts.sheet
    }

    pub fn dock(&self, area: Rect) -> Option<Dock> {
        let row = self.focused_graph()?;
        let t = self.active_trace(row)?;
        let pair = t.pair.ok()?;
        let edge = area.x + area.width;
        let tiny = area.width < 560.;
        let top = if tiny { 52. } else { 46. };
        let close = rect(edge - 43., area.y + (top - 40.) / 2., 40., 40.);
        let book_w = if tiny { 44. } else { 154. };
        let book = rect(close.x - book_w, close.y, book_w, 40.);
        let head = rect(area.x, area.y + top, area.width, HEAD);
        let body = rect(
            area.x,
            head.y + HEAD,
            area.width,
            area.height - top - HEAD - 3.,
        );
        let rows = self.source_extent(pair);
        let max = (rows as f64 * RH - body.height).max(0.);
        let middle = default_scroll(self.studio.traces.sample.unwrap_or(0), body.height, max);
        let scroll = (middle + self.studio.traces.dock_scroll).clamp(0., max);
        let num_w = if tiny { 42. } else { 52. };
        let avail = (area.width - num_w).max(0.);
        let cols = (avail / 124.).floor().clamp(2., 16.) as usize;
        let cell_w = avail / cols as f64;
        let mut references = vec![pair.x, Some(pair.y)];
        if let Some(ws) = pair.worksheet(self) {
            // Pin the two roles. Fill remaining space from the same
            // worksheet in order, even for disjoint or reversed pairs.
            let more = (pair.y.col + 1..ws.columns.len())
                .chain(0..pair.y.col)
                .map(|col| ColumnAt { col, ..pair.y })
                .filter(|&c| Some(c) != pair.x);
            references.extend(more.skip(self.studio.traces.extra).take(cols - 2).map(Some));
        }
        let cells = references
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                (
                    rect(
                        head.x + num_w + cell_w * i as f64,
                        head.y,
                        cell_w,
                        head.height,
                    ),
                    c,
                )
            })
            .collect();
        Some(Dock {
            row,
            key: t.key,
            pair,
            book,
            close,
            head,
            body,
            scroll,
            middle,
            max,
            cells,
        })
    }

    pub fn dock_at(&self, pos: Point) -> Option<Dock> {
        let a = self.dock_area()?;
        if contains(a, pos) && self.chrome().drawer.is_none() {
            self.dock(a)
        } else {
            None
        }
    }

    pub fn scroll_dock(&mut self, dx: f64, dy: f64) {
        let Some(d) = self.dock_area().and_then(|a| self.dock(a)) else {
            return;
        };
        if dx.abs() > dy.abs() && d.cells.len() > 2 {
            let n = d.pair.worksheet(self).map_or(0, |ws| ws.columns.len());
            let ui = &mut self.studio.traces;
            ui.extra_scroll -= dx;
            let steps = (ui.extra_scroll / 64.).trunc();
            ui.extra_scroll -= steps * 64.;
            let max = n.saturating_sub(
                d.cells.len().saturating_sub(2)
                    + 1
                    + usize::from(
                        d.pair
                            .x
                            .is_some_and(|x| x.book == d.pair.y.book && x.sheet == d.pair.y.sheet),
                    ),
            );
            ui.extra = ui.extra.saturating_add_signed(steps as isize).min(max);
        } else {
            self.studio.traces.dock_scroll = (d.scroll - dy).clamp(0., d.max) - d.middle;
        }
    }

    pub fn enter_sample(&mut self, d: &Dock, n: usize) {
        if n >= self.source_extent(d.pair) {
            return;
        }
        self.pick_trace(d.row, d.key, Some(n), true);
        let next = if (n as f64) * RH < d.scroll {
            n as f64 * RH
        } else if (n + 1) as f64 * RH > d.scroll + d.body.height {
            (n + 1) as f64 * RH - d.body.height
        } else {
            d.scroll
        };
        self.studio.traces.dock_scroll =
            next.clamp(0., d.max) - default_scroll(n, d.body.height, d.max);
    }

    pub fn dock_key(&mut self, key: u16) -> bool {
        if !matches!(key, 125 | 126 | 116 | 121 | 115 | 119 | 36 | 76) {
            return false;
        }
        let Some(d) = self.dock_area().and_then(|a| self.dock(a)) else {
            return false;
        };
        if matches!(key, 36 | 76) {
            self.open_plot_book();
            return true;
        }
        let n = self.studio.traces.sample.unwrap_or(0);
        let last = self.source_extent(d.pair).saturating_sub(1);
        let page = (d.body.height / RH).floor().max(1.) as usize;
        let row = match key {
            125 => n + 1,
            126 => n.saturating_sub(1),
            116 => n.saturating_sub(page),
            121 => n + page,
            115 => 0,
            _ => last,
        };
        self.enter_sample(&d, row.min(last));
        true
    }

    pub fn press_dock(&mut self, pos: Point, clicks: u32) -> bool {
        let Some(area) = self.dock_area().filter(|a| contains(*a, pos)) else {
            return false;
        };
        let Some(d) = self.dock(area) else {
            self.select_page(Page::Figure);
            return true;
        };
        match d.hit(pos) {
            Some(Target::Book) => self.open_plot_book(),
            Some(Target::Close) => self.select_page(Page::Figure),
            Some(Target::Row(n)) => {
                self.enter_sample(&d, n);
                if clicks > 1 {
                    self.open_plot_book()
                }
            }
            Some(Target::Column(i)) => {
                // Opening a different X book is explicit. Never infer
                // worksheet membership from adjacency or a column caption.
                if let Some(c) = d.cells[i].1 {
                    self.open_source_column(
                        c,
                        i > 1 || c.book != d.pair.y.book || c.sheet != d.pair.y.sheet,
                    );
                }
            }
            None => {}
        }
        true
    }

    pub fn dock_tip(&self, d: &Dock, pos: Point) -> Option<String> {
        match d.hit(pos)? {
            Target::Book => Some("Open the full workbook at the selected row".into()),
            Target::Close => Some("Close Source (G)".into()),
            Target::Column(i) => match d.cells[i].1 {
                None => Some("Implicit X: the sampling interval, else the row number".into()),
                Some(at) => {
                    let c = self.column_at(at)?;
                    let (book, sheet) = (
                        self.row_labels(at.book).0,
                        self.worksheet(at.book, at.sheet)?,
                    );
                    Some(format!(
                        "[{book}]{}!{}   {}  {}",
                        sheet.name, c.name, c.long_name, c.units
                    ))
                }
            },
            Target::Row(n) => {
                let (_, at) = d
                    .cells
                    .iter()
                    .find(|(b, _)| pos.x >= b.x && pos.x < b.x + b.width)?;
                let c = (*at)?;
                let masked = self.column_at(c)?.mask.contains(n);
                let value = crate::table::cell_exact(self.window(c.book)?, c.sheet, c.col, n);
                Some(format!(
                    "{}[{}] = {}{}",
                    self.column_at(c)?.name,
                    n + 1,
                    value,
                    if masked { " · Masked" } else { "" }
                ))
            }
        }
    }

    pub fn return_graph(&self) -> Option<usize> {
        let (graph, book) = self.studio.traces.return_to?;
        let row = self.ws.focused().current()?;
        if self.single() && self.window_id(row) == book && !self.show_warnings {
            self.row_of(graph)
        } else {
            None
        }
    }

    pub fn restore_plot(&mut self) {
        if let Some(row) = self.return_graph() {
            self.open_row(row, false);
            self.focus_page();
            self.select_page(Page::Source);
            self.studio.traces.return_to = None;
        }
    }

    pub fn draw_dock(&self, p: &mut Painter<'_>, area: Rect) {
        let th = p.th;
        p.lift(area, 16., false);
        p.round(area, 16., Some(th.panel), Some(th.line));
        if area.height < 60. {
            return;
        }
        p.clip(inset(area, 1.));
        let Some(d) = self.dock(area) else {
            let note = self
                .focused_graph()
                .and_then(|r| self.active_trace(r))
                .and_then(|s| s.pair.err())
                .unwrap_or("Choose another plot to view its source.");
            short(
                p,
                inset(area, 15.),
                note,
                13.,
                true,
                th.muted,
                HAlign::Center,
            );
            p.unclip();
            return;
        };
        let hover = |t: Target| self.hover == Hover::Dock(t);
        let cy = mid(d.book).y;
        let mut left = area.x + 14.;
        if area.width > 510. {
            let w = (d.book.x - left - 128.).clamp(116., 224.);
            let natural = p.text_width(&self.row_labels(d.pair.y.book).0, 13., true)
                + p.text_width(&self.sheet_name(d.pair.y.book, d.pair.y.sheet), 13., true)
                + 52.;
            self.source_path(p, rect(left, cy - 16., natural.min(w), 32.), d.pair, false);
            left += natural.min(w) + 12.;
            p.vline(left, cy - 10., cy + 10., th.line);
            left += 14.;
        }
        if let Some(t) = self.active_trace(d.row)
            && let Some(plot) = self.plot_at(d.row, t.key)
        {
            let color = crate::inspector::plotted_color(plot);
            p.round(rect(left, cy - 1.6, 22., 3.2), 1.6, Some(color), None);
            left += 30.;
            let width = p
                .text_width(&t.label, 13., true)
                .min((d.book.x - left - 78.).max(20.))
                .min(111.);
            short(
                p,
                rect(left, cy - 12., width, 24.),
                &t.label,
                13.,
                true,
                th.text,
                HAlign::Left,
            );
            left += width + 9.;
            let xmax = d.book.x - left;
            if xmax > 195. {
                let names = format!(
                    "{} (X) · {} (Y)",
                    plot.x.as_ref().map_or("Row", |c| c.column.as_str()),
                    plot.y.column
                );
                let w = p.text_width(&names, 12., false).min(xmax - 100.);
                short(
                    p,
                    rect(left, cy - 12., w, 24.),
                    &names,
                    12.,
                    false,
                    th.muted,
                    HAlign::Left,
                );
                left += w + 12.;
            }
            if let Some(n) = self.studio.traces.sample {
                let masked = [d.pair.x, Some(d.pair.y)]
                    .into_iter()
                    .flatten()
                    .any(|c| self.column_at(c).is_some_and(|s| s.mask.contains(n)));
                let label = format!("Row {}{}", n + 1, if masked { " · Masked" } else { "" });
                short(
                    p,
                    rect(left, cy - 12., d.book.x - left - 2., 24.),
                    &label,
                    12.,
                    false,
                    if masked { th.masked } else { th.muted },
                    HAlign::Left,
                );
            }
        }
        if hover(Target::Book) {
            p.round(inset(d.book, 3.), 8., Some(th.selected), None)
        }
        if d.book.width > 80. {
            p.text(
                d.book.x + 12.,
                cy,
                "Open Workbook",
                13.,
                true,
                th.link,
                HAlign::Left,
            )
        }
        p.symbol(
            Symbol::Open,
            d.book.x + d.book.width - 21.,
            cy,
            16.,
            th.link,
        );
        p.circle(
            mid(d.close),
            13.,
            Some(if hover(Target::Close) {
                th.line
            } else {
                th.inset
            }),
            None,
        );
        p.symbol(Symbol::Close, mid(d.close).x, cy, 14., th.muted);
        p.fill(d.head, th.well);
        p.hline(area.x, area.x + area.width, d.head.y, th.line);
        let gutter = d.cells[0].0.x - area.x;
        p.text(
            area.x + gutter / 2.,
            mid(d.head).y,
            "#",
            11.,
            false,
            th.muted,
            HAlign::Center,
        );
        for (i, (b, c)) in d.cells.iter().copied().enumerate() {
            let role = match i {
                0 => "X",
                1 => "Y",
                _ => match c.and_then(|c| self.column_at(c)).map(|c| c.designation) {
                    Some(Designation::X) => "X",
                    Some(Designation::Y) => "Y",
                    Some(Designation::Z) => "Z",
                    Some(Designation::XError) => "X±",
                    Some(Designation::YError) => "Y±",
                    _ => "",
                },
            };
            let mut name = c
                .and_then(|c| self.column_at(c))
                .map_or("Row", |c| c.name.as_str())
                .to_string();
            if !role.is_empty() {
                name.push_str(&format!("  ({role})"))
            }
            if i < 2 || hover(Target::Column(i)) {
                p.fill(b, th.selected);
                p.fill(rect(b.x, b.y, b.width, 2.), th.link)
            }
            short(
                p,
                inset(b, 4.),
                &name,
                11.8,
                i < 2,
                if i < 2 { th.selected_text } else { th.text },
                HAlign::Center,
            );
            p.vline(b.x, d.head.y, d.body.y, th.line);
        }
        p.hline(area.x, area.x + area.width, d.body.y - 1., th.line);
        p.clip(d.body);
        let begin = (d.scroll / RH).floor() as usize;
        let count = (d.body.height / RH).ceil() as usize + 1;
        for n in begin..(begin + count).min(self.source_extent(d.pair)) {
            let y = d.row_y(n);
            let cy = y + RH / 2.;
            let on = self.studio.traces.sample == Some(n);
            if on || hover(Target::Row(n)) {
                p.fill(
                    rect(area.x, y, area.width, RH),
                    if on { th.selected } else { th.inset },
                )
            }
            if on {
                p.fill(rect(area.x, y, 3., RH), th.link)
            }
            let label = format!("{}", n + 1);
            short(
                p,
                rect(area.x + 5., y, gutter - 12., RH),
                &label,
                11.8,
                on,
                if on { th.selected_text } else { th.muted },
                HAlign::Right,
            );
            for (i, (b, c)) in d.cells.iter().copied().enumerate() {
                let active = i < 2;
                let masked = c
                    .and_then(|at| self.column_at(at))
                    .is_some_and(|s| s.mask.contains(n));
                if active {
                    p.fill(
                        rect(b.x, y, b.width, RH),
                        if on {
                            th.accent
                        } else {
                            with_alpha(th.accent, if th.dark { 0.12 } else { 0.045 })
                        },
                    );
                }
                let ink = if on && active {
                    Color::WHITE
                } else if masked {
                    th.masked
                } else {
                    th.text
                };
                let value = self.source_value(c, n);
                let mut run = p.fit_run(mono(&value, 12., ink), (b.width - 20.).max(0.));
                run.bold = on && active;
                p.runs(b.x + b.width - 12., cy, vec![run], HAlign::Right);
                if masked {
                    p.circle(
                        Point { x: b.x + 6., y: cy },
                        2.4,
                        Some(if on && active {
                            Color::WHITE
                        } else {
                            th.masked
                        }),
                        None,
                    )
                }
                p.vline(b.x, y, y + RH, with_alpha(th.line, 0.65));
            }
            if !on {
                p.hline(
                    area.x,
                    area.x + area.width,
                    y + RH - 1.,
                    with_alpha(th.line, 0.62),
                )
            }
        }
        if d.max > 0. {
            let h = (d.body.height * d.body.height / (d.body.height + d.max)).max(21.);
            let y = d.body.y + (d.body.height - h) * d.scroll / d.max;
            p.round(
                rect(area.x + area.width - 6., y, 4., h),
                2.,
                Some(with_alpha(th.muted, 0.38)),
                None,
            );
        }
        p.unclip();
        p.unclip();
    }
}
