//! The Process panel of the inspector: choose a curve operation, see its result while the
//! parameters change, and Apply writes it as new columns. Also the measures of a selected
//! range of points, and the controls the peak workspace (`peaksview.rs`) shares.
//!
//! Every control is drawn and registered under a name ([`Curves::hits`]); clicks, tooltips
//! and scripts (`cu:NAME`) all go through those names.

use crate::edit::Command;
use crate::figure::Placement;
use crate::ink::Inks;
use crate::interact::ProjectAxes;
use crate::job::Job;
use crate::layout::INSPECTOR_PAD;
use crate::newgraph::{self, GraphChange, XRole};
use crate::paint::{self, Painter, inset, sans, stroke, with_alpha};
use crate::peaksview::Peaks;
use crate::platform::Modifiers;
use crate::plotstyle::{PlotEdit, StyleChange};
use crate::plotstyleview::PlotTab;
use crate::process::{
    self, BaseMethod, BaselineSpec, DETRENDS, METHODS, Op, Out, OutCol, Place, Series, TAPERS,
};
use crate::selection::Selection;
use crate::sheetedit::{self, SheetChange};
use crate::textedit::{Outcome, TextEdit};
use crate::view::Viewer;
use exodus_model::{
    Cell, Column, ColumnData, ColumnRef, Designation, Plot, PlotKind, Window, WindowId,
};
use exodus_plot::AxisMap;
use exodus_scene::{Color, HAlign, LineJoin, PathCommand, Point, Rect, Stroke};
use exodus_signal::curves::Normalization;
use exodus_signal::is_missing;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// Above this many points previews are computed on their own thread.
pub const HEAVY: usize = 5_000;

pub fn hash(parts: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    h.finish().max(1)
}

/// The columns of one curve.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveRef {
    pub y: ColumnRef,
    pub x: Option<ColumnRef>,
}

/// What the panel works on.
#[derive(Clone, Debug)]
pub struct Target {
    pub curve: CurveRef,
    /// Tree row, layer and plot, when it was chosen in a graph.
    pub graph: Option<(usize, usize, usize)>,
}

#[derive(Default)]
pub struct Curves {
    /// The operations with the parameters last used.
    pub ops: Vec<Op>,
    /// The one being previewed.
    pub current: Option<usize>,
    /// The other curves chosen for it.
    pub others: Vec<CurveRef>,
    /// The panel is open for this column of a sheet (book, sheet, column).
    pub cells: Option<(WindowId, String, String)>,
    pub job: Job<u64, (u64, Result<Out, String>)>,
    /// The input of the preview now wanted.
    pub key: u64,
    pub peaks: Peaks,
    /// Every control of the inspector as drawn: name and box.
    pub hits: Vec<(String, Rect)>,
    /// The number field being typed into.
    pub edit: Option<(String, TextEdit)>,
    pub refusal: Option<String>,
}

impl Curves {
    pub fn hit(&self, p: Point) -> Option<&str> {
        self.hits
            .iter()
            .rev()
            .find(|(_, r)| crate::layout::contains(*r, p))
            .map(|(n, _)| n.as_str())
    }

    pub fn rect(&self, name: &str) -> Option<Rect> {
        self.hits.iter().find(|(n, _)| n == name).map(|(_, r)| *r)
    }

    pub fn pending(&self) -> bool {
        self.job.pending() || self.peaks.job.pending()
    }
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// The column of a panel: where the next control goes.
pub struct Flow {
    pub x: f64,
    pub w: f64,
    pub y: f64,
}

impl Viewer {
    // -- controls ----------------------------------------------------------------------------

    pub fn an_button(
        &mut self,
        p: &mut Painter<'_>,
        name: &str,
        b: Rect,
        label: &str,
        (chosen, enabled): (bool, bool),
    ) {
        let th = p.th;
        let fill = if chosen { th.selected } else { th.field };
        p.round(b, 6.0, Some(fill), Some(th.line));
        let color = if !enabled {
            th.muted
        } else if chosen {
            th.selected_text
        } else {
            th.text
        };
        let run = p.fit_run(sans(label, 12.0, chosen, color), b.width - 8.0);
        p.runs(
            b.x + b.width / 2.0,
            b.y + b.height / 2.0,
            vec![run],
            HAlign::Center,
        );
        self.curves.hits.push((name.into(), b));
    }

    /// Buttons `name:0`, `name:1`, ... in rows of `per`.
    pub fn an_choices(
        &mut self,
        p: &mut Painter<'_>,
        f: &mut Flow,
        name: &str,
        labels: &[&str],
        at: Option<usize>,
        per: usize,
    ) {
        let w = f.w / per as f64;
        for (i, label) in labels.iter().enumerate() {
            let b = rect(
                f.x + (i % per) as f64 * w,
                f.y + (i / per) as f64 * 26.0,
                w - 4.0,
                23.0,
            );
            self.an_button(p, &format!("{name}:{i}"), b, label, (at == Some(i), true));
        }
        f.y += labels.len().div_ceil(per) as f64 * 26.0 + 4.0;
    }

    /// A labelled number: `name-` and `name+` step it (when `steps`), `name` types it.
    pub fn an_number(
        &mut self,
        p: &mut Painter<'_>,
        f: &mut Flow,
        name: &str,
        label: &str,
        value: &str,
        steps: bool,
    ) {
        let th = p.th;
        p.text(f.x, f.y + 12.0, label, 12.0, false, th.muted, HAlign::Left);
        let right = f.x + f.w;
        let field = if steps {
            self.an_button(
                p,
                &format!("{name}-"),
                rect(right - 132.0, f.y, 22.0, 24.0),
                "\u{2212}",
                (false, true),
            );
            self.an_button(
                p,
                &format!("{name}+"),
                rect(right - 22.0, f.y, 22.0, 24.0),
                "+",
                (false, true),
            );
            rect(right - 106.0, f.y, 80.0, 24.0)
        } else {
            rect(right - 132.0, f.y, 132.0, 24.0)
        };
        match &self.curves.edit {
            Some((n, e)) if n == name => {
                let e = e.clone();
                self.edit_box(p, field, &e, false);
                self.curves.hits.push((name.into(), field));
            }
            _ => self.an_button(p, name, field, value, (false, true)),
        }
        f.y += 28.0;
    }

    pub fn an_text(&self, p: &mut Painter<'_>, f: &mut Flow, text: &str, color: Color) {
        let lines = paint::wrap_width(text, f.w, &|t| p.text_width(t, 11.5, false));
        for l in lines {
            p.text(f.x, f.y + 8.0, &l, 11.5, false, color, HAlign::Left);
            f.y += 15.0;
        }
        f.y += 3.0;
    }

    // -- the target --------------------------------------------------------------------------

    fn worksheet_of(&self, c: &ColumnRef) -> Option<(usize, usize)> {
        let row = self.ref_row(c)?;
        let Some(Window::Workbook(b)) = self.window(row) else {
            return None;
        };
        let sheet = b.sheets.iter().position(|s| s.name == c.sheet)?;
        Some((row, sheet))
    }

    /// The sampling interval of a worksheet column.
    pub fn sampling_of(&self, c: &ColumnRef) -> Option<(f64, f64)> {
        let (row, sheet) = self.worksheet_of(c)?;
        let ws = self.worksheet(row, sheet)?;
        ws.columns.iter().find(|col| col.name == c.column)?.sampling
    }

    /// The columns of a curve, read for computing.
    pub fn series(&self, c: &CurveRef) -> Result<Series, String> {
        let gone = "The data of this curve are not in a worksheet";
        let (row, sheet) = self.worksheet_of(&c.y).ok_or(gone)?;
        let ws = self.worksheet(row, sheet).ok_or(gone)?;
        let find = |n: &str| ws.columns.iter().position(|col| col.name == n);
        let y = find(&c.y.column).ok_or(gone)?;
        let x = match &c.x {
            Some(x) if x.sheet == c.y.sheet && self.ref_row(x) == Some(row) => {
                Some(find(&x.column).ok_or(gone)?)
            }
            Some(_) => return Err("X and Y come from different sheets".into()),
            None => None,
        };
        Series::read(ws, x, y)
    }

