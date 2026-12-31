//! The graph inspector. Use the same buttons for drawing, input, tooltips
//! and scripted UI tests. Detailed style, axis and fit editors remain available.
use crate::layout::contains;
use crate::newgraph::COLORS;
use crate::paint::{Painter, inset, sans, stroke, with_alpha};
use crate::plotstyle::{self, Prop};
use crate::plotstyleview::{Ctl, NumField, PlotTab, col, shown_points};
use crate::selection::Selection;
use crate::studio::{Page, mid, rect};
use crate::symbols::Symbol;
use crate::trace::{Key, Trace};
use crate::view::{Drag, Hover, Viewer};
use exodus_model::{Connect, Plot, PlotKind, Window};
use exodus_scene::{Color, HAlign, PathCommand, Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Trace(Key),
    Details,
    Back,
    More,
    Fit,
    Process,
    Peaks,
    Color,
    Width,
    Edit(Ctl),
    Connect,
    Source,
    Open,
}

pub struct Panel {
    pub row: usize,
    pub max: f64,
    pub offset: f64,
    pub buttons: Vec<(Control, Rect)>,
    pub first: f64,
    pub rule: f64,
    pub source: f64,
    pub left: f64,
    pub right: f64,
}
impl Panel {
    pub fn hit(&self, p: Point) -> Option<(Control, Rect)> {
        self.buttons
            .iter()
            .copied()
            .rev()
            .find(|(_, r)| contains(*r, p))
    }
    pub fn button(&self, c: Control) -> Option<Rect> {
        self.buttons.iter().find(|(k, _)| *k == c).map(|(_, r)| *r)
    }
}

pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c)
    }
    out
}

pub fn plotted_color(p: &Plot) -> Color {
    col(if p.kind == PlotKind::Scatter {
        p.style.symbol_color.unwrap_or(p.style.color)
    } else {
        p.style.color
    })
}

/// Readable on either surface, with a neutral 1px keyline around pale
/// colours. No colour conversion is applied to the graph or the swatch.
pub fn short(
    p: &mut Painter<'_>,
    r: Rect,
    label: &str,
    size: f64,
    bold: bool,
    color: Color,
    align: HAlign,
) {
    if r.width < 3. {
        return;
    }
    let run = p.fit_run(sans(label, size, bold, color), r.width);
    let at = match align {
        HAlign::Left => r.x,
        HAlign::Center => mid(r).x,
        HAlign::Right => r.x + r.width,
    };
    p.runs(at, mid(r).y, vec![run], align);
}
pub fn property(p: &mut Painter<'_>, b: Rect, label: &str, value: &str) {
    let lw = (p.text_width(label, 12., false) + 10.).min(b.width * 0.57);
    short(
        p,
        rect(b.x, b.y, lw - 6., b.height),
        label,
        12.,
        false,
        p.th.muted,
        HAlign::Left,
    );
    short(
        p,
        rect(b.x + lw, b.y, b.width - lw, b.height),
        value,
        12.,
        true,
        p.th.text,
        HAlign::Right,
    );
}
pub fn capsule(p: &mut Painter<'_>, b: Rect, hover: bool) {
    p.round(
        rect(b.x, b.y + 1., b.width, b.height),
        9.,
        Some(with_alpha(p.th.shadow, 0.07)),
        None,
    );
    p.round(
        b,
        9.,
        Some(if hover { p.th.selected } else { p.th.field }),
        Some(p.th.line),
    );
}
pub fn segment(p: &mut Painter<'_>, b: Rect, chosen: bool, hover: bool) {
    if chosen {
        p.round(
            rect(b.x, b.y + 1.5, b.width, b.height),
            7.,
            Some(with_alpha(p.th.shadow, 0.12)),
            None,
        );
        p.round(b, 7., Some(p.th.raised), Some(with_alpha(p.th.line, 0.75)));
    } else if hover {
        p.round(b, 7., Some(p.th.field), None)
    }
}

pub fn connection(c: Connect) -> &'static str {
    match c {
        Connect::Straight => "Straight",
        Connect::NoLine => "No line",
        Connect::Spline => "Spline",
        Connect::BSpline => "B-spline",
        Connect::Bezier => "Bézier",
        Connect::Akima => "Akima",
        Connect::StepHorizontal => "Step horizontal",
        Connect::StepVertical => "Step vertical",
        Connect::StepHorizontalCenter => "Centered horizontal",
        Connect::StepVerticalCenter => "Centered vertical",
        Connect::Segments2 => "Pairs",
        Connect::Segments3 => "Triples",
    }
}

fn mini(p: &mut Painter<'_>, b: Rect, t: &Trace, plot: &Plot) {
    let ink = plotted_color(plot);
    let gray = 0.2126 * ink.r as f64 + 0.7152 * ink.g as f64 + 0.0722 * ink.b as f64;
    let weak = if p.th.dark { gray < 125. } else { gray > 184. };
    let mut path = Vec::new();
    let mut fill = vec![PathCommand::MoveTo(Point {
        x: b.x,
        y: b.y + b.height,
    })];
    let dots = plot.kind == PlotKind::Scatter
        || plot.style.connect == Connect::NoLine
        || t.mini.len() == 1;
    for (i, q) in t.mini.iter().enumerate() {
        let at = Point {
            x: b.x + q.x * b.width,
            y: b.y + q.y * b.height,
        };
        if dots {
            path.extend(crate::paint::circle_path(at, 1.3));
        } else {
            path.push(if i == 0 {
                PathCommand::MoveTo(at)
            } else {
                PathCommand::LineTo(at)
            });
            fill.push(PathCommand::LineTo(at));
        }
    }
    if path.is_empty() {
        p.symbol(Symbol::Graph, mid(b).x, mid(b).y, 20., ink);
        return;
    }
    if !dots {
        fill.push(PathCommand::LineTo(Point {
            x: b.x + b.width,
            y: b.y + b.height,
        }));
        p.path(fill, Some(with_alpha(ink, 0.095)), None);
    }
    let round = |ink, width| exodus_scene::Stroke {
        cap: exodus_scene::LineCap::Round,
        join: exodus_scene::LineJoin::Round,
        ..stroke(ink, width)
    };
    if weak {
        p.path(
            path.clone(),
            None,
            Some(round(
                with_alpha(p.th.text, 0.40),
                if dots { 1.25 } else { 3.6 },
            )),
        )
    }
    if dots {
        p.path(path, Some(ink), None)
    } else {
        p.path(path, None, Some(round(ink, 2.25)))
    }
}

/// The detailed panels contain variable numbers of lines (wrapped titles,
/// parameter constraints, fit results, statistics). Keep one offset per
/// active editor. Changes to values shouldn't throw you back to its top.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DetailKey {
    window: Option<exodus_model::WindowId>,
    selection: std::mem::Discriminant<Selection>,
    shape: Option<crate::gridsel::Shape>,
    fit: bool,
    formula: bool,
    compare: bool,
    analysis: crate::analysisview::Tab,
}

#[derive(Default)]
pub struct DetailScroll {
    key: Option<DetailKey>,
    pub offset: f64,
    pub height: f64,
}

pub fn scroll_thumb(p: &mut Painter<'_>, ins: Rect, offset: f64, max: f64) {
    if max <= 0. || ins.height < 32. {
        return;
    }
    let h = (ins.height * ins.height / (ins.height + max)).max(32.);
    let y = ins.y + (ins.height - h) * offset / max;
    p.round(
        rect(ins.x + ins.width - 6., y + 3., 4., h - 6.),
        2.,
        Some(with_alpha(p.th.muted, 0.42)),
        None,
    );
}

impl Viewer {
    fn detail_key(&self) -> DetailKey {
        DetailKey {
            window: self.ws.focused().current().map(|r| self.window_id(r)),
            selection: std::mem::discriminant(&self.sel),
            shape: match self.sel {
                Selection::Cells { grid, .. } => Some(grid.shape),
                _ => None,
            },
            fit: self.style.tab == PlotTab::Fit && matches!(self.sel, Selection::Plot { .. }),
            formula: self.set_values.is_some(),
            compare: self.page_mode() == Page::Compare,
            analysis: self.analysis.tab,
        }
    }

    pub fn detail_contents(&self, ins: Rect) -> Rect {
        let d = &self.studio.details;
        if d.key == Some(self.detail_key()) {
            let offset = d.offset.min((d.height - ins.height).max(0.));
            rect(ins.x, ins.y - offset, ins.width, ins.height + offset)
        } else {
            ins
        }
    }

    pub fn detail_inspector(&self) -> Option<Rect> {
        self.chrome().inspector.map(|r| self.detail_contents(r))
    }

    pub fn record_panel_height(&mut self, viewport: Rect, panel: Rect, height: f64) -> bool {
        let max = (height - viewport.height).max(0.);
        let offset = viewport.y - panel.y;
        self.studio.details = DetailScroll {
            key: Some(self.detail_key()),
            height,
            offset: offset.min(max),
        };
        // A shorter message or fewer fit parameters may eliminate the last page.
        offset > max + 0.01
    }