    /// The curve of column `col` of a sheet, by the plot rules for its X.
    fn sheet_curve(&self, row: usize, sheet: usize, col: usize) -> Option<CurveRef> {
        let ws = self.worksheet(row, sheet)?;
        let plan = newgraph::plan(&ws.columns, col..col + 1).ok()?;
        let curve = plan.curves.first()?;
        let cref = |c: usize| ColumnRef {
            book: self.book_name(row),
            book_id: self.window_id(row),
            sheet: ws.name.clone(),
            column: ws.columns[c].name.clone(),
        };
        Some(CurveRef {
            y: cref(curve.y),
            x: match curve.x {
                XRole::Column(x) => Some(cref(x)),
                _ => None,
            },
        })
    }

    /// The selected column of a sheet, when exactly one whole Y column is selected.
    pub fn selected_y_column(&self) -> Option<(usize, usize, usize)> {
        let (row, sheet, sel) = self.cells_sel()?;
        let ws = self.worksheet(row, sheet)?;
        if sel.shape != crate::gridsel::Shape::Columns {
            return None;
        }
        let block = sel.block(sheetedit::rows(ws), ws.columns.len());
        let col = block.cols.start;
        let ok = block.width() == 1
            && ws
                .columns
                .get(col)
                .is_some_and(|c| c.designation == Designation::Y);
        ok.then_some((row, sheet, col))
    }

    /// Whether the column inspector shows the Process panel in place of the column's fields.
    pub fn cells_panel_open(&self) -> bool {
        let Some((row, sheet, col)) = self.selected_y_column() else {
            return false;
        };
        let Some(c) = self.sheet_curve(row, sheet, col) else {
            return false;
        };
        self.curves.cells == Some((c.y.book_id, c.y.sheet, c.y.column))
    }

    pub fn open_cells_panel(&mut self) {
        if let Some((row, sheet, col)) = self.selected_y_column()
            && let Some(c) = self.sheet_curve(row, sheet, col)
        {
            self.curves.cells = Some((c.y.book_id, c.y.sheet, c.y.column));
            self.curves.current = None;
        }
    }

    /// The plot a menu command of the Analysis menu is about: the focused graph's active one.
    fn menu_plot(&self) -> Option<(usize, usize, usize)> {
        let row = self.focused_graph()?;
        let key = self.active_trace(row)?.key;
        self.plot_at(row, key)
            .filter(|p| p.function.is_none() && p.cells.is_none())?;
        Some((row, key.layer, key.plot))
    }

    /// Whether Analysis > Process (or Peaks, on a graph only) has something to work on.
    pub fn can_open_curves(&self, peaks: bool) -> bool {
        self.menu_plot().is_some() || !peaks && self.selected_y_column().is_some()
    }

    /// Analysis > Process... and Peaks...
    pub fn open_curves(&mut self, peaks: bool) {
        match self.menu_plot() {
            Some((row, layer, plot)) => {
                self.click_plot(row, layer, plot, false);
                self.style.tab = if peaks {
                    PlotTab::Peaks
                } else {
                    PlotTab::Process
                };
            }
            None if !peaks => self.open_cells_panel(),
            None => return,
        }
        if self.chrome().inspector.is_none() {
            self.act(crate::platform::Action::ToggleInspector, None);
        }
    }

    /// The plot the Process or Peaks tab is about.
    pub fn plot_target(&self) -> Option<Target> {
        let Selection::Plot { graph, layer, plot } = self.sel else {
            return None;
        };
        let Window::Graph(g) = self.window(graph)? else {
            return None;
        };
        let p = g.layers.get(layer)?.plots.get(plot)?;
        if p.function.is_some() || p.cells.is_some() {
            return None;
        }
        Some(Target {
            curve: CurveRef {
                y: p.y.clone(),
                x: p.x.clone(),
            },
            graph: Some((graph, layer, plot)),
        })
    }

    pub fn process_target(&self) -> Option<Target> {
        if matches!(self.sel, Selection::Plot { .. }) {
            return self
                .plot_target()
                .filter(|_| self.style.tab == PlotTab::Process);
        }
        if !self.cells_panel_open() {
            return None;
        }
        let (row, sheet, col) = self.selected_y_column()?;
        Some(Target {
            curve: self.sheet_curve(row, sheet, col)?,
            graph: None,
        })
    }

    /// The other curves an operation can read: the other plots of the graph, or the other Y
    /// columns of the sheet.
    pub fn other_curves(&self, t: &Target) -> Vec<CurveRef> {
        let mut out: Vec<CurveRef> = Vec::new();
        match t.graph {
            Some((row, _, _)) => {
                if let Some(Window::Graph(g)) = self.window(row) {
                    for p in g.layers.iter().flat_map(|l| &l.plots) {
                        let c = CurveRef {
                            y: p.y.clone(),
                            x: p.x.clone(),
                        };
                        if p.function.is_none()
                            && p.cells.is_none()
                            && self.worksheet_of(&c.y).is_some()
                            && !out.contains(&c)
                        {
                            out.push(c);
                        }
                    }
                }
            }
            None => {
                if let Some((row, sheet)) = self.worksheet_of(&t.curve.y) {
                    let n = self.worksheet(row, sheet).map_or(0, |w| w.columns.len());
                    out.extend(
                        (0..n)
                            .filter(|&c| {
                                self.worksheet(row, sheet).is_some_and(|w| {
                                    w.columns[c].designation == Designation::Y
                                        && !matches!(w.columns[c].data, ColumnData::Text(_))
                                })
                            })
                            .filter_map(|c| self.sheet_curve(row, sheet, c)),
                    );
                }
            }
        }
        out.retain(|c| *c != t.curve);
        out
    }

    // -- the preview -------------------------------------------------------------------------

    pub fn current_op(&self) -> Option<&Op> {
        self.curves.ops.get(self.curves.current?)
    }

    /// Asks for what the open panels show, if it is not computed yet.
    pub fn curves_sync(&mut self) {
        self.peaks_sync();
        let (Some(t), Some(op)) = (self.process_target(), self.current_op().cloned()) else {
            self.curves.key = 0;
            return;
        };
        let others: Vec<CurveRef> = self.curves.others.clone();
        let key = hash((format!("{op:?}{:?}{others:?}", t.curve), self.data_rev));
        self.curves.key = key;
        if self.curves.job.fresh(&key).is_some() || self.curves.job.pending() {
            return;
        }
        let src = self.series(&t.curve);
        let read: Result<Vec<Series>, String> = others.iter().map(|c| self.series(c)).collect();
        let n = src.as_ref().map_or(0, |s| s.y.len());
        // Robust smoothing and the iterative baselines cost far more per point.
        let slow = matches!(
            op,
            Op::Lowess { .. } | Op::Median { .. } | Op::Baseline { .. }
        );
        let heavy = n > if slow { HEAVY / 5 } else { HEAVY };
        self.curves.job.get(&key, heavy, move || {
            move || {
                let out = src.and_then(|s| process::run(&op, &s, &read?));
                (key, out)
            }
        });
    }

    /// The preview of what is chosen now, computed.
    pub fn preview(&self) -> Option<&Result<Out, String>> {
        self.curves.job.fresh(&self.curves.key).map(|v| &v.1)
    }

    /// Takes what background work has finished; true when something new is to be drawn.
    pub fn curves_poll(&mut self) -> bool {
        let a = self.curves.job.poll();
        let b = self.curves.peaks.job.poll();
        let c = self.images.job.poll();
        a || b || c
    }

    /// Waits for all background work (scripts).
    pub fn curves_settle(&mut self) {
        loop {
            self.curves_sync();
            if !self.curves.pending() && !self.images.job.pending() {
                break;
            }
            self.images.job.wait();
            self.curves.job.wait();
            self.curves.peaks.job.wait();
        }
        self.curves_sync();
    }

    pub fn choose_op(&mut self, i: usize) {
        if self.curves.ops.is_empty() {
            self.curves.ops = Op::defaults();
        }
        if i >= self.curves.ops.len() {
            return;
        }
        self.curves.current = Some(i);
        self.curves.refusal = None;
        let Some(t) = self.process_target() else {
            return;
        };
        let candidates = self.other_curves(&t);
        let (need, most) = self.curves.ops[i].others();
        self.curves.others.retain(|c| candidates.contains(c));
        self.curves.others.truncate(most);
        if self.curves.others.len() < need || most > 1 && self.curves.others.is_empty() {
            // An average takes every other curve to start with, the rest the first one.
            self.curves.others = candidates.into_iter().take(most).collect();
        }
    }

    // -- drawing -----------------------------------------------------------------------------