    pub fn marker_matches(&self, row: usize) -> bool {
        let Selection::Rows { book, sheet, rows } = &self.sel else {
            return false;
        };
        let Some(pair) = self.active_trace(row).and_then(|s| s.pair.ok()) else {
            return false;
        };
        rows.len() == 1
            && rows.first().copied() == self.studio.traces.sample
            && *book == self.window_id(pair.y.book)
            && pair.worksheet(self).is_some_and(|s| s.name == *sheet)
    }
    /// The small editor is for one actual plot. A group, fit, object,
    /// worksheet selection or axis gets its own specialized inspector.
    pub fn inspector_row(&self) -> Option<usize> {
        if !self.single() || self.page_mode() == Page::Compare || self.show_warnings {
            return None;
        }
        let row = self.focused_graph()?;
        if self.shows_origin_picture(row) || self.active_trace(row).is_none() {
            return None;
        }
        match self.sel {
            Selection::None => Some(row),
            Selection::Plot { graph, .. }
                if graph == row
                    && self.style.group.is_none()
                    && self.style.tab == PlotTab::Style =>
            {
                Some(row)
            }
            Selection::Rows { .. } if self.marker_matches(row) => Some(row),
            _ => None,
        }
    }

    pub fn plot_panel_active(&self, t: usize) -> bool {
        self.inspector_row() == Some(t) && !self.studio.traces.advanced
    }

    pub fn plot_panel(&self, ins: Rect) -> Option<Panel> {
        use Control::*;
        let row = self.inspector_row()?;
        if self.heat_selected() {
            return None;
        }
        let ui = &self.studio.traces;
        if ui.details && self.sel == Selection::None
            || ui.advanced && matches!(self.sel, Selection::Plot { .. })
        {
            return None;
        }
        let drawer = self.size.width < crate::layout::INSPECTOR_BREAK;
        let mx = if ins.width < 270. { 14. } else { 23. };
        let (x, right) = (ins.x + mx, ins.x + ins.width - mx);
        let width = (right - x).max(0.);
        let h = if drawer { 48. } else { 47. };
        let n = ui.items.len();
        let style = 54. + h * n as f64 + 12.;
        let src = style + 200.;
        let full = src
            + if self.page_mode() == Page::Source {
                219.
            } else {
                240.
            };
        let max = (full - ins.height).max(0.);
        let offset = ui.offset.clamp(0., max);
        let first = ins.y - offset;
        let rule = first + style;
        let source = first + src;
        let mut buttons = vec![(Details, rect(right - 94., first + 14., 100., 43.))];
        let active = self.active_trace(row).map(|t| t.key);
        for (i, t) in ui.items.iter().enumerate() {
            let y = first + 54. + i as f64 * h;
            if active == Some(t.key) || y + h >= ins.y && y <= ins.y + ins.height {
                buttons.push((Trace(t.key), rect(x - 10., y, width + 20., h - 2.)));
            }
        }
        let quarter = (width - 6.) / 4.;
        for (i, c) in [More, Fit, Process, Peaks].into_iter().enumerate() {
            let at = x + 3. + i as f64 * quarter;
            buttons.push((c, rect(at, rule + 22., quarter, 29.)));
        }
        let mapped = active
            .and_then(|k| self.plot_at(row, k))
            .is_some_and(|p| p.kind == exodus_model::PlotKind::ColorMap);
        buttons.push((Color, rect(right - 117., rule + 70., 117., 34.)));
        buttons.push((
            Width,
            rect(x + 56., rule + 111., (width - 157.).max(20.), 36.),
        ));
        buttons.push((Edit(Ctl::WMinus), rect(right - 100., rule + 112., 26., 34.)));
        buttons.push((Edit(Ctl::WField), rect(right - 74., rule + 112., 48., 34.)));
        buttons.push((Edit(Ctl::WPlus), rect(right - 26., rule + 112., 26., 34.)));
        buttons.push((Connect, rect(x + 82., rule + 152., width - 82., 36.)));
        if mapped {
            // A colour map has none of these; its own controls come with its row above.
            buttons.retain(|b| {
                !matches!(
                    b.0,
                    Color | Width | Connect | Edit(Ctl::WMinus | Ctl::WField | Ctl::WPlus)
                )
            });
        }
        buttons.push((Open, rect(x, source + 9., width, 78.)));
        if self.page_mode() != Page::Source {
            buttons.push((Source, rect(x, source + 185., width, 35.)))
        }
        if ui.palette {
            let b = rect(x, rule + 106., width, 124.);
            for i in 0..COLORS.len() {
                let w = (width - 16.) / 6.;
                buttons.push((
                    Edit(Ctl::Swatch(i)),
                    rect(
                        x + 8. + (i % 6) as f64 * w,
                        b.y + 6. + (i / 6) as f64 * 36.,
                        w,
                        36.,
                    ),
                ));
            }
            buttons.push((Edit(Ctl::Hex), rect(x + 12., b.y + 81., width - 24., 32.)));
        }
        Some(Panel {
            row,
            max,
            offset,
            buttons,
            first,
            rule,
            source,
            left: x,
            right,
        })
    }