    /// The list of operations and, for the chosen one, its parameters, preview and Apply.
    pub fn draw_process(&mut self, p: &mut Painter<'_>, mut f: Flow) {
        let th = p.th;
        if self.curves.ops.is_empty() {
            self.curves.ops = Op::defaults();
        }
        let Some(t) = self.process_target() else {
            return;
        };
        if self.axes_exchanged(t.graph) {
            self.an_text(p, &mut f, NOT_OVER_TURNED, th.warn);
        }
        let names: Vec<&str> = self.curves.ops.iter().map(Op::name).collect();
        self.an_choices(p, &mut f, "op", &names, self.curves.current, 2);
        let Some(op) = self.current_op().cloned() else {
            self.an_text(
                p,
                &mut f,
                "Choose an operation. The preview changes nothing until Apply.",
                th.muted,
            );
            return;
        };
        p.hline(f.x, f.x + f.w, f.y, th.line);
        f.y += 8.0;
        self.draw_params(p, &mut f, &op);
        if op.others().0 > 0 {
            let many = op.others().1 > 1;
            p.text(
                f.x,
                f.y + 8.0,
                if many { "Average with" } else { "Other curve" },
                12.0,
                false,
                th.muted,
                HAlign::Left,
            );
            f.y += 18.0;
            for (i, c) in self.other_curves(&t).iter().enumerate() {
                let label = format!("{} \u{b7} {}", c.y.column, c.y.book);
                let on = self.curves.others.contains(c);
                let b = rect(f.x, f.y, f.w, 22.0);
                self.an_button(p, &format!("other:{i}"), b, &label, (on, true));
                f.y += 24.0;
            }
            f.y += 4.0;
        }
        let out = self.preview().cloned();
        let mut apply = None;
        match &out {
            None => self.an_text(p, &mut f, "Computing\u{2026}", th.muted),
            Some(Err(e)) => self.an_text(p, &mut f, e, th.warn),
            Some(Ok(out)) => {
                if let Ok(src) = self.series(&t.curve) {
                    let chart = rect(f.x, f.y, f.w, 110.0);
                    mini(p, chart, &src, out);
                    f.y += 116.0;
                }
                for col in out.y.iter().take(2) {
                    self.an_text(p, &mut f, &col.comments, th.muted);
                }
                for w in &out.warnings {
                    self.an_text(p, &mut f, w, th.warn);
                }
                match &out.blocked {
                    Some(why) => self.an_text(p, &mut f, why, th.warn),
                    None => {
                        apply = Some(if out.warnings.is_empty() {
                            "Apply"
                        } else {
                            "Apply with these warnings"
                        })
                    }
                }
            }
        }
        if let Some(why) = self.curves.refusal.clone() {
            self.an_text(p, &mut f, &why, th.warn);
        }
        let half = (f.w - 6.0) / 2.0;
        let ok = apply.is_some();
        let label = apply.unwrap_or("Apply");
        let wide = label.len() > 5;
        let b = rect(f.x, f.y, if wide { f.w } else { half }, 28.0);
        self.an_button(p, "apply", b, label, (ok, ok));
        if wide {
            f.y += 32.0;
        }
        let b = rect(
            if wide { f.x } else { f.x + half + 6.0 },
            f.y,
            if wide { f.w } else { half },
            28.0,
        );
        self.an_button(p, "cancel", b, "Cancel", (false, true));
    }

    fn draw_params(&mut self, p: &mut Painter<'_>, f: &mut Flow, op: &Op) {
        let th = p.th;
        let num = crate::table::number;
        let label = |p: &mut Painter<'_>, f: &mut Flow, s: &str| {
            p.text(f.x, f.y + 7.0, s, 12.0, false, th.muted, HAlign::Left);
            f.y += 16.0;
        };
        let methods: Vec<&str> = METHODS.iter().map(|m| process::method_name(*m)).collect();
        match op {
            Op::SavitzkyGolay { window, order } => {
                self.an_number(p, f, "window", "Points", &window.to_string(), true);
                self.an_number(p, f, "order", "Order", &order.to_string(), true);
            }
            Op::MovingAverage { window } | Op::Median { window } => {
                self.an_number(p, f, "window", "Points", &window.to_string(), true);
            }
            Op::Lowess { fraction, passes } => {
                self.an_number(p, f, "fraction", "Fraction", &num(*fraction), true);
                self.an_number(p, f, "passes", "Robust passes", &passes.to_string(), true);
            }
            Op::LowPass { cutoff, order } => {
                let shown = if *cutoff > 0.0 {
                    num(*cutoff)
                } else {
                    "a tenth of fs".into()
                };
                self.an_number(p, f, "cutoff", "Cutoff", &shown, true);
                let shown = if *order == 0 {
                    "sharp".into()
                } else {
                    order.to_string()
                };
                self.an_number(p, f, "order", "Butterworth", &shown, true);
            }
            Op::Differentiate { window } => {
                let shown = if *window == 0 {
                    "none".into()
                } else {
                    window.to_string()
                };
                self.an_number(p, f, "window", "Smoothing points", &shown, true);
            }
            Op::Integrate => {}
            Op::Interpolate { method, points } => {
                label(p, f, "Onto");
                let onto = ["Another curve's X", "An even grid"];
                self.an_choices(p, f, "onto", &onto, Some(usize::from(*points > 0)), 2);
                if *points > 0 {
                    self.an_number(p, f, "points", "Points", &points.to_string(), true);
                }
                label(p, f, "Interpolation");
                let at = METHODS.iter().position(|m| m == method);
                self.an_choices(p, f, "method", &methods, at, 2);
            }
            Op::Average { method } | Op::Subtract { method } | Op::Divide { method } => {
                label(p, f, "Interpolation");
                let at = METHODS.iter().position(|m| m == method);
                self.an_choices(p, f, "method", &methods, at, 2);
            }
            Op::Normalize { how } => {
                label(p, f, "Divide by");
                let at = match how {
                    Normalization::Maximum => 0,
                    Normalization::Range => 1,
                    Normalization::Area => 2,
                    Normalization::ValueAt(_) => 3,
                    Normalization::ZScore => 4,
                };
                let names = ["Maximum", "Range 0 to 1", "Area", "Value at X", "Z score"];
                self.an_choices(p, f, "how", &names, Some(at), 2);
                if let Normalization::ValueAt(x) = how {
                    self.an_number(p, f, "at", "X", &num(*x), false);
                }
            }
            Op::Spectrum {
                psd,
                taper,
                detrend,
            } => {
                self.an_choices(
                    p,
                    f,
                    "psd",
                    &["Amplitude", "Power density"],
                    Some(usize::from(*psd)),
                    2,
                );
                label(p, f, "Window");
                let names: Vec<&str> = TAPERS.iter().map(|t| process::taper_name(*t)).collect();
                let at = TAPERS.iter().position(|t| t == taper);
                self.an_choices(p, f, "taper", &names, at, 2);
                label(p, f, "Before the transform");
                let names: Vec<&str> = DETRENDS.iter().map(|d| process::detrend_name(*d)).collect();
                let at = DETRENDS.iter().position(|d| d == detrend);
                self.an_choices(p, f, "detrend", &names, at, 2);
            }
            Op::Baseline { spec, subtract } => {
                let methods: Vec<BaseMethod> = BaseMethod::ALL
                    .into_iter()
                    .filter(|m| {
                        m.fitted_degree().is_none()
                            && !matches!(m, BaseMethod::Zero | BaseMethod::Anchors)
                    })
                    .collect();
                let names: Vec<&str> = methods.iter().map(|m| m.name()).collect();
                let at = methods.iter().position(|m| *m == spec.method);
                self.an_choices(p, f, "base", &names, at, 2);
                self.draw_baseline_params(p, f, spec);
                let b = rect(f.x, f.y, f.w, 22.0);
                self.an_button(
                    p,
                    "subtract",
                    b,
                    "Also write data minus baseline",
                    (*subtract, true),
                );
                f.y += 28.0;
            }
        }
    }

    pub fn draw_baseline_params(&mut self, p: &mut Painter<'_>, f: &mut Flow, spec: &BaselineSpec) {
        match spec.method {
            BaseMethod::Polynomial => {
                self.an_number(p, f, "degree", "Degree", &spec.degree.to_string(), true)
            }
            BaseMethod::Als => {
                self.an_number(
                    p,
                    f,
                    "lambda",
                    "Stiffness",
                    &format!("{:e}", spec.lambda),
                    true,
                );
                self.an_number(p, f, "p", "Asymmetry", &crate::table::number(spec.p), true);
            }
            BaseMethod::Arpls => self.an_number(
                p,
                f,
                "lambda",
                "Stiffness",
                &format!("{:e}", spec.lambda),
                true,
            ),
            _ => {}
        }
    }

    // -- input -------------------------------------------------------------------------------

    /// A click on a control of the inspector.
    pub fn press_curves_panel(&mut self, pos: Point) -> bool {
        let Some(name) = self.curves.hit(pos).map(str::to_string) else {
            return false;
        };
        if self.curves.edit.as_ref().is_some_and(|(n, _)| *n == name) {
            return true;
        }
        self.curves_click(&name);
        true
    }

    pub fn curves_click(&mut self, name: &str) {
        if let Some(name) = name.strip_prefix("img:") {
            self.image_click(name);
            return;
        }
        if self.style.tab == PlotTab::Peaks && matches!(self.sel, Selection::Plot { .. }) {
            self.peaks_click(name);
            return;
        }
        if name == "process" {
            self.open_cells_panel();
            return;
        }
        let (name, arg) = name.split_once(':').unwrap_or((name, ""));
        let pick: Option<usize> = arg.parse().ok();
        match name {
            "op" => {
                if let Some(i) = pick {
                    self.choose_op(i)
                }
            }
            "other" => {
                let Some(t) = self.process_target() else {
                    return;
                };
                let Some(c) = pick.and_then(|i| self.other_curves(&t).get(i).cloned()) else {
                    return;
                };
                if self.current_op().is_some_and(|o| o.others().1 > 1) {
                    match self.curves.others.iter().position(|o| *o == c) {
                        Some(k) => {
                            self.curves.others.remove(k);
                        }
                        None => self.curves.others.push(c),
                    }
                } else {
                    self.curves.others = vec![c];
                }
            }
            "apply" => self.apply_process(),
            "cancel" => self.cancel_process(),
            _ => {
                let step = if name.ends_with('+') {
                    Some(1)
                } else if name.ends_with('-') {
                    Some(-1)
                } else {
                    None
                };
                let key = name.trim_end_matches(['+', '-']);
                match (step, pick) {
                    (Some(s), _) => self.change_param(key, Change::Step(s)),
                    (None, Some(k)) => {
                        self.change_param(key, Change::Pick(k));
                        // Back to another curve's X: one must be chosen.
                        if key == "onto"
                            && k == 0
                            && let Some(i) = self.curves.current
                        {
                            self.choose_op(i);
                        }
                    }
                    (None, None) if key == "subtract" => self.change_param(key, Change::Pick(0)),
                    (None, None) => {
                        let text = self.param_text(key);
                        self.curves.edit = Some((key.into(), TextEdit::new(&text)));
                    }
                }
            }
        }
    }

    pub fn cancel_process(&mut self) {
        self.curves.edit = None;
        self.curves.refusal = None;
        if self.curves.current.take().is_none() {
            self.curves.cells = None;
            if self.style.tab == PlotTab::Process {
                self.style.tab = PlotTab::Style;
            }
        }
    }

    fn param_text(&self, key: &str) -> String {
        let num = crate::table::number;
        match (self.current_op(), key) {
            (
                Some(
                    Op::SavitzkyGolay { window, .. }
                    | Op::MovingAverage { window }
                    | Op::Median { window }
                    | Op::Differentiate { window },
                ),
                "window",
            ) => window.to_string(),
            (Some(Op::SavitzkyGolay { order, .. }), "order") => order.to_string(),
            (Some(Op::LowPass { order, .. }), "order") => order.to_string(),
            (Some(Op::LowPass { cutoff, .. }), "cutoff") if *cutoff > 0.0 => num(*cutoff),
            (Some(Op::Lowess { fraction, .. }), "fraction") => num(*fraction),
            (Some(Op::Lowess { passes, .. }), "passes") => passes.to_string(),
            (Some(Op::Interpolate { points, .. }), "points") => points.to_string(),
            (
                Some(Op::Normalize {
                    how: Normalization::ValueAt(x),
                }),
                "at",
            ) => num(*x),
            (Some(Op::Baseline { spec, .. }), _) => baseline_text(spec, key),
            _ => String::new(),
        }
    }

    pub fn change_param(&mut self, key: &str, change: Change) {
        let Some(i) = self.curves.current else {
            return;
        };
        self.curves.refusal = None;
        let source = self
            .process_target()
            .and_then(|t| self.series(&t.curve).ok())
            .and_then(|s| s.curve().ok());
        let step_of_cutoff = source.as_ref().and_then(|c| c.step());
        let source_points = source.as_ref().map_or(0, |c| c.len());
        let Some(op) = self.curves.ops.get_mut(i) else {
            return;
        };
        match (op, key) {
            (Op::SavitzkyGolay { window, order }, "window") => {
                *window = change.odd(*window, order.saturating_add(1) | 1);
            }
            (Op::SavitzkyGolay { window, order }, "order") => {
                *order = change.count(*order, 0, 10.min(window.saturating_sub(1)));
            }
            (Op::MovingAverage { window } | Op::Median { window }, "window") => {
                *window = change.odd(*window, 1);
            }
            (Op::Differentiate { window }, "window") => {
                *window = match change {
                    Change::Step(1) if *window == 0 => 5,
                    Change::Step(-1) if *window <= 5 => 0,
                    Change::Typed(v) if v < 1.0 => 0,
                    _ => change.odd(*window, 5),
                };
            }
            (Op::Lowess { fraction, .. }, "fraction") => {
                *fraction = change.ratio(*fraction, 1.25).clamp(1e-4, 1.0);
            }
            (Op::Lowess { passes, .. }, "passes") => *passes = change.count(*passes, 0, 20),
            (Op::LowPass { cutoff, .. }, "cutoff") => {
                let now = if *cutoff > 0.0 {
                    *cutoff
                } else {
                    step_of_cutoff.map_or(1.0, |h| 0.1 / h)
                };
                *cutoff = change.ratio(now, 1.25).max(0.0);
            }
            (Op::LowPass { order, .. }, "order") => {
                *order = change.count(*order as usize, 0, 20) as u32;
            }
            (Op::Interpolate { points, .. }, "onto") => {
                *points = match change {
                    Change::Pick(0) => 0,
                    // As many points as the curve has.
                    _ => source_points.max(2),
                };
            }
            (Op::Interpolate { points, .. }, "points") => {
                *points = change.count(*points, 2, 4_000_000);
            }
            (
                Op::Interpolate { method, .. }
                | Op::Average { method }
                | Op::Subtract { method }
                | Op::Divide { method },
                "method",
            ) => *method = change.of(&METHODS, *method),
            (Op::Normalize { how }, "how") => {
                *how = change.of(
                    &[
                        Normalization::Maximum,
                        Normalization::Range,
                        Normalization::Area,
                        Normalization::ValueAt(0.0),
                        Normalization::ZScore,
                    ],
                    *how,
                );
            }
            (
                Op::Normalize {
                    how: Normalization::ValueAt(x),
                },
                "at",
            ) => {
                if let Change::Typed(v) = change {
                    *x = v;
                }
            }
            (Op::Spectrum { psd, .. }, "psd") => *psd = change.of(&[false, true], *psd),
            (Op::Spectrum { taper, .. }, "taper") => *taper = change.of(&TAPERS, *taper),
            (Op::Spectrum { detrend, .. }, "detrend") => *detrend = change.of(&DETRENDS, *detrend),
            (Op::Baseline { subtract, .. }, "subtract") => *subtract = !*subtract,
            (Op::Baseline { spec, .. }, "base") => {
                let methods: Vec<BaseMethod> = BaseMethod::ALL
                    .into_iter()
                    .filter(|m| {
                        m.fitted_degree().is_none()
                            && !matches!(m, BaseMethod::Zero | BaseMethod::Anchors)
                    })
                    .collect();
                spec.method = change.of(&methods, spec.method);
            }
            (Op::Baseline { spec, .. }, _) => change_baseline(spec, key, change),
            _ => {}
        }
    }