    fn picked(&self, c: Control) -> bool {
        self.hover == Hover::PlotControl(c)
    }
    pub fn panel_back(&self, ins: Rect) -> Option<Rect> {
        let in_style = matches!(self.sel, Selection::Plot { .. })
            && self.style.tab == PlotTab::Style
            && self.style.group.is_none();
        let show = self.studio.traces.advanced && in_style
            || self.studio.traces.details && self.sel == Selection::None;
        (show && self.inspector_row().is_some()).then_some(rect(
            ins.x + ins.width - 82.,
            ins.y + 5.,
            73.,
            28.,
        ))
    }
    pub fn panel_target(&self, ins: Rect, pos: Point) -> Option<(Control, Rect)> {
        if let Some(b) = self.panel_back(self.detail_contents(ins))
            && contains(b, pos)
        {
            return Some((Control::Back, b));
        }
        self.plot_panel(ins)?.hit(pos)
    }
    pub fn palette_target(&self, pos: Point) -> Option<Control> {
        let ins = self
            .chrome()
            .inspector
            .filter(|&ins| crate::layout::contains(ins, pos))?;
        let (c, _) = self.panel_target(ins, pos)?;
        matches!(c, Control::Color | Control::Edit(Ctl::Hex | Ctl::Swatch(_))).then_some(c)
    }

    pub fn panel_tip(&self, ins: Rect, pos: Point) -> Option<String> {
        let (cmd, _) = self.panel_target(ins, pos)?;
        self.panel_description(cmd)
    }

    pub fn panel_description(&self, cmd: Control) -> Option<String> {
        use Control::*;
        let row = self.focused_graph()?;
        Some(match cmd {
            Trace(key) => {
                let t = self.trace_list(row).iter().find(|s| s.key == key)?;
                let p = self.plot_at(row, key)?;
                let name = if t.annotated { "Drawing label" } else { "Plot" };
                format!(
                    "{name} {} · Layer {}, plot {} · [{}]{}!{} vs {}",
                    t.label,
                    key.layer + 1,
                    key.plot + 1,
                    p.y.book,
                    p.y.sheet,
                    p.y.column,
                    p.x.as_ref().map_or("row", |c| c.column.as_str())
                )
            }
            Details => "Graph details, axes and hidden plots".into(),
            Fit => "Fit a curve to this plot".into(),
            Process => "Smooth, differentiate, spectrum and more, with a live preview".into(),
            Peaks => "Baseline, peaks and their fit on the graph".into(),
            More => "Edit plot type, symbols, line style and visibility".into(),
            Back => "Back to plots".into(),
            Source => "Show the data below the figure (S)".into(),
            Open => "Open workbook at this row".into(),
            Width => "Drag to change the line width. Escape cancels.".into(),
            Connect => "How to connect the points".into(),
            Color => "Change the plot color".into(),
            Edit(Ctl::Swatch(i)) => plotstyle::hex(COLORS[i]),
            Edit(Ctl::Hex) => "Enter a hexadecimal color".into(),
            Edit(Ctl::WField) => "Enter width in points".into(),
            Edit(Ctl::WMinus) => "Decrease by 0.25 pt".into(),
            Edit(_) => "Increase by 0.25 pt".into(),
        })
    }

    pub fn draw_plot_panel(&self, p: &mut Painter<'_>, ins: Rect, pn: &Panel) {
        use Control::*;
        let th = p.th;
        p.fill(ins, th.win);
        p.vline(ins.x, ins.y + 6., ins.y + ins.height - 16., th.line);
        let (x, right, y) = (pn.left, pn.right, pn.first);
        let w = right - x;
        let row = pn.row;
        let Some(active) = self.active_trace(row) else {
            return;
        };
        let Some(plot) = self.plot_at(row, active.key) else {
            return;
        };
        p.text(x, y + 36., "Plots", 15.5, true, th.text, HAlign::Left);
        let details = pn.button(Details).unwrap();
        let ink = if self.picked(Details) {
            th.link
        } else {
            th.muted
        };
        p.text(
            right - 19.,
            y + 36.,
            &format!("Layer {}", active.key.layer + 1),
            11.5,
            false,
            ink,
            HAlign::Right,
        );
        p.symbol(Symbol::More, right - 6., mid(details).y, 15., ink);
        if let Some(mut b) = pn.button(Trace(active.key)) {
            if let Some(i) = self.motion.slides.shown(&crate::animate::Slide::Plot) {
                let step = if self.size.width < crate::layout::INSPECTOR_BREAK {
                    48.
                } else {
                    47.
                };
                b.y = pn.first + 54. + i * step;
            }
            p.round(b, 10., Some(th.selected), None)
        }
        for (c, b) in pn.buttons.iter().copied() {
            let Trace(key) = c else { continue };
            let Some(t) = self.trace_list(row).iter().find(|t| t.key == key) else {
                continue;
            };
            let Some(plot) = self.plot_at(row, key) else {
                continue;
            };
            let on = active.key == key;
            if !on && self.picked(c) {
                p.round(b, 10., Some(th.inset), None)
            }
            let cy = mid(b).y;
            let mw = if w < 218. { 40. } else { 58. };
            mini(p, rect(x + 1., cy - 9.5, mw, 19.), t, plot);
            let xy = format!(
                "{} vs {}",
                plot.y.column,
                plot.x.as_ref().map_or("row", |c| c.column.as_str())
            );
            let label_x = x + mw + 13.;
            let info_w = p.text_width(&xy, 11.5, false).min(w * 0.33);
            let label_w = (right - 32. - info_w - label_x).max(0.);
            short(
                p,
                rect(label_x, b.y, label_w, b.height),
                &t.label,
                13.,
                true,
                th.text,
                HAlign::Left,
            );
            let ink = if on { th.selected_text } else { th.muted };
            short(
                p,
                rect(right - 24. - info_w, b.y, info_w, b.height),
                &xy,
                11.5,
                false,
                ink,
                HAlign::Right,
            );
            if on {
                p.symbol(Symbol::Check, right - 6., cy, 16., th.link)
            }
        }
        let rule = pn.rule;
        let button = |c| pn.button(c).unwrap();
        p.hline(x, right, rule, th.line);
        p.round(rect(x, rule + 19., w, 35.), 9., Some(th.inset), None);
        for (c, s) in [
            (More, "Style"),
            (Fit, "Fit"),
            (Process, "Process"),
            (Peaks, "Peaks"),
        ] {
            let b = button(c);
            segment(p, b, c == More, self.picked(c));
            p.text(
                mid(b).x,
                mid(b).y,
                s,
                12.5,
                c == More,
                th.text,
                HAlign::Center,
            );
        }
        if plot.kind == exodus_model::PlotKind::ColorMap {
            for (i, line) in ["Colours and levels:", "click the plot above."]
                .iter()
                .enumerate()
            {
                let y = pn.rule + 88. + 18. * i as f64;
                p.text(x, y, line, 12.5, false, th.muted, HAlign::Left);
            }
        } else {
            let color = button(Color);
            p.text(
                x,
                mid(color).y,
                "Color",
                12.5,
                false,
                th.muted,
                HAlign::Left,
            );
            capsule(p, inset(color, 1.), self.picked(Color));
            p.round(
                rect(color.x + 8., color.y + 8., 24., 18.),
                4.,
                Some(col(plot.style.color)),
                Some(with_alpha(th.text, 0.12)),
            );
            p.text(
                color.x + 39.,
                mid(color).y,
                &plotstyle::hex(plot.style.color),
                11.8,
                true,
                th.text,
                HAlign::Left,
            );
            p.symbol(Symbol::Down, right - 12., mid(color).y, 12., th.muted);
            let track = button(Width);
            let y = mid(track).y;
            p.text(x, y, "Width", 12.5, false, th.muted, HAlign::Left);
            let (current, max) = self.width_display(plot);
            let enabled = plot.kind != PlotKind::Scatter;
            let rail = inset(track, 6.);
            let cx = rail.x + rail.width * (current / max).clamp(0., 1.);
            p.round(
                rect(rail.x, y - 3., rail.width, 6.),
                3.,
                Some(th.line),
                None,
            );
            if enabled {
                p.round(
                    rect(rail.x, y - 2.5, cx - rail.x, 5.),
                    2.5,
                    Some(th.accent),
                    None,
                );
                p.circle(
                    Point { x: cx, y: y + 1.5 },
                    8.,
                    Some(with_alpha(th.shadow, 0.16)),
                    None,
                );
                p.circle(
                    Point { x: cx, y },
                    7.5,
                    Some(exodus_scene::Color::WHITE),
                    Some(stroke(with_alpha(th.shadow, 0.18), 1.)),
                );
            }
            let step = rect(right - 100., y - 15., 100., 30.);
            capsule(p, step, false);
            for (c, s) in [(Ctl::WPlus, Symbol::Plus), (Ctl::WMinus, Symbol::Minus)] {
                let b = button(Edit(c));
                if self.picked(Edit(c)) {
                    p.round(inset(b, 3.), 6., Some(th.inset), None)
                }
                p.symbol(
                    s,
                    mid(b).x,
                    y,
                    13.,
                    if enabled { th.muted } else { th.line },
                );
            }
            let label = if enabled {
                format!("{} pt", shown_points(current))
            } else {
                "—".into()
            };
            short(
                p,
                button(Edit(Ctl::WField)),
                &label,
                11.5,
                true,
                th.text,
                HAlign::Center,
            );
            if let Some(e) = &self.style.edit
                && let Some(b) = self.compact_field(pn, e.field)
            {
                self.edit_box(p, b, &e.edit, false)
            }
            let con = button(Connect);
            let y = mid(con).y;
            p.text(x, y, "Connection", 12.5, false, th.muted, HAlign::Left);
            if self.picked(Connect) {
                p.round(con, 8., Some(th.inset), None)
            }
            let name = if enabled {
                connection(plot.style.connect)
            } else {
                "Symbols only"
            };
            let size = p.text_width(name, 12., false);
            if size + 50. < con.width {
                let px = right - size - 48.;
                let s = |x: f64, dy: f64| Point {
                    x: px + x,
                    y: y + dy,
                };
                let path = match plot.style.connect {
                    exodus_model::Connect::Straight => vec![
                        PathCommand::MoveTo(s(0., 5.)),
                        PathCommand::LineTo(s(24., -5.)),
                    ],
                    _ => vec![
                        PathCommand::MoveTo(s(0., 5.)),
                        PathCommand::CubicTo(s(12., 6.), s(8., -10.), s(24., -4.)),
                    ],
                };
                p.path(path, None, Some(stroke(th.text, 1.35)));
            }
            short(
                p,
                rect(con.x, con.y, con.width - 17., con.height),
                name,
                12.,
                false,
                th.text,
                HAlign::Right,
            );
            p.symbol(Symbol::Down, right - 6., y, 12., th.muted);
        }
        self.draw_source_info(p, pn, active, plot);
        if self.studio.traces.palette {
            let b = rect(x, rule + 106., w, 124.);
            p.lift(b, 14., false);
            p.round(b, 14., Some(th.raised), Some(th.line));
            for (i, c) in COLORS.iter().enumerate() {
                let cmd = Edit(Ctl::Swatch(i));
                let at = mid(button(cmd));
                p.circle(
                    at,
                    12.,
                    Some(col(*c)),
                    Some(stroke(with_alpha(th.text, 0.1), 1.)),
                );
                if plot.style.color == *c || self.picked(cmd) {
                    p.circle(at, 15., None, Some(stroke(th.link, 1.75)))
                }
            }
            let b = button(Edit(Ctl::Hex));
            capsule(p, b, self.picked(Edit(Ctl::Hex)));
            p.text(
                mid(b).x,
                mid(b).y,
                "Enter Hex Color…",
                12.5,
                true,
                th.text,
                HAlign::Center,
            );
        }
        scroll_thumb(p, ins, pn.offset, pn.max);
    }