    /// Return or a click elsewhere takes the typed number.
    pub fn commit_curves_edit(&mut self) {
        let Some((name, edit)) = self.curves.edit.take() else {
            return;
        };
        let text = edit.text.trim().to_string();
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite());
        if value.is_none() && !text.is_empty() {
            self.curves.refusal = Some(format!("\"{text}\" is not a number"));
            return;
        }
        if let Some(name) = name.strip_prefix("img:") {
            if let Some(v) = value {
                self.set_param(name, v);
            }
        } else if self.style.tab == PlotTab::Peaks && matches!(self.sel, Selection::Plot { .. }) {
            self.peaks_typed(&name, value);
        } else if let Some(v) = value {
            self.change_param(&name, Change::Typed(v));
        }
    }

    /// Keys of the panels and the workspace. False when the key is not theirs.
    pub fn curves_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if let Some((_, e)) = self.curves.edit.as_mut() {
            if mods.cmd && key == crate::view::KEY_Z {
                e.revert();
                return true;
            }
            return match e.key(text, key, mods.shift, mods.cmd) {
                Outcome::Edited => true,
                Outcome::Ignored => false,
                Outcome::Commit | Outcome::Next { .. } => {
                    self.commit_curves_edit();
                    true
                }
                Outcome::Cancel => {
                    self.curves.edit = None;
                    true
                }
            };
        }
        if mods.cmd || mods.ctrl {
            return false;
        }
        if self.style.tab == PlotTab::Peaks && self.plot_target().is_some() {
            return self.peaks_key(key);
        }
        if key == crate::view::KEY_ESC && self.process_target().is_some() {
            self.cancel_process();
            return true;
        }
        false
    }

    pub fn curves_tip(&self, pos: Point) -> Option<String> {
        let name = self.curves.hit(pos)?;
        if let Some(name) = name.strip_prefix("img:") {
            return Some(self.image_tip(name));
        }
        Some(tip(name, self))
    }

    // -- apply -------------------------------------------------------------------------------

    fn apply_process(&mut self) {
        let (Some(t), Some(op)) = (self.process_target(), self.current_op().cloned()) else {
            return;
        };
        self.curves_sync();
        let out = match self.preview() {
            None => Err("Still computing: Apply again when the preview shows".into()),
            Some(Err(e)) => Err(e.clone()),
            Some(Ok(o)) => match &o.blocked {
                Some(b) => Err(b.clone()),
                None => Ok(o.clone()),
            },
        };
        let done = out.and_then(|out| {
            let label = format!("{} of column {}", op.name(), t.curve.y.column);
            let designations: Vec<Designation> = (0..out.y.len())
                .map(|k| {
                    if k == 1 && matches!(op, Op::Average { .. }) {
                        Designation::YError
                    } else {
                        Designation::Y
                    }
                })
                .collect();
            // One curve goes over the data: the smoothed one, the mean, the baseline.
            self.write_results(
                &t,
                &label,
                out.x,
                out.y.into_iter().zip(designations).collect(),
                (out.place, vec![0]),
                None,
            )
        });
        match done {
            Ok(()) => {
                self.curves.current = None;
                self.curves.refusal = None;
            }
            Err(e) => self.curves.refusal = Some(e),
        }
    }

    /// Writes new columns at the end of the source sheet, plots the columns `draw` of them
    /// (over the data, or in a new graph) and adds a sheet, all as one undoable step.
    pub fn write_results(
        &mut self,
        t: &Target,
        label: &str,
        x: Option<OutCol>,
        ys: Vec<(OutCol, Designation)>,
        (place, draw): (Place, Vec<usize>),
        new_sheet: Option<exodus_model::Worksheet>,
    ) -> Result<(), String> {
        let gone = "The data of this curve are not in a worksheet";
        let (row, sheet) = self.worksheet_of(&t.curve.y).ok_or(gone)?;
        let ws = self.worksheet(row, sheet).ok_or(gone)?.clone();
        let numeric = self.new_column_numeric(row, sheet);
        let mut taken = self.taken_names(row, sheet);
        // Results over a sampled column cannot carry its interval, so they get its x as a column.
        let rows = ys.iter().map(|(c, _)| c.values.len()).max().unwrap_or(0);
        let x = x.or_else(|| {
            let y = ws.columns.iter().find(|c| c.name == t.curve.y.column)?;
            (t.curve.x.is_none() && y.sampling.is_some()).then(|| OutCol {
                long_name: "X".into(),
                units: String::new(),
                comments: format!("Sampling interval of {}", y.name),
                values: (0..rows).map(|i| y.row_x(i)).collect(),
            })
        });
        let own_x = x.is_some();
        let mut columns: Vec<Column> = Vec::new();
        for (out, designation) in x.map(|c| (c, Designation::X)).into_iter().chain(ys) {
            if let Some(why) = sheetedit::rows_refusal(out.values.len()) {
                return Err(why);
            }
            let name = sheetedit::next_name(&taken);
            taken.insert(name.clone());
            let mut col = sheetedit::new_column_of(name, numeric);
            col.long_name = out.long_name;
            col.units = out.units;
            col.comments = out.comments;
            col.designation = designation;
            col.data = if numeric {
                ColumnData::Numeric(out.values)
            } else {
                ColumnData::Mixed(
                    out.values
                        .into_iter()
                        .map(|v| {
                            if is_missing(v) {
                                Cell::Empty
                            } else {
                                Cell::Number(v)
                            }
                        })
                        .collect(),
                )
            };
            columns.push(col);
        }
        let start = ws.columns.len();
        let ops: Vec<sheetedit::Op> = columns
            .iter()
            .enumerate()
            .map(|(k, c)| sheetedit::Op::InsertColumn {
                at: start + k,
                column: c.clone(),
            })
            .collect();
        let book_id = self.window_id(row);
        let book = self.book_name(row);
        let cref = |column: &str| ColumnRef {
            book: book.clone(),
            book_id,
            sheet: ws.name.clone(),
            column: column.into(),
        };
        let first_y = usize::from(own_x);
        let x_ref = if own_x {
            Some(cref(&columns[0].name))
        } else {
            t.curve.x.clone()
        };
        let drawn: Vec<usize> = draw.iter().map(|k| first_y + k).collect();

        let mut style = None;
        let mut graph = None;
        match (place, t.graph) {
            (Place::Overlay, Some((g_row, layer, source))) => {
                let Some(Window::Graph(g)) = self.window(g_row) else {
                    return Err("The graph is no longer there".into());
                };
                let mut plots: Vec<Plot> = g.layers[layer].plots.clone();
                let mut edits = Vec::new();
                for &k in &drawn {
                    // Styled like a dropped column (what the file stores for a new plot),
                    // and raised with the curve it came from in a waterfall.
                    let mut plot = crate::coldrop::new_plot(
                        &plots,
                        x_ref.clone(),
                        cref(&columns[k].name),
                        crate::coldrop::next_color(&plots),
                    )?;
                    if let Some(p) = g.layers[layer].plots.get(source) {
                        (plot.x_offset, plot.y_offset) = (p.x_offset, p.y_offset);
                        plot.y_factor = p.y_factor;
                    }
                    edits.push(PlotEdit::Add {
                        at: plots.len(),
                        plot: Box::new(plot.clone()),
                    });
                    plots.push(plot);
                }
                style = Some(Box::new(StyleChange {
                    graph: g_row,
                    layer,
                    edits,
                }));
            }
            (Place::NewGraph, _) => {
                let mut all = ws.columns.clone();
                all.extend(columns.iter().cloned());
                let find = |name: &str| all.iter().position(|c| c.name == name);
                let x_at = x_ref.as_ref().and_then(|x| find(&x.column));
                let plan = newgraph::Plan {
                    curves: drawn
                        .iter()
                        .map(|&k| newgraph::Curve {
                            y: start + k,
                            x: x_at.map_or(XRole::Index, XRole::Column),
                            y_error: None,
                            x_error: None,
                        })
                        .collect(),
                    notes: Vec::new(),
                };
                let src = newgraph::Source {
                    book: &book,
                    book_id,
                    sheet: &ws.name,
                    columns: &all,
                };
                let name = newgraph::unique_name(&self.project);
                let mut g = newgraph::build(&src, &plan, PlotKind::Line, &name);
                g.id = self.project.next_window_id();
                // Beside the graph it came from, else beside the book.
                let beside = t.graph.map_or(row, |g| g.0);
                let mut folder = self.rows[beside].path.clone();
                folder.pop();
                let mut at = &self.project.root;
                for &i in &folder {
                    at = at.folders.get(i).ok_or("The folder is no longer there")?;
                }
                graph = Some(Box::new(GraphChange {
                    index: at.windows.len(),
                    folder,
                    books: Vec::new(),
                    graphs: vec![g],
                    matrices: Vec::new(),
                    rescale: None,
                }));
            }
            (Place::Overlay, None) => {}
        }
        // As for any edit of the sheet: what the file cannot hold is refused, and formulas
        // that read a column by the name one of these takes compute in the same step.
        if let Some(why) = self.computed_refusal(row, sheet, &ops) {
            return Err(why);
        }
        let (ops, formulas) = self.follow_formulas(row, sheet, ops);
        self.sheet_warning = formulas;
        let change = SheetChange {
            book_row: row,
            sheet,
            book_id,
            book: book.clone(),
            sheet_name: ws.name.clone(),
            ops,
            new_sheet: new_sheet.map(Box::new),
        };
        if let Some(s) = &change.new_sheet {
            self.history.track_import(book_id, &s.name);
        }
        let new_graph = graph.clone();
        let drawn_in = style.as_ref().map(|s| s.graph);
        let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
        let cmd = Command {
            label: label.to_string(),
            changes: Vec::new(),
            fit: None,
            sheet: Some(Box::new(change)),
            graph,
            style,
            tree: None,
        };
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.sheet_changed(row);
        if let Some(g) = drawn_in {
            self.relayout(&[g]);
        }
        let mut said = format!(
            "{label}: column{} {}",
            if names.len() > 1 { "s" } else { "" },
            names.join(", ")
        );
        if let Some(g) = new_graph {
            if let Some(graph) = g.graphs.first() {
                said.push_str(&format!(" and {}", graph.name));
            }
            self.graph_changed(&g, true);
        }
        self.flash = Some(said);
        Ok(())
    }

    /// What the panel or workspace holds, for scripts.
    pub fn curves_info(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        if let (Some(t), Some(op)) = (self.process_target(), self.current_op()) {
            let _ = writeln!(out, "  process: {} of {}", op.name(), t.curve.y.column);
            match self.preview() {
                None => out.push_str("  preview: computing\n"),
                Some(Err(e)) => {
                    let _ = writeln!(out, "  preview error: {e}");
                }
                Some(Ok(o)) => {
                    for c in o.x.iter().chain(&o.y) {
                        let first: Vec<String> = c
                            .values
                            .iter()
                            .take(3)
                            .map(|v| crate::table::number(*v))
                            .collect();
                        let _ = writeln!(
                            out,
                            "  preview column: {} [{}] {} rows {} | {}",
                            c.long_name,
                            c.units,
                            c.values.len(),
                            first.join(" "),
                            c.comments
                        );
                    }
                    if let Some(b) = &o.blocked {
                        let _ = writeln!(out, "  blocked: {b}");
                    }
                }
            }
            let _ = writeln!(out, "  computed in {:.1} ms", self.curves.job.took_ms);
        }
        if let Some(ws) = self.space() {
            let _ = writeln!(
                out,
                "  workspace: baseline {} anchors {} threshold {} share {}",
                ws.baseline.method.name(),
                ws.baseline.anchors.len(),
                ws.sensitivity,
                ws.share_width
            );
            match self.peaks_done() {
                None => out.push_str("  peaks: computing\n"),
                Some((Err(e), _)) => {
                    let _ = writeln!(out, "  peaks error: {e}");
                }
                Some((Ok(c), fresh)) => {
                    let _ = writeln!(
                        out,
                        "  peaks: {} fresh {fresh} in {:.1} ms",
                        c.peaks.len(),
                        self.curves.peaks.job.took_ms
                    );
                    if let Some(Ok(f)) = &c.fit {
                        let _ = writeln!(out, "  converged: {}", f.converged);
                        for (k, p) in f.peaks.iter().enumerate() {
                            let _ = writeln!(
                                out,
                                "  peak {}: centre {} area {} fwhm {} {}",
                                k + 1,
                                short_number(p.center.value),
                                short_number(p.area.value),
                                short_number(p.fwhm.value),
                                crate::peaks::shape_name(p.shape)
                            );
                        }
                    }
                    if let Some((k, x)) = self.chosen_outside() {
                        let _ = writeln!(
                            out,
                            "  whole curve shown: peak {} at {} is outside the shown range",
                            k + 1,
                            short_number(x)
                        );
                    }
                    for w in c.warnings() {
                        let _ = writeln!(out, "  warning: {w}");
                    }
                    if let Some(b) = c.blocked() {
                        let _ = writeln!(out, "  blocked: {b}");
                    }
                }
            }
        }
        if let Some(r) = &self.curves.refusal {
            let _ = writeln!(out, "  refusal: {r}");
        }
        let names: Vec<&str> = self.curves.hits.iter().map(|h| h.0.as_str()).collect();
        let _ = writeln!(out, "  controls: {}", names.join(" "));
        out
    }

    // -- the graph ---------------------------------------------------------------------------

    /// Over the graph of the previewed plot: the result as a line.
    pub fn draw_process_overlay(&self, p: &mut Painter<'_>, row: usize, pl: Placement) {
        let Some(t) = self.process_target() else {
            return;
        };
        let Some((g_row, layer, plot)) = t.graph else {
            return;
        };
        let Some(Ok(out)) = self.preview() else {
            return;
        };
        if g_row != row || out.place != Place::Overlay {
            return;
        }
        let Some(map) = self.page_map(row, layer, plot, pl) else {
            return;
        };
        let x = match &out.x {
            Some(x) => Arc::new(x.values.clone()),
            None => match self.series(&t.curve) {
                Ok(s) => Arc::new(s.x),
                Err(_) => return,
            },
        };
        p.clip(map.clip);
        let ink = self.inks(row, layer, plot).result;
        cased(
            p,
            map.line(x.iter().copied().zip(out.y[0].values.iter().copied())),
            ink,
            2.0,
        );
        p.unclip();
    }

    /// The colours that read over one plot.
    pub fn inks(&self, row: usize, layer: usize, plot: usize) -> Inks {
        let curve = match self.window(row) {
            Some(Window::Graph(g)) => g
                .layers
                .get(layer)
                .and_then(|l| l.plots.get(plot))
                .map(|p| p.style.color),
            _ => None,
        };
        let curve = curve.map_or(Color::BLACK, |c| Color {
            r: c.0,
            g: c.1,
            b: c.2,
            a: 255,
        });
        Inks::over(curve)
    }

    /// Whether the plot at `(row, layer, plot)` is on a layer with X and Y exchanged.
    pub(crate) fn axes_exchanged(&self, at: Option<(usize, usize, usize)>) -> bool {
        at.is_some_and(|(row, layer, _)| {
            matches!(self.window(row), Some(Window::Graph(g))
                if g.layers.get(layer).is_some_and(|l| l.exchanged))
        })
    }

    /// The mapping from data to the screen of one plot.
    pub fn page_map(
        &self,
        row: usize,
        layer: usize,
        plot: usize,
        pl: Placement,
    ) -> Option<PageMap> {
        let Window::Graph(g) = self.window(row)? else {
            return None;
        };
        let l = g.layers.get(layer)?;
        let p = l.plots.get(plot)?;
        // Its maps are for an X axis along the frame.
        if l.polar.is_some() || l.exchanged || p.kind == PlotKind::Bar {
            return None;
        }
        let frame = *self.graphs.get(&row)?.geom.frames.get(layer)?;
        let a = pl.to_screen(Point {
            x: frame.x,
            y: frame.y,
        });
        let clip = rect(a.x, a.y, frame.width * pl.scale, frame.height * pl.scale);
        Some(PageMap {
            x: AxisMap::new(&l.x, frame.width).ok()?,
            y: AxisMap::new(&l.y, frame.height).ok()?,
            frame,
            clip,
            offset: p.y_offset,
            x_offset: p.x_offset,
            y_factor: p.y_factor.unwrap_or(1.0),
            pl,
        })
    }

    // -- selected points ---------------------------------------------------------------------

    /// Area, mean, maximum, width and centre of the range the selected points span.
    /// Height of [`Viewer::draw_measures`]: the heading and five lines of two values.
    pub const MEASURES_H: f64 = 18.0 + 5.0 * 29.0 + 8.0;

    pub fn draw_measures(
        &mut self,
        p: &mut Painter<'_>,
        f: &mut Flow,
        book: WindowId,
        sheet: &str,
        rows: &std::collections::BTreeSet<usize>,
    ) {
        if rows.len() < 2 {
            return;
        }
        let th = p.th;
        // The curve: the plot of the focused graph that reads this sheet.
        let curve = self.focused_graph().and_then(|g| {
            let Some(Window::Graph(g)) = self.window(g) else {
                return None;
            };
            let ours = |p: &&Plot| {
                p.y.sheet == sheet
                    && self.ref_row(&p.y).map(|r| self.window_id(r)) == Some(book)
                    && p.function.is_none()
            };
            // The plot the fit card under the measures is about, else the active one.
            let fitted = self.fit_target().and_then(|t| self.target_plot(&t));
            let active = self.focused_graph().and_then(|r| self.active_trace(r));
            let chosen = active.and_then(|t| self.plot_at(self.focused_graph()?, t.key));
            fitted
                .filter(ours)
                .or_else(|| chosen.filter(ours))
                .or_else(|| g.layers.iter().flat_map(|l| &l.plots).find(ours))
                .map(|p| CurveRef {
                    y: p.y.clone(),
                    x: p.x.clone(),
                })
        });
        let Some(curve) = curve else { return };
        let done = self.series(&curve).and_then(|s| {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for &r in rows {
                if let Some(&x) = s.x.get(r).filter(|x| !is_missing(**x)) {
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
            process::measure(&s, lo, hi)
        });
        p.text(
            f.x,
            f.y + 7.0,
            &format!("Selected range of column {}", curve.y.column),
            12.0,
            true,
            th.muted,
            HAlign::Left,
        );
        f.y += 18.0;
        match done {
            Err(e) => self.an_text(p, f, &e, th.muted),
            Ok(m) => {
                let n = |v: f64| short_number(v);
                let opt = |v: Option<f64>| v.map_or("--".to_string(), n);
                let cells = [
                    ("From X", n(m.from)),
                    ("To X", n(m.to)),
                    ("Area above zero", n(m.area)),
                    ("Area above chord", n(m.area_chord)),
                    ("Mean", n(m.mean)),
                    ("Maximum", n(m.max)),
                    ("Maximum at X", n(m.max_at)),
                    ("FWHM", opt(m.fwhm)),
                    ("Centroid", opt(m.centroid)),
                ];
                // Two to a line, so the fit card under it keeps its room.
                let half = f.w / 2.0;
                for (i, (k, v)) in cells.iter().enumerate() {
                    let (x, y) = (f.x + (i % 2) as f64 * half, f.y + (i / 2) as f64 * 29.0);
                    p.text(x, y + 6.0, k, 10.5, false, th.muted, HAlign::Left);
                    p.text(x, y + 20.0, v, 12.0, false, th.text, HAlign::Left);
                }
                f.y += 5.0 * 29.0;
            }
        }
    }

    pub fn draw_process_tab(&mut self, p: &mut Painter<'_>, ins: Rect) {
        self.draw_card_header(p, ins);
        self.draw_plot_tabs(p, ins);
        let f = Flow {
            x: ins.x + INSPECTOR_PAD,
            w: ins.width - 2.0 * INSPECTOR_PAD,
            y: crate::plotstyleview::content_top(ins.y + INSPECTOR_PAD),
        };
        self.draw_process(p, f);
    }
}

/// Six digits: enough to read, the column holds all of them.
pub fn short_number(v: f64) -> String {
    let s = format!("{v:.5e}");
    let back: f64 = s.parse().unwrap_or(v);
    crate::table::number(back)
}

/// Said on the analysis tabs for a graph whose plots they cannot draw over.
pub const NOT_OVER_TURNED: &str = "This graph has its X and Y axes exchanged: nothing is drawn \
    over it and points cannot be placed on it by clicking.";

/// Data to screen for one plot.
pub struct PageMap {
    pub x: AxisMap,
    pub y: AxisMap,
    pub frame: Rect,
    /// The layer frame on screen.
    pub clip: Rect,
    pub offset: f64,
    pub x_offset: f64,
    pub y_factor: f64,
    pub pl: Placement,
}

impl PageMap {
    pub fn at(&self, x: f64, y: f64) -> Option<Point> {
        if is_missing(x) || is_missing(y) {
            return None;
        }
        let px = self.frame.x + self.x.extrapolate(x + self.x_offset)?;
        let py = self.frame.y + self.frame.height
            - self.y.extrapolate(y * self.y_factor + self.offset)?;
        Some(self.pl.to_screen(Point { x: px, y: py }))
    }

    /// The data value under screen position `q`.
    pub fn data(&self, q: Point) -> Option<(f64, f64)> {
        let page = self.pl.to_page(q);
        let x = inverse(&self.x, page.x - self.frame.x)?;
        let y = inverse(&self.y, self.frame.y + self.frame.height - page.y)?;
        Some((x - self.x_offset, (y - self.offset) / self.y_factor))
    }

    /// A line through the points, broken at missing ones, at most four points per screen
    /// column so that large data stay fast.
    pub fn line(&self, points: impl Iterator<Item = (f64, f64)>) -> Vec<PathCommand> {
        thinned(points.map(|(x, y)| self.at(x, y)))
    }
}

/// The value at `along` points from the start of the axis, by bisection (any scale).
fn inverse(m: &AxisMap, along: f64) -> Option<f64> {
    let s = m
        .segs
        .iter()
        .find(|s| along >= s.a0.min(s.a1) - 0.5 && along <= s.a0.max(s.a1) + 0.5)?;
    let (mut lo, mut hi) = (s.d0, s.d1);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if (s.along(m.scale, mid)? < along) == (s.a1 > s.a0) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(0.5 * (lo + hi))
}

/// A line with an edge in the page's white, so that it reads where it crosses other lines.
pub fn cased(p: &mut Painter<'_>, path: Vec<PathCommand>, color: Color, width: f64) {
    let edge = with_alpha(Color::WHITE, f64::from(color.a) / 255.0);
    // Round: a noisy curve turns so sharply that mitred corners shoot out as spikes.
    let line = |color, width| {
        Some(Stroke {
            join: LineJoin::Round,
            ..stroke(color, width)
        })
    };
    p.path(path.clone(), None, line(edge, width + 2.5));
    p.path(path, None, line(color, width));
}

/// Path of screen points: per pixel column the first, lowest, highest and last, in the order
/// they come.
pub fn thinned(points: impl Iterator<Item = Option<Point>>) -> Vec<PathCommand> {
    let mut out = Vec::new();
    // Column, first, min, max, last.
    let mut col: Option<(i64, Point, Point, Point, Point)> = None;
    let mut pen = false;
    let mut flush = |c: &mut Option<(i64, Point, Point, Point, Point)>, pen: &mut bool| {
        let Some((_, a, lo, hi, z)) = c.take() else {
            return;
        };
        let mut pts = vec![a, lo, hi, z];
        if (hi.x - lo.x) * (z.x - a.x) < 0.0 {
            pts.swap(1, 2);
        }
        pts.dedup_by(|a, b| a == b);
        for q in pts {
            out.push(if *pen {
                PathCommand::LineTo(q)
            } else {
                PathCommand::MoveTo(q)
            });
            *pen = true;
        }
    };
    for q in points {
        let Some(q) = q else {
            flush(&mut col, &mut pen);
            pen = false;
            continue;
        };
        let k = q.x.floor() as i64;
        match &mut col {
            Some(c) if c.0 == k => {
                if q.y < c.2.y {
                    c.2 = q;
                }
                if q.y > c.3.y {
                    c.3 = q;
                }
                c.4 = q;
            }
            _ => {
                flush(&mut col, &mut pen);
                col = Some((k, q, q, q, q));
            }
        }
    }
    flush(&mut col, &mut pen);
    out
}

/// The result small: over the data when it is the same quantity, else alone.
fn mini(p: &mut Painter<'_>, b: Rect, src: &Series, out: &Out) {
    let th = p.th;
    p.round(b, 6.0, Some(th.inset), None);
    let inner = inset(b, 6.0);
    let y = &out.y[out.y.len() - 1].values;
    let x: &[f64] = out.x.as_ref().map_or(&src.x, |c| &c.values);
    let y_over = &out.y[0].values;
    let over = out.place == Place::Overlay;
    let shown = if over { y_over } else { y };
    let mut x_range = (f64::INFINITY, f64::NEG_INFINITY);
    let mut y_range = (f64::INFINITY, f64::NEG_INFINITY);
    let mut see = |x: &[f64], y: &[f64]| {
        for (&x, &y) in x.iter().zip(y) {
            if !is_missing(x) && !is_missing(y) {
                x_range = (x_range.0.min(x), x_range.1.max(x));
                y_range = (y_range.0.min(y), y_range.1.max(y));
            }
        }
    };
    see(x, shown);
    if over {
        see(&src.x, &src.y);
    }
    let span = |r: (f64, f64)| if r.1 > r.0 { r.1 - r.0 } else { 1.0 };
    let line = |x: &[f64], y: &[f64]| {
        thinned(x.iter().zip(y).map(|(&x, &y)| {
            (!is_missing(x) && !is_missing(y)).then(|| Point {
                x: inner.x + (x - x_range.0) / span(x_range) * inner.width,
                y: inner.y + inner.height - (y - y_range.0) / span(y_range) * inner.height,
            })
        }))
    };
    p.clip(b);
    if over {
        p.path(line(&src.x, &src.y), None, Some(stroke(th.muted, 1.0)));
    }
    p.path(line(x, shown), None, Some(stroke(th.accent, 1.5)));
    p.unclip();
}

/// What the parameter fields of a baseline start with when clicked.
pub fn baseline_text(s: &BaselineSpec, key: &str) -> String {
    match key {
        "degree" => s.degree.to_string(),
        "lambda" => format!("{:e}", s.lambda),
        "p" => crate::table::number(s.p),
        _ => String::new(),
    }
}

pub fn change_baseline(s: &mut BaselineSpec, key: &str, change: Change) {
    match key {
        "degree" => s.degree = change.count(s.degree, 0, 15),
        "lambda" => s.lambda = change.ratio(s.lambda, 10.0).clamp(1.0, 1e12),
        "p" => s.p = change.ratio(s.p, 2.0).clamp(1e-6, 0.5),
        _ => {}
    }
}

/// What a control does to a parameter.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    /// The minus (-1) or plus (1) button.
    Step(i32),
    Typed(f64),
    /// Choice number k of a row of buttons.
    Pick(usize),
}

impl Change {
    fn count(self, now: usize, lo: usize, hi: usize) -> usize {
        let v = match self {
            Change::Step(s) => now as i64 + i64::from(s),
            Change::Typed(v) => v.round() as i64,
            Change::Pick(_) => now as i64,
        };
        (v.max(lo as i64) as usize).min(hi.max(lo))
    }

    /// An odd window of at least `lo`.
    fn odd(self, now: usize, lo: usize) -> usize {
        let v = match self {
            Change::Step(s) => now as i64 + 2 * i64::from(s),
            Change::Typed(v) => v.round() as i64,
            Change::Pick(_) => now as i64,
        };
        (v.clamp(lo as i64, 1_000_001) as usize) | 1
    }

    fn ratio(self, now: f64, by: f64) -> f64 {
        match self {
            // Twelve digits keep repeated steps readable.
            Change::Step(s) => format!("{:.11e}", now * by.powi(s)).parse().unwrap_or(now),
            Change::Typed(v) => v,
            Change::Pick(_) => now,
        }
    }

    fn of<T: Clone>(self, all: &[T], now: T) -> T {
        match self {
            Change::Pick(k) => all.get(k).cloned().unwrap_or(now),
            _ => now,
        }
    }
}

fn tip(name: &str, v: &Viewer) -> String {
    let (head, _) = name.split_once(':').unwrap_or((name, ""));
    let head = head.trim_end_matches(['+', '-']);
    match head {
        "op" => {
            let k: usize = name[3..].parse().unwrap_or(0);
            match v.curves.ops.get(k).map(Op::name) {
                Some("Savitzky-Golay") => {
                    "Smooth by fitting a polynomial to each window: peaks keep their height well"
                }
                Some("Moving average") => "Smooth by the mean of a window of points",
                Some("Median") => "Remove spikes by the median of a window of points",
                Some("LOWESS") => "Smooth by local weighted lines, robust against outliers",
                Some("Low pass") => {
                    "Remove fast changes with a Fourier filter; needs evenly spaced X"
                }
                Some("Differentiate") => "Slope of the curve",
                Some("Integrate") => "Running trapezoid integral from the first point",
                Some("Interpolate") => "Values at the X of another curve, or on an even grid",
                Some("Normalize") => "Scale to a maximum, range, area, value or Z score",
                Some("Average") => "Mean and standard deviation of several curves",
                Some("Subtract") => "This curve minus another",
                Some("Divide") => "This curve divided by another",
                Some("Spectrum") => "Fourier amplitude or power density; needs evenly spaced X",
                _ => "Find a baseline and write it, with or without subtracting it",
            }
        }
        "apply" => "Write the result as new columns (one undo step)",
        "cancel" => "Leave everything as it was (Esc)",
        "process" => "Smooth, differentiate, spectrum and more, with a live preview",
        "other" => "Use this curve",
        "window" => "Number of points in the window (odd)",
        "order" => "Order of the polynomial or filter",
        "fraction" => "Share of the points each local line uses",
        "passes" => "Passes that weigh outliers down",
        "cutoff" => "Frequency kept up to, in cycles per X unit",
        "at" => "The X whose value becomes 1",
        "method" => "How values between points are computed",
        "how" => "What the data are divided by",
        "psd" => "Amplitude in data units, or power per frequency",
        "taper" => "Window applied before the transform",
        "detrend" => "What is removed before the transform",
        "base" => "How the baseline is found",
        "degree" => "Degree of the baseline polynomial",
        "lambda" => "Stiffness: larger is straighter (counted in points)",
        "p" => "Weight of points above the baseline: smaller hugs the bottom",
        "subtract" => "Also write the data with the baseline removed",
        _ => crate::peaksview::tip(head),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_signal::{Curve, Duplicates, smooth};

    fn column<'a>(project: &'a exodus_model::Project, name: &str) -> &'a ColumnData {
        let mut folders = vec![&project.root];
        while let Some(f) = folders.pop() {
            for w in &f.windows {
                if let Window::Workbook(b) = w
                    && b.name == "Book1"
                {
                    let sheet = &b.sheets[0];
                    return &sheet.columns.iter().find(|c| c.name == name).unwrap().data;
                }
            }
            folders.extend(f.folders.iter());
        }
        panic!("Book1 not found");
    }

    fn numbers(d: &ColumnData) -> Vec<f64> {
        match d {
            ColumnData::Numeric(v) => v.clone(),
            ColumnData::Mixed(v) => v
                .iter()
                .map(|c| match c {
                    Cell::Number(n) => *n,
                    _ => exodus_model::MISSING,
                })
                .collect(),
            ColumnData::Text(_) => panic!("a text column"),
        }
    }

    /// The column in the saved file holds the engine's numbers, bit for bit.
    #[test]
    fn the_saved_column_is_the_engines_result() {
        let bytes = include_bytes!("../../../web/example.opju").to_vec();
        let mut v = Viewer::example("Demo.opju", bytes.clone()).unwrap();
        let row = v.focused_graph().unwrap();
        v.ensure_graph(row);
        v.refresh_traces(row);
        let key = v.active_trace(row).unwrap().key;
        v.click_plot(row, key.layer, key.plot, false);
        v.style.tab = PlotTab::Process;
        v.choose_op(0);
        v.curves_settle();
        v.apply_process();
        assert!(v.curves.refusal.is_none(), "{:?}", v.curves.refusal);
        let built = crate::save::build(bytes.clone(), &v.project, &v.computed).unwrap();
        assert!(built.refused.is_empty(), "{:?}", built.refused.len());
        let back = exodus_opj::read_project(&built.bytes).unwrap().project;
        // A result is an ordinary column: numbers, no formula that could write over them.
        let formulas = back.root.all_windows().into_iter().filter_map(|w| match w {
            exodus_model::Window::Workbook(b) => Some(&b.sheets[0].columns),
            _ => None,
        });
        let written: Vec<_> = formulas.flatten().filter(|c| c.name == "AJ").collect();
        assert!(!written.is_empty() && written.iter().all(|c| c.formula.is_none()));

        let source = exodus_opj::read_project(&bytes).unwrap().project;
        let (x, y) = (
            numbers(column(&source, "AB")),
            numbers(column(&source, "AC")),
        );
        let curve = Curve::new(&x, &y, Duplicates::Mean).unwrap();
        let want = curve.scatter(&smooth::savitzky_golay(&curve, 21, 2, 0).unwrap());
        let got = numbers(column(&back, "AJ"));
        assert_eq!(got.len(), want.len());
        for (i, (a, b)) in got.iter().zip(&want).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "row {i}");
        }
    }
}