    fn draw_source_info(&self, p: &mut Painter<'_>, pn: &Panel, t: &Trace, plot: &Plot) {
        let th = p.th;
        let (x, right, y) = (pn.left, pn.right, pn.source);
        let w = right - x;
        let line = |dy: f64| rect(x, y + dy, w, 26.);
        p.hline(x, right, y, th.line);
        p.text(x, y + 33., "Source", 15.5, true, th.text, HAlign::Left);
        let Ok(pair) = t.pair else {
            short(
                p,
                line(50.),
                t.pair.unwrap_err(),
                12.,
                true,
                th.warn,
                HAlign::Left,
            );
            short(
                p,
                line(78.),
                &format!("[{}]{}!{}", plot.y.book, plot.y.sheet, plot.y.column),
                12.,
                false,
                th.muted,
                HAlign::Left,
            );
            return;
        };
        let open = self.picked(Control::Open);
        p.symbol(
            Symbol::Open,
            right - 9.,
            y + 32.,
            16.,
            if open { th.link } else { th.muted },
        );
        self.source_path(p, rect(x, y + 49., w, 33.), pair, open);
        let (xname, yname) = (
            plot.x.as_ref().map_or("Row", |c| c.column.as_str()),
            plot.y.column.as_str(),
        );
        let offset = if plot.x_offset != 0. {
            format!("X {:+.4}, Y {:+.4}", plot.x_offset, plot.y_offset)
        } else if plot.y_offset == 0. {
            "None".into()
        } else {
            format!("{:+.4}", plot.y_offset)
        };
        if self.page_mode() == Page::Source
            && let Some(n) = self.studio.traces.sample
        {
            let b = rect(x, y + 91., w, 108.);
            p.round(b, 12., Some(th.inset), None);
            let inner = |i: usize| rect(x + 12., b.y + 8. + i as f64 * 23., w - 24., 23.);
            short(
                p,
                inner(0),
                &format!("Row {}", n + 1),
                12.5,
                true,
                th.text,
                HAlign::Left,
            );
            short(
                p,
                rect(x + w * 0.49, b.y + 8., w * 0.51 - 12., 23.),
                &t.label,
                12.,
                false,
                th.muted,
                HAlign::Right,
            );
            property(
                p,
                inner(1),
                &format!("{xname} · X"),
                &self.source_value(pair.x, n),
            );
            property(
                p,
                inner(2),
                &format!("{yname} · Y"),
                &self.source_value(Some(pair.y), n),
            );
            property(p, inner(3), "Y display offset", &offset);
            return;
        }
        property(
            p,
            line(88.),
            "Columns",
            &format!("{xname} (X)   {yname} (Y)"),
        );
        let shown = count(t.points.len());
        let total = t
            .valid
            .filter(|&n| n > t.points.len())
            .map_or(shown.clone(), |n| format!("{shown} of {}", count(n)));
        property(p, line(115.), "Visible points", &total);
        property(p, line(142.), "Y display offset", &offset);
        if let Some(b) = pn.button(Control::Source) {
            capsule(p, b, self.picked(Control::Source));
            let m = mid(b);
            p.symbol(Symbol::Source, m.x - 46., m.y, 16., th.text);
            p.text(
                m.x + 10.,
                m.y,
                "Show Source",
                12.5,
                true,
                th.text,
                HAlign::Center,
            );
        }
    }

    pub fn compact_field(&self, pn: &Panel, f: NumField) -> Option<Rect> {
        match f {
            NumField::Hex => pn.button(Control::Color),
            NumField::Width => pn
                .button(Control::Edit(Ctl::WField))
                .map(|r| inset(r, -11.))
                .map(|r| rect(r.x, r.y + 12., r.width, 32.)),
            _ => None,
        }
    }

    fn width_display(&self, plot: &Plot) -> (f64, f64) {
        if let Drag::LineWidth { value, max, .. } = self.drag {
            return (value, max);
        }
        let current = plot.style.line_width;
        (current, current.max(10.))
    }

    pub fn preview_width(&mut self, pos: Point) {
        let Drag::LineWidth {
            row,
            key,
            rail,
            max,
            ref mut value,
        } = self.drag
        else {
            return;
        };
        let now = (((pos.x - rail.x) / rail.width.max(1.)).clamp(0., 1.) * max * 4.).round() / 4.;
        if *value == now {
            return;
        }
        *value = now;
        if let Some(Window::Graph(g)) = self.window(row) {
            let mut clone = g.clone();
            if let Some(p) = clone
                .layers
                .get_mut(key.layer)
                .and_then(|l| l.plots.get_mut(key.plot))
            {
                plotstyle::set_width(&mut p.style, now);
                let data = exodus_plot::ProjectData::from_project(&self.project);
                self.studio.line_preview = exodus_plot::layout(&clone, &data, &self.metrics).ok();
            }
        }
    }

    pub fn finish_width(&mut self, row: usize, key: Key, value: f64) {
        self.studio.line_preview = None;
        if self.sel
            == (Selection::Plot {
                graph: row,
                layer: key.layer,
                plot: key.plot,
            })
            && value.is_finite()
        {
            self.style_run(Prop::Width, false, "Line width", &move |s, _| {
                plotstyle::set_width(s, value)
            });
        }
    }

    pub fn change_connection(&mut self, to: Connect) {
        self.style_run(
            Prop::Line,
            to == Connect::NoLine,
            "Connection",
            &move |s, _| s.connect = to,
        );
        self.style_feedback();
    }

    pub fn style_feedback(&mut self) {
        if let Some(s) = self.style.note.clone() {
            self.flash = Some(s)
        }
    }

    fn connections(&mut self, at: Rect) {
        use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem};
        use Connect::*;
        let Some(row) = self.focused_graph() else {
            return;
        };
        let Some(current) = self
            .active_trace(row)
            .and_then(|s| self.plot_at(row, s.key))
            .map(|p| p.style.connect)
        else {
            return;
        };
        let options = [
            Straight,
            Spline,
            BSpline,
            Bezier,
            StepHorizontal,
            StepVertical,
            StepHorizontalCenter,
            StepVerticalCenter,
            Segments2,
            Segments3,
            NoLine,
        ];
        let entries = options
            .into_iter()
            .map(|c| {
                Some(MenuItem::new(connection(c), MenuCmd::Connection(c)).checked(c == current))
            })
            .collect();
        self.context_menu = Some(ContextMenu::new(
            Point {
                x: at.x,
                y: at.y + at.height,
            },
            entries,
        ));
    }

    pub fn panel_scroll(&mut self, dy: f64) {
        if let Some(panel) = self.chrome().inspector.and_then(|i| self.plot_panel(i)) {
            self.studio.traces.offset = (panel.offset - dy).clamp(0., panel.max);
        } else if let Some(ins) = self.chrome().inspector {
            let d = &mut self.studio.details;
            d.offset = (d.offset - dy).clamp(0., (d.height - ins.height).max(0.));
        }
    }

    pub fn press_panel(&mut self, ins: Rect, pos: Point, shift: bool) -> bool {
        if let Some((cmd, b)) = self.panel_target(ins, pos) {
            self.do_panel(cmd, b, pos, shift);
            return true;
        }
        self.plot_panel(ins).is_some()
    }

    pub fn do_panel(&mut self, cmd: Control, b: Rect, pos: Point, shift: bool) {
        use Control::*;
        let Some(row) = self.focused_graph() else {
            return;
        };
        let Some(key) = self.active_trace(row).map(|t| t.key) else {
            return;
        };
        let palette = std::mem::take(&mut self.studio.traces.palette);
        match cmd {
            Trace(k) if shift => {
                if !matches!(self.sel, Selection::Plot { .. }) {
                    self.click_plot(row, key.layer, key.plot, false)
                }
                self.click_plot(row, k.layer, k.plot, true);
            }
            Trace(k) => {
                self.pick_trace(row, k, None, self.page_mode() == Page::Source);
            }
            Details => {
                self.sel = Selection::None;
                self.studio.traces.details = true;
                self.studio.traces.advanced = false;
            }
            Back => {
                self.studio.traces.details = false;
                self.studio.traces.advanced = false;
            }
            Open => self.open_plot_book(),
            Source => {
                self.select_page(Page::Source);
                if self.page_mode() == Page::Source {
                    self.studio.drawer = None
                }
            }
            _ => {
                self.pick_trace(row, key, None, false);
                let ctl = match cmd {
                    Width => Ctl::WField,
                    Connect => Ctl::Dash(0),
                    Color => Ctl::Hex,
                    Edit(ctl) => ctl,
                    _ => Ctl::TabStyle,
                };
                if let Some(why) = self.style_refusal(ctl) {
                    self.flash = Some(why);
                    return;
                }
                match cmd {
                    Color => {
                        self.studio.traces.palette = !palette;
                        let ins = self.chrome().inspector.unwrap_or(b);
                        if !palette {
                            self.panel_scroll(-(b.y + b.height + 136. - ins.y - ins.height).max(0.))
                        }
                    }
                    Width => {
                        let Some(p) = self.plot_at(row, key) else {
                            return;
                        };
                        let max = self.width_display(p).1;
                        self.drag = Drag::LineWidth {
                            row,
                            key,
                            rail: inset(b, 6.),
                            max,
                            value: p.style.line_width,
                        };
                        self.preview_width(pos);
                    }
                    Connect => self.connections(b),
                    Edit(ctl) => {
                        self.style_do(ctl);
                        self.style_feedback()
                    }
                    Fit => self.style_do(Ctl::TabFit),
                    Process => self.style_do(Ctl::TabProcess),
                    Peaks => self.style_do(Ctl::TabPeaks),
                    More => self.studio.traces.advanced = true,
                    _ => {}
                }
            }
        }
    }
}
