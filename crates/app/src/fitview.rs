//! The fit in the window: which plot the card fits, the commands a fit makes, the card in the
//! inspector, the report pane and the tooltips with more digits. The rules are pure and
//! tested in `fitting.rs`, `fitmodel.rs`, `numfmt.rs` and `layout.rs`; this file connects them
//! to the viewer's state and draws them.

use crate::edit::Command;
pub use crate::fitcustom::{CustomDraft, FormulaEdit};
use crate::fitmodel::{CATALOGUE, MAX_ORDER, ModelKind, Unit};
use crate::fitting::{self, FitRecord, Spec, Target, Weights};
use crate::interact::note_lines;
use crate::layout::{self, CardShape, FitCard, INSPECTOR_PAD, NOTE_LINE};
use crate::numfmt;
use crate::paint::{self, Painter, inset, mono, sans, stroke, with_alpha};
use crate::platform::Modifiers;
use crate::rows::Kind;
use crate::selection::Selection;
use crate::split::{Edge, PaneId};
use crate::textedit::{Outcome as KeyOutcome, TextEdit};
use crate::view::{Hover, PaneView, Viewer};
use exodus_model::{Plot, Window, WindowId};
use exodus_scene::{Color, HAlign, PathCommand, Point, Rect};
use std::collections::BTreeSet;

/// A number with more to say than the card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitHover {
    /// Parameter `k` of the card's fit.
    Param(usize),
    Chi2,
    AdjR2,
    /// The status badge: what the status means.
    Badge,
    /// A correlation cell of the report (row, column).
    Cell(usize, usize),
    /// AIC and BIC.
    Criteria,
    /// The model chip `k` of the catalogue.
    Model(usize),
    /// A control, with what it does.
    Tip(&'static str),
}

/// Which value of the card is being typed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Start(usize),
    Min(usize),
    Max(usize),
    From,
    To,
}

/// What the next fit will be, before there is one.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub model: ModelKind,
    pub weights: Weights,
    pub x_range: (Option<f64>, Option<f64>),
    pub bands: (bool, bool),
    /// The bounds rows of the card are shown.
    pub bounds_open: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Draft {
            model: ModelKind::Gauss,
            weights: Weights::None,
            x_range: (None, None),
            bands: (false, false),
            bounds_open: false,
        }
    }
}

/// A start value being typed over.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamEdit {
    pub target: Target,
    pub field: Typed,
    pub edit: TextEdit,
}

/// The plot the card is about, and the rows the selection gives it (`None`: all).
#[derive(Clone, Debug, PartialEq)]
pub struct UiTarget {
    pub graph_row: usize,
    pub target: Target,
    pub rows: Option<BTreeSet<usize>>,
}

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A parameter's name as the card shows it: digits as subscripts, Greek where Origin's
/// reports use it (the decay constants are tau), its unit after it.
pub(crate) fn param_label(name: &str, unit: Unit, rec: Option<&FitRecord>) -> String {
    let greek = match name.strip_prefix('t') {
        Some(rest) if unit != Unit::Typed && rest.chars().all(|c| c.is_ascii_digit()) => {
            format!("\u{3c4}{rest}")
        }
        _ => name.to_string(),
    };
    let mut s = numfmt::subscript(&greek);
    let u = rec.map(|r| match unit {
        Unit::X => r.source.x_units.as_str(),
        Unit::Y => r.source.y_units.as_str(),
        Unit::Other | Unit::Typed => "",
    });
    if let Some(u) = u.filter(|u| !u.is_empty() && u.chars().count() <= 6) {
        s.push(' ');
        s.push_str(u);
    }
    s
}

/// The weightings of the card: value, label, tooltip.
const WEIGHTS: [(Weights, &str, &str); 4] = [
    (
        Weights::None,
        "None",
        "No weights: every point counts the same",
    ),
    (
        Weights::Instrumental,
        "1/\u{3c3}\u{b2}",
        "Instrumental: w = 1/\u{3c3}\u{b2}, \u{3c3} from the plot's Y error column",
    ),
    (
        Weights::Statistical,
        "1/y",
        "Statistical: w = 1/y, for counting data (y > 0)",
    ),
    (
        Weights::Direct,
        "w",
        "Direct: the Y error column holds the weights themselves",
    ),
];

const CONV_SQRT: &str = "Errors scaled by \u{221a}\u{3c7}\u{b2}\u{1d63}";

/// Where each row of `old` is in `new`: folders by path, windows by folder, kind and text,
/// rows alike in order.
fn row_map(old: &[crate::rows::Row], new: &[crate::rows::Row]) -> Vec<Option<usize>> {
    let key = |r: &crate::rows::Row| {
        let folder = r.path.len() - usize::from(r.is_window);
        (
            r.is_window,
            r.path[..folder].to_vec(),
            r.kind as u8,
            r.text.clone(),
        )
    };
    let mut taken = vec![false; new.len()];
    old.iter()
        .map(|o| {
            let k = key(o);
            let at = (0..new.len()).find(|&i| !taken[i] && key(&new[i]) == k)?;
            taken[at] = true;
            Some(at)
        })
        .collect()
}

impl Viewer {
    // -- which plot ---------------------------------------------------------------------------

    /// Books holding a fitted curve (the source layer's fit plots read their sheet `Curve`).
    pub fn fit_curve_books(&self) -> BTreeSet<String> {
        self.fits
            .records
            .iter()
            .map(|r| r.curve_book.clone())
            .collect()
    }

    pub(crate) fn is_fit_curve(&self, p: &Plot) -> bool {
        p.y.sheet == "Curve" && self.fits.records.iter().any(|r| r.curve_book == p.y.book)
    }

    pub(crate) fn graph_name_of(&self, row: usize) -> Option<(WindowId, String)> {
        match self.window(row)? {
            Window::Graph(g) => Some((g.id, g.name.clone())),
            _ => None,
        }
    }

    /// The tree row of a fit target's graph: by its id, else by name.
    fn target_row(&self, t: &Target) -> Option<usize> {
        if t.graph_id.is_none() {
            self.row_named(&t.graph)
        } else {
            self.row_of(t.graph_id)
        }
    }

    fn row_named(&self, name: &str) -> Option<usize> {
        (0..self.rows.len()).find(|&i| {
            self.rows[i].is_window
                && match self.window(i) {
                    Some(Window::Graph(g)) => g.name == name,
                    Some(Window::Note(n)) => n.name == name,
                    Some(Window::Workbook(b)) => b.name == name,
                    _ => false,
                }
        })
    }

    /// The record whose report is the note at tree row `row`.
    pub fn report_of(&self, row: usize) -> Option<usize> {
        let Some(Window::Note(n)) = self.window(row) else {
            return None;
        };
        self.fits.records.iter().position(|r| r.report == n.name)
    }

    /// Selects plot `plot` of graph row `graph`. The fitted curve stands for its source plot;
    /// the zero line of a residual graph is not a plot to fit.
    pub fn select_plot(&mut self, graph: usize, layer: usize, plot: usize) {
        let Some(Window::Graph(g)) = self.window(graph) else {
            return;
        };
        let Some(p) = g.layers.get(layer).and_then(|l| l.plots.get(plot)) else {
            return;
        };
        if self.is_fit_curve(p) {
            if let Some(rec) = self.fits.records.iter().find(|r| r.curve_book == p.y.book)
                && let Some(row) = self.target_row(&rec.target)
            {
                self.sel = Selection::Plot {
                    graph: row,
                    layer: rec.target.layer,
                    plot: rec.target.plot,
                };
            }
            return;
        }
        if p.function.is_some() && self.fits.records.iter().any(|r| r.residual_graph == g.name) {
            return;
        }
        self.sel = Selection::Plot { graph, layer, plot };
    }

    /// What the card fits: the selected plot, the plot of the selected points in the focused
    /// graph, or the fit already made in the graph that is selected or shown.
    pub fn fit_target(&self) -> Option<UiTarget> {
        let focused_graph = self
            .ws
            .focused()
            .current()
            .filter(|&t| self.rows.get(t).is_some_and(|r| r.kind == Kind::Graph));
        let of_graph = |row: usize| -> Option<UiTarget> {
            let (id, name) = self.graph_name_of(row)?;
            let rec = self.fits.records.iter().find(|r| {
                if r.target.graph_id.is_none() {
                    r.target.graph == name
                } else {
                    r.target.graph_id == id
                }
            })?;
            Some(UiTarget {
                graph_row: row,
                target: rec.target.clone(),
                rows: rec.spec.rows.clone(),
            })
        };
        match &self.sel {
            Selection::Plot { graph, layer, plot } => {
                let (graph_id, name) = self.graph_name_of(*graph)?;
                Some(UiTarget {
                    graph_row: *graph,
                    target: Target {
                        graph: name,
                        graph_id,
                        layer: *layer,
                        plot: *plot,
                    },
                    rows: None,
                })
            }
            Selection::Rows { book, sheet, rows } => {
                let row = focused_graph?;
                let Some(Window::Graph(g)) = self.window(row) else {
                    return None;
                };
                let gv = self.graphs.get(&row)?;
                let q = gv.geom.points.iter().find(|q| {
                    rows.contains(&q.row)
                        && g.layers[q.layer]
                            .plots
                            .get(q.plot)
                            .is_some_and(|p| p.y.book_id == *book && p.y.sheet == *sheet)
                })?;
                Some(UiTarget {
                    graph_row: row,
                    target: Target {
                        graph: g.name.clone(),
                        graph_id: g.id,
                        layer: q.layer,
                        plot: q.plot,
                    },
                    rows: Some(rows.clone()),
                })
            }
            Selection::Axis { graph, .. } | Selection::Object { graph, .. } => of_graph(*graph),
            // Cells being edited or measured: the inspector is the sheet's.
            Selection::Cells { .. } => None,
            Selection::None => of_graph(focused_graph?),
        }
    }

    pub(crate) fn record_for(&self, t: &UiTarget) -> Option<&FitRecord> {
        self.fits.find(&t.target).map(|i| &self.fits.records[i])
    }

    pub(crate) fn target_plot(&self, t: &UiTarget) -> Option<&Plot> {
        let Some(Window::Graph(g)) = self.window(t.graph_row) else {
            return None;
        };
        g.layers.get(t.target.layer)?.plots.get(t.target.plot)
    }

    /// The plots of `t`'s layer a fit can take: worksheet data that is no fit's own.
    pub fn layer_targets(&self, t: &UiTarget) -> Vec<Target> {
        let Some(Window::Graph(g)) = self.window(t.graph_row) else {
            return Vec::new();
        };
        let Some(l) = g.layers.get(t.target.layer) else {
            return Vec::new();
        };
        let curves = self.fit_curve_books();
        l.plots
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.function.is_none()
                    && p.kind != exodus_model::PlotKind::Bar
                    && !curves.contains(&p.y.book)
            })
            .map(|(k, _)| Target {
                plot: k,
                ..t.target.clone()
            })
            .collect()
    }

    /// The bounds rows are on: chosen, or the fit is global (sharing is set there).
    fn bounds_open(&self, rec: Option<&FitRecord>) -> bool {
        rec.is_some_and(|r| self.fit_draft.bounds_open || r.group.is_some())
    }

    // -- commands -----------------------------------------------------------------------------

    /// The tree after a fit step: rows again, every figure laid out again, and nothing that
    /// points at a window that is gone.
    pub fn fits_changed(&mut self) {
        // A workbook that left or came back moves the tree rows below it. History needs no
        // renumbering: its steps are undone in order, each against the rows it was made on.
        let rows = crate::rows::flatten(&self.project);
        let map = row_map(&self.rows, &rows);
        if map.iter().enumerate().any(|(i, m)| *m != Some(i)) {
            self.renumber_rows(&|r| map.get(r).copied().flatten());
        }
        self.rows = rows;
        self.graphs.clear();
        let n = self.rows.len();
        let gone: Vec<usize> = self
            .ws
            .panes
            .values()
            .flat_map(|p| p.tabs.iter().copied())
            .filter(|&t| t >= n || !self.rows[t].is_window)
            .collect();
        for t in gone {
            self.ws.forget(t);
        }
        self.linked_x.retain(|&g| g < n);
        let valid = |g: usize| g < n && self.rows[g].kind == Kind::Graph;
        match self.sel {
            Selection::Axis { graph, .. } | Selection::Plot { graph, .. } if !valid(graph) => {
                self.sel = Selection::None
            }
            _ => {}
        }
        if let Selection::Plot { graph, layer, plot } = self.sel
            && let Some(Window::Graph(g)) = self.window(graph)
            && g.layers
                .get(layer)
                .and_then(|l| l.plots.get(plot))
                .is_none()
        {
            self.sel = Selection::None;
        }
        self.report_hits.clear();
    }

    /// Runs a fit of `target` with `spec` as one undoable step.
    pub(crate) fn run_fit(&mut self, target: Target, spec: Spec, label: String) {
        self.param_edit = None;
        let typed = match &spec.model {
            ModelKind::Custom(c) => Some(c.text().to_string()),
            _ => None,
        };
        let group = self
            .fits
            .find(&target)
            .and_then(|i| self.fits.records[i].group.clone());
        let done = match group {
            Some(g) => self.fit_group(g.members, &target, spec, g.shared),
            None => fitting::apply(&mut self.project, &mut self.fits, &target, spec),
        };
        match done {
            Ok(swap) => {
                if let Some(text) = typed {
                    self.fit_custom.text = text;
                    self.fit_custom.open = None;
                }
                self.record_fit(swap, label);
            }
            Err(e) => self.fit_refusal = Some(e),
        }
    }

    /// Records a fit step as one undoable command.
    pub(crate) fn record_fit(&mut self, swap: fitting::Swap, label: String) {
        self.fit_refusal = None;
        self.history.record(Command {
            tree: None,
            label: label.clone(),
            changes: Vec::new(),
            fit: Some(Box::new(swap)),
            sheet: None,
            graph: None,
            style: None,
        });
        self.fits_changed();
        self.flash = Some(label);
    }

    /// The global fit of `members` with `spec`'s model and options: `target` takes `spec`
    /// itself, the others keep their own rows and starts.
    fn fit_group(
        &mut self,
        members: Vec<Target>,
        target: &Target,
        spec: Spec,
        shared: Vec<bool>,
    ) -> Result<fitting::Swap, String> {
        let specs = members
            .iter()
            .map(|m| {
                if m == target {
                    return spec.clone();
                }
                let own = self.fits.find(m).map(|i| self.fits.records[i].spec.clone());
                match own {
                    Some(o) if o.model == spec.model => Spec {
                        rows: o.rows,
                        starts: o.starts,
                        ..spec.clone()
                    },
                    _ => Spec {
                        rows: None,
                        starts: None,
                        ..spec.clone()
                    },
                }
            })
            .collect();
        let mut shared = shared;
        shared.resize(spec.model.n_params(), false);
        fitting::apply_global(&mut self.project, &mut self.fits, &members, specs, shared)
    }

    /// The spec the card stands for: the fit's, or the draft's.
    fn card_spec(&self, t: &UiTarget) -> Result<Spec, String> {
        match self.shown_record(t) {
            Some(r) => Ok(r.spec.clone()),
            None if self.pending_custom(&t.target) => self.custom_spec(t),
            None => Ok(self.draft_spec(t)),
        }
    }

    /// Every plot of the layer fitted on its own, the results in one new workbook.
    pub(crate) fn fit_all(&mut self, t: &UiTarget) {
        let targets = self.layer_targets(t);
        let spec = match self.card_spec(t) {
            Ok(s) => Spec {
                rows: None,
                starts: None,
                ..s
            },
            Err(e) => return self.fit_refusal = Some(e),
        };
        match fitting::apply_batch(&mut self.project, &mut self.fits, &targets, &spec) {
            Ok((swap, table)) => {
                self.record_fit(swap, format!("Fit {} plots", targets.len()));
                self.flash = Some(format!(
                    "{} plots fitted; the results are in {table}",
                    targets.len()
                ));
            }
            Err(e) => self.fit_refusal = Some(e),
        }
    }

    /// Makes the layer's plots one global fit, or takes a global fit apart.
    fn toggle_global(&mut self, t: &UiTarget) {
        if let Some(rec) = self.record_for(t).cloned()
            && rec.group.is_some()
        {
            match fitting::apply(&mut self.project, &mut self.fits, &t.target, rec.spec) {
                Ok(swap) => self.record_fit(swap, "Fit the plots separately".into()),
                Err(e) => self.fit_refusal = Some(e),
            }
            return;
        }
        let targets = self.layer_targets(t);
        let spec = match self.card_spec(t) {
            Ok(s) => Spec {
                rows: None,
                starts: None,
                ..s
            },
            Err(e) => return self.fit_refusal = Some(e),
        };
        match self.fit_group(targets.clone(), &t.target, spec, Vec::new()) {
            Ok(swap) => self.record_fit(swap, format!("Global fit of {} plots", targets.len())),
            Err(e) => self.fit_refusal = Some(e),
        }
    }

    fn toggle_share(&mut self, t: &UiTarget, k: usize) {
        let Some(rec) = self.record_for(t).cloned() else {
            return;
        };
        let Some(group) = rec.group.clone() else {
            return;
        };
        let mut shared = group.shared.clone();
        shared.resize(rec.spec.model.n_params(), false);
        shared[k] = !shared[k];
        let what = if shared[k] { "Share" } else { "Separate" };
        let label = format!("{what} {}", rec.spec.model.params()[k].0);
        // A shared value starts where this plot's fit has it.
        let spec = Spec {
            starts: Viewer::current_values(&rec),
            ..rec.spec
        };
        match self.fit_group(group.members, &t.target, spec, shared) {
            Ok(swap) => self.record_fit(swap, label),
            Err(e) => self.fit_refusal = Some(e),
        }
    }

    /// Takes note of what in the file needs the workbooks `books`, so that removing their
    /// fits leaves them: a cell formula or link that reads one, or anything else the writer
    /// finds naming it.
    pub(crate) fn note_linked_books(&mut self, books: &[String]) {
        for name in books {
            let id = crate::fitting::workbooks(&self.project.root)
                .into_iter()
                .find(|w| w.name == *name)
                .map(|w| w.id);
            let named = format!("[{}]", name.to_lowercase());
            let read = self
                .computed
                .texts()
                .any(|(b, t)| Some(b) != id && t.to_lowercase().contains(&named));
            let why = if read {
                Some("a cell formula or link of the file reads it".to_string())
            } else {
                self.file_bytes()
                    .map(<[u8]>::to_vec)
                    .and_then(|b| crate::fitbook::file_refusal(b, name))
            };
            match why {
                Some(why) => self.fits.linked.insert(name.clone(), why),
                None => self.fits.linked.remove(name),
            };
        }
    }

    fn remove_fit(&mut self, target: &Target) {
        let book = self.record_name(target);
        self.note_linked_books(book.as_slice());
        let name = self
            .fits
            .find(target)
            .map(|i| self.fits.records[i].spec.model.name())
            .unwrap_or_default();
        if let Some(swap) = fitting::remove(&mut self.project, &mut self.fits, target) {
            let stays = book.and_then(|b| {
                let why = crate::fitbook::why_kept(&self.project, &b, &self.fits.linked)?;
                Some(format!("{b} stays: {why}"))
            });
            let label = format!("Removed {name} fit");
            self.history.record(Command {
                tree: None,
                label: label.clone(),
                changes: Vec::new(),
                fit: Some(Box::new(swap)),
                sheet: None,
                graph: None,
                style: None,
            });
            self.fits_changed();
            self.flash = Some(match stays {
                Some(s) => format!("{label}; {s}"),
                None => label,
            });
        }
    }

    fn record_name(&self, target: &Target) -> Option<String> {
        let i = self.fits.find(target)?;
        Some(self.fits.records[i].curve_book.clone())
    }

    /// A fit made on selected points follows the selection: a new range of that plot's points
    /// (more points than parameters) refits it. A fit of the whole plot stays as it is.
    pub fn follow_selection(&mut self) {
        let Selection::Rows { rows, .. } = &self.sel else {
            return;
        };
        let rows = rows.clone();
        let Some(t) = self.fit_target() else { return };
        let Some(rec) = self.record_for(&t).cloned() else {
            return;
        };
        if rec.spec.rows.is_none()
            || rec.spec.rows.as_ref() == Some(&rows)
            || rows.len() <= rec.spec.model.n_params()
        {
            return;
        }
        let spec = Spec {
            rows: Some(rows.clone()),
            ..rec.spec.clone()
        };
        let sorted: Vec<usize> = rows.into_iter().collect();
        let label = format!(
            "Refit {} on {}",
            rec.spec.model.name(),
            fitting::range_text(true, &sorted)
        );
        self.run_fit(t.target, spec, label);
    }

    /// Spec of a new fit of `t` with the draft's choices.
    fn draft_spec(&self, t: &UiTarget) -> Spec {
        Spec {
            x_range: self.fit_draft.x_range,
            bands: self.fit_draft.bands,
            ..Spec::new(
                self.fit_draft.model.clone(),
                self.fit_draft.weights,
                t.rows.clone(),
            )
        }
    }

    /// Picks a function of the "More" list.
    pub fn choose_function(&mut self, f: crate::fitlib::Func) {
        let Some(t) = self.fit_target() else { return };
        self.fit_custom.open = None;
        self.formula_edit = None;
        self.choose_model(&t, ModelKind::Lib(f));
    }

    fn open_functions(&mut self, at: Point) {
        let current = self
            .fit_target()
            .map(|t| self.model_of(self.shown_record(&t)));
        let items = crate::fitlib::ALL
            .into_iter()
            .map(|f| {
                Some(
                    crate::ctxmenu::MenuItem::new(
                        f.name(),
                        crate::ctxmenu::MenuCmd::FitFunction(f),
                    )
                    .checked(current == Some(ModelKind::Lib(f))),
                )
            })
            .collect();
        self.context_menu = Some(crate::ctxmenu::ContextMenu::new(at, items));
    }

    fn choose_model(&mut self, t: &UiTarget, m: ModelKind) {
        match self.record_for(t).cloned() {
            Some(rec) if rec.spec.model != m => {
                let label = format!("Fit {}", m.name());
                self.run_fit(t.target.clone(), rec.spec.with_model(m), label);
            }
            Some(_) => {}
            None => {
                self.fit_draft.model = m;
                self.fit_refusal = None;
            }
        }
    }

    fn choose_weights(&mut self, t: &UiTarget, w: Weights) {
        if w.needs_column() && self.target_plot(t).is_some_and(|p| p.y_error.is_none()) {
            self.fit_refusal = Some("This plot has no Y error column to weight by".into());
            return;
        }
        match self.shown_record(t).cloned() {
            Some(rec) if rec.spec.weights != w => {
                let what = match w {
                    Weights::None => "without weights",
                    Weights::Instrumental => "with weights 1/\u{3c3}\u{b2}",
                    Weights::Statistical => "with weights 1/y",
                    Weights::Direct => "with direct weights",
                };
                let label = format!("Refit {}", what);
                self.run_fit(
                    t.target.clone(),
                    Spec {
                        weights: w,
                        ..rec.spec
                    },
                    label,
                );
            }
            Some(_) => {}
            None => {
                self.fit_draft.weights = w;
                self.fit_refusal = None;
            }
        }
    }

    /// The values a refit starts from: the fit's own result where it is one, else where it
    /// started.
    pub(crate) fn current_values(rec: &FitRecord) -> Option<Vec<f64>> {
        let Some(o) = rec.outcome() else {
            // A typed model that could not even start (too few points) still has its start
            // values to change.
            return matches!(rec.spec.model, ModelKind::Custom(_)).then(|| {
                rec.spec
                    .starts
                    .clone()
                    .unwrap_or_else(|| vec![1.0; rec.spec.model.n_params()])
            });
        };
        Some(if o.status.usable() {
            o.params.clone()
        } else {
            o.starts.clone()
        })
    }

    fn toggle_lock(&mut self, t: &UiTarget, k: usize) {
        let Some(rec) = self.shown_record(t).cloned() else {
            return;
        };
        let Some(values) = Viewer::current_values(&rec) else {
            return;
        };
        let mut spec = rec.spec.clone();
        spec.locked.resize(values.len(), false);
        spec.locked[k] = !spec.locked[k];
        spec.starts = Some(values.clone());
        let (name, unit) = rec.spec.model.params()[k].clone();
        let label = if spec.locked[k] {
            format!(
                "Lock {} at {}",
                param_label(&name, unit, None),
                numfmt::value(values[k])
            )
        } else {
            format!("Unlock {}", param_label(&name, unit, None))
        };
        self.run_fit(t.target.clone(), spec, label);
    }

    // -- the card's geometry --------------------------------------------------------------------

    /// Where the card starts in the inspector, when there is one to show.
    pub fn fit_card_top(&self, ins: Rect) -> Option<f64> {
        self.fit_target()?;
        let y0 = ins.y + INSPECTOR_PAD;
        Some(match &self.sel {
            Selection::Axis { graph, layer, kind } => {
                let id = crate::edit::AxisId {
                    graph: *graph,
                    layer: *layer,
                    kind: *kind,
                };
                let axis = self.axis_of(id)?;
                let mut y = self.axis_panel_rects(ins, id).bottom;
                y += 20.0 * axis.breaks.len() as f64;
                if id.kind == crate::figure::AxisKind::X && self.linked_x.contains(graph) {
                    y += 20.0;
                }
                y + 16.0
            }
            Selection::Plot { .. } => {
                // Only the Fit tab has the fit card.
                if self.style.tab != crate::plotstyleview::PlotTab::Fit {
                    return None;
                }
                crate::plotstyleview::content_top(y0)
            }
            // Under the header: the measures of the selected range (two points or more).
            Selection::Rows { rows, .. } => {
                let measures = if rows.len() > 1 {
                    Viewer::MEASURES_H
                } else {
                    0.0
                };
                y0 + layout::HEADING_H + 20.0 + 16.0 + measures
            }
            Selection::Cells { .. } | Selection::Object { .. } => return None,
            Selection::None => y0 + layout::HEADING_H + 21.0 + 16.0,
        })
    }

    fn conventions(rec: &FitRecord) -> String {
        format!(
            "{CONV_SQRT} \u{b7} {} \u{b7} {:.0} % intervals",
            rec.weights_text(),
            fitting::CONFIDENCE * 100.0
        )
    }

    /// The note under the parameters, and whether it is a warning.
    fn card_note(&self, rec: Option<&FitRecord>) -> Option<(String, bool)> {
        if let Some(e) = &self.fit_refusal {
            return Some((e.clone(), true));
        }
        let rec = rec?;
        if let Some(n) = &rec.note {
            return Some((n.clone(), true));
        }
        match &rec.result {
            Err(e) => Some((format!("{e}."), true)),
            Ok(o) if !o.status.usable() => Some((
                format!(
                    "{} Start values shown.",
                    o.status.explain(fitting::settings().max_iterations)
                ),
                true,
            )),
            Ok(o) if o.status.warns() => {
                Some((o.status.explain(fitting::settings().max_iterations), true))
            }
            Ok(o) if !o.poor.is_empty() => Some((format!("{}.", o.poor[0]), true)),
            Ok(o) => o
                .errors_absent
                .clone()
                .or_else(|| fitting::comparison(rec))
                .map(|e| (e, false)),
        }
    }

    fn card_shape(&self, t: &UiTarget, w: f64) -> CardShape {
        let rec = self.shown_record(t);
        let model = self.model_of(rec);
        let custom = self.custom_shown(t);
        let o = rec.and_then(FitRecord::outcome);
        let usable = o.filter(|o| o.status.usable());
        CardShape {
            params: match o {
                Some(o) => o.params.len(),
                None if custom => self.custom_params(t).len(),
                None => 0,
            },
            poly: !custom && matches!(model, ModelKind::Poly(_)),
            formula: custom,
            formula_lines: if custom {
                self.formula_note_lines(t, w)
            } else {
                0
            },
            note_lines: self
                .card_note(rec)
                .map_or(0, |(s, _)| note_lines(&s, w).len()),
            stats: usable.is_some_and(|o| o.reduced_chi2.is_some() || o.adj_r_squared.is_some()),
            conv_lines: match (rec, usable) {
                (Some(rec), Some(_)) => note_lines(&Viewer::conventions(rec), w).len(),
                _ => 0,
            },
            fitted: rec.is_some(),
            bounds: o.is_some() && self.bounds_open(rec),
            many: self.layer_targets(t).len() > 1,
        }
    }

    /// The card's boxes for the inspector `ins`.
    pub fn fit_card_rects(&self, ins: Rect) -> Option<(UiTarget, FitCard)> {
        let top = self.fit_card_top(ins)?;
        let t = self.fit_target()?;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let shape = self.card_shape(&t, w);
        Some((t, layout::fit_card(x, top, w, shape)))
    }

    /// A press on the card. Returns false when it missed the card.
    pub fn press_fit_card(&mut self, ins: Rect, p: Point) -> bool {
        let Some((t, card)) = self.fit_card_rects(ins) else {
            return false;
        };
        if p.y < card.top || p.y > card.bottom {
            return false;
        }
        let real = self.record_for(&t).cloned();
        let rec = self.shown_record(&t).cloned();
        if let Some(k) = card.chips.iter().position(|c| layout::contains(*c, p)) {
            if k == layout::CHIPS - 1 {
                self.open_functions(p);
                return true;
            }
            let Some(chosen) = CATALOGUE.get(k) else {
                self.open_custom(&t, rec.as_ref());
                return true;
            };
            if self.fit_custom.open.take().is_some() {
                self.fit_refusal = None;
            }
            self.formula_edit = None;
            let m = match chosen {
                ModelKind::Poly(_) => match real.as_ref().map(|r| &r.spec.model) {
                    Some(ModelKind::Poly(n)) => ModelKind::Poly(*n),
                    _ => match &self.fit_draft.model {
                        ModelKind::Poly(n) => ModelKind::Poly(*n),
                        _ => ModelKind::Poly(2),
                    },
                },
                m => m.clone(),
            };
            self.choose_model(&t, m);
            return true;
        }
        if let Some(f) = card.formula
            && layout::contains(f, p)
        {
            self.begin_formula_edit(&t);
            return true;
        }
        if let Some([minus, _, plus]) = card.order {
            let cur = match self.model_of(rec.as_ref()) {
                ModelKind::Poly(n) => n,
                _ => 2,
            };
            let next = if layout::contains(minus, p) {
                Some(cur.saturating_sub(1).max(2))
            } else if layout::contains(plus, p) {
                Some((cur + 1).min(MAX_ORDER))
            } else {
                None
            };
            if let Some(n) = next {
                if n != cur {
                    self.choose_model(&t, ModelKind::Poly(n));
                }
                return true;
            }
        }
        if layout::contains(card.weights, p) {
            let k = ((p.x - card.weights.x) / (card.weights.width / 4.0)) as usize;
            self.choose_weights(&t, WEIGHTS[k.min(3)].0);
            return true;
        }
        for (rect, field) in card.x_range.iter().zip([Typed::From, Typed::To]) {
            if layout::contains(*rect, p) {
                let r = self
                    .shown_record(&t)
                    .map_or(self.fit_draft.x_range, |r| r.spec.x_range);
                let v = if field == Typed::From { r.0 } else { r.1 };
                self.open_field(&t, field, v);
                return true;
            }
        }
        for (k, b) in card.bounds.iter().enumerate() {
            let Some(rec) = self.shown_record(&t) else {
                break;
            };
            let (lo, hi) = rec.spec.bounds.get(k).copied().unwrap_or((None, None));
            let grouped = rec.group.is_some();
            if layout::contains(b[0], p) {
                self.open_field(&t, Typed::Min(k), lo);
                return true;
            }
            if layout::contains(b[1], p) {
                self.open_field(&t, Typed::Max(k), hi);
                return true;
            }
            if layout::contains(b[2], p) && grouped {
                self.toggle_share(&t, k);
                return true;
            }
        }
        if let Some(k) = card.toggles.iter().position(|b| layout::contains(*b, p)) {
            self.press_toggle(&t, k);
            return true;
        }
        if let Some(s) = card.scope {
            if layout::contains(s[0], p) {
                self.fit_all(&t);
                return true;
            }
            if layout::contains(s[1], p) {
                self.toggle_global(&t);
                return true;
            }
        }
        for (k, row) in card.params.iter().enumerate() {
            if layout::contains(row.lock, p) {
                self.toggle_lock(&t, k);
                return true;
            }
            if layout::contains(row.value, p) {
                if let Some(rec) = &rec
                    && let Some(values) = Viewer::current_values(rec)
                {
                    self.open_field(&t, Typed::Start(k), Some(values[k]));
                    return true;
                }
                if rec.as_ref().is_none_or(|r| r.outcome().is_none())
                    && let Some(v) = self.draft_start(&t, k)
                {
                    self.open_field(&t, Typed::Start(k), Some(v));
                    return true;
                }
            }
        }
        if layout::contains(card.range, p)
            && let Some(rec) = &rec
            && rec.spec.rows != t.rows
        {
            let spec = Spec {
                rows: t.rows.clone(),
                ..rec.spec.clone()
            };
            let label = match &t.rows {
                None => format!("Refit {} on all points", rec.spec.model.name()),
                Some(rows) => {
                    let v: Vec<usize> = rows.iter().copied().collect();
                    format!(
                        "Refit {} on {}",
                        rec.spec.model.name(),
                        fitting::range_text(true, &v)
                    )
                }
            };
            self.run_fit(t.target.clone(), spec, label);
            return true;
        }
        if let Some(k) = card.buttons.iter().position(|b| layout::contains(*b, p)) {
            match (rec, k) {
                (None, _) => {
                    let spec = if self.pending_custom(&t.target) {
                        match self.custom_spec(&t) {
                            Ok(spec) => spec,
                            Err(why) => {
                                self.fit_refusal = Some(why);
                                return true;
                            }
                        }
                    } else {
                        self.draft_spec(&t)
                    };
                    let label = format!("Fit {}", spec.model.name());
                    self.run_fit(t.target.clone(), spec, label);
                }
                (Some(rec), 0) => self.open_residuals(&rec),
                (Some(rec), 1) => self.open_report(&rec),
                (Some(_), _) => self.remove_fit(&t.target),
            }
            return true;
        }
        true
    }

    /// The tooltip target under `p` in the inspector.
    pub fn fit_hover(&self, ins: Rect, p: Point) -> Option<Hover> {
        let (t, card) = self.fit_card_rects(ins)?;
        let tip = |r: Rect, s: &'static str| Some(Hover::Fit(FitHover::Tip(s), r));
        let hit = |r: &Rect| layout::contains(*r, p);
        if let Some(k) = card.chips.iter().position(hit) {
            let c = card.chips[k];
            return match CATALOGUE.get(k) {
                Some(_) => Some(Hover::Fit(FitHover::Model(k), c)),
                None if k == layout::CHIPS - 1 => tip(c, "More of Origin's functions"),
                None => tip(c, "A formula you type"),
            };
        }
        if let Some([minus, _, plus]) = card.order {
            if hit(&minus) {
                return tip(minus, "One order less");
            }
            if hit(&plus) {
                return tip(plus, "One order more");
            }
        }
        if hit(&card.weights) {
            let k = ((p.x - card.weights.x) / (card.weights.width / 4.0)) as usize;
            return tip(card.weights, WEIGHTS[k.min(3)].2);
        }
        if hit(&card.x_range[0]) {
            return tip(
                card.x_range[0],
                "Fit only points from this x on; empty: all",
            );
        }
        if hit(&card.x_range[1]) {
            return tip(card.x_range[1], "Fit only points up to this x; empty: all");
        }
        for (i, what) in [
            "Show lower and upper bounds of the parameters (fit first)",
            "Draw the 95 % confidence band of the curve",
            "Draw the 95 % prediction band for new points (unweighted fits)",
        ]
        .into_iter()
        .enumerate()
        {
            if hit(&card.toggles[i]) {
                return tip(card.toggles[i], what);
            }
        }
        let shared = self.record_for(&t).is_some_and(|r| r.group.is_some());
        for b in &card.bounds {
            if hit(&b[0]) {
                return tip(b[0], "Lower bound; empty: none");
            }
            if hit(&b[1]) {
                return tip(b[1], "Upper bound; empty: none");
            }
            if hit(&b[2]) {
                return tip(
                    b[2],
                    if shared {
                        "One value for every plot of the global fit"
                    } else {
                        "Sharing needs a global fit"
                    },
                );
            }
        }
        if let Some(s) = card.scope {
            if hit(&s[0]) {
                return tip(
                    s[0],
                    "Fit each plot of the layer on its own, results in a table",
                );
            }
            if hit(&s[1]) {
                return tip(
                    s[1],
                    if shared {
                        "Take the global fit apart: this plot fitted on its own"
                    } else {
                        "Fit every plot of the layer at once; then share parameters"
                    },
                );
            }
        }
        for row in &card.params {
            if hit(&row.lock) {
                return tip(row.lock, "Lock: keep this value, do not fit it");
            }
        }
        if let Some(k) = card.buttons.iter().position(hit) {
            let what = match (card.buttons.len(), k) {
                (1, _) => "Fit the plot",
                (_, 0) => "Show the residuals beside the graph",
                (_, 1) => "Show the fit report",
                _ => "Remove the fit and its curve",
            };
            return tip(card.buttons[k], what);
        }
        if hit(&card.range) {
            return tip(card.range, "The data and rows that are fitted");
        }
        let o = self.shown_record(&t)?.outcome()?;
        if let Some(k) = card.params.iter().position(|row| {
            layout::contains(
                Rect {
                    width: row.row.width - layout::LOCK_W,
                    ..row.row
                },
                p,
            )
        }) {
            return Some(Hover::Fit(FitHover::Param(k), card.params[k].row));
        }
        if let Some(s) = card.stats {
            let what = [
                FitHover::Chi2,
                FitHover::AdjR2,
                FitHover::Criteria,
                FitHover::Criteria,
            ];
            for (r, h) in s.iter().zip(what) {
                if hit(r) {
                    return Some(Hover::Fit(h, *r));
                }
            }
        }
        let badge = r(ins.x + ins.width / 2.0, card.top, ins.width / 2.0, 34.0);
        if layout::contains(badge, p) && !o.params.is_empty() {
            return Some(Hover::Fit(FitHover::Badge, badge));
        }
        None
    }

    fn open_field(&mut self, t: &UiTarget, field: Typed, v: Option<f64>) {
        self.param_edit = Some(ParamEdit {
            target: t.target.clone(),
            field,
            edit: TextEdit::new(&v.map_or_else(String::new, numfmt::full)),
        });
    }

    fn press_toggle(&mut self, t: &UiTarget, k: usize) {
        let rec = self.shown_record(t).cloned();
        if k == 0 {
            if rec.is_some() {
                self.fit_draft.bounds_open = !self.fit_draft.bounds_open;
            } else {
                self.fit_refusal = Some("Fit first; then the parameters take bounds".into());
            }
            return;
        }
        let mut bands = rec.as_ref().map_or(self.fit_draft.bands, |r| r.spec.bands);
        let (on, what) = if k == 1 {
            bands.0 = !bands.0;
            (bands.0, "confidence band")
        } else {
            bands.1 = !bands.1;
            (bands.1, "prediction band")
        };
        match rec {
            Some(rec) => {
                if k == 2 && on && rec.spec.weights != Weights::None {
                    self.fit_refusal = Some(
                        "A prediction band needs the noise of a new point, which weights do not give; fit without weights".into(),
                    );
                    return;
                }
                let label = format!("{} {what}", if on { "Show" } else { "Hide" });
                self.run_fit(t.target.clone(), Spec { bands, ..rec.spec }, label);
            }
            None => self.fit_draft.bands = bands,
        }
    }

    // -- typing a start value --------------------------------------------------------------------

    /// The box of the start value being typed, on screen.
    pub fn param_field(&self) -> Option<Rect> {
        let e = self.param_edit.as_ref()?;
        let ins = self.detail_inspector()?;
        let (t, card) = self.fit_card_rects(ins)?;
        if t.target != e.target {
            return None;
        }
        Some(match e.field {
            Typed::Start(k) => {
                let row = card.params.get(k)?;
                r(
                    row.value.x - 4.0,
                    row.row.y - 2.0,
                    row.lock.x - 6.0 - (row.value.x - 4.0),
                    row.row.height + 4.0,
                )
            }
            Typed::Min(k) => card.bounds.get(k)?[0],
            Typed::Max(k) => card.bounds.get(k)?[1],
            Typed::From => card.x_range[0],
            Typed::To => card.x_range[1],
        })
    }

    pub fn place_param_caret(&mut self, p: Point) {
        let Some(b) = self.param_field() else { return };
        let Some(e) = self.param_edit.as_ref() else {
            return;
        };
        let inner = b.width - 18.0;
        let x = p.x - (b.x + 9.0) + self.edit_scroll(&e.edit, inner);
        let ui = self.ui;
        if let Some(e) = self.param_edit.as_mut() {
            e.edit.place(x, &|s: &str| {
                exodus_scene::TextMetrics::width(&ui, &paint::sans(s, 13.0, false, Color::BLACK))
            });
        }
    }

    /// Applies the typed start value: the fit runs again from it (a locked parameter stays at
    /// it). Text that is not a number is refused and the field stays open.
    pub fn commit_param(&mut self) -> bool {
        let Some(e) = self.param_edit.clone() else {
            return true;
        };
        // An empty bound or range end is none.
        let empty = e.edit.text.trim().is_empty() && !matches!(e.field, Typed::Start(_));
        let v = match crate::edit::parse_number(&e.edit.text) {
            Ok(v) => Some(v),
            Err(_) if empty => None,
            Err(why) => {
                self.fit_refusal = Some(why);
                return false;
            }
        };
        self.param_edit = None;
        let index = match e.field {
            Typed::Start(k) => k,
            field => {
                self.commit_option(&e.target, field, v);
                return true;
            }
        };
        let Some(v) = v else { return true };
        if self.set_draft_start(&e.target, index, v) {
            self.fit_refusal = None;
            return true;
        }
        let Some(i) = self.fits.find(&e.target) else {
            return true;
        };
        let rec = self.fits.records[i].clone();
        let Some(mut values) = Viewer::current_values(&rec) else {
            return true;
        };
        if values.get(index) == Some(&v) && rec.outcome().is_some_and(|o| o.status.usable()) {
            self.fit_refusal = None;
            return true;
        }
        values[index] = v;
        let (name, unit) = rec.spec.model.params()[index].clone();
        // A model solved directly has no start values: a typed value is kept (a fixed
        // intercept, for one).
        let mut spec_locked = rec.spec.locked.clone();
        spec_locked.resize(values.len(), false);
        if rec.spec.model.is_linear() {
            spec_locked[index] = true;
        }
        let locked = spec_locked[index];
        let label = format!(
            "{} {} = {}",
            if locked { "Lock" } else { "Start" },
            param_label(&name, unit, None),
            numfmt::value(v)
        );
        let spec = Spec {
            starts: Some(values),
            locked: spec_locked,
            ..rec.spec.clone()
        };
        self.run_fit(e.target, spec, label);
        true
    }

    /// A bound or an end of the x range, typed.
    fn commit_option(&mut self, target: &Target, field: Typed, v: Option<f64>) {
        let rec = self.fits.find(target).map(|i| &self.fits.records[i]);
        let rec = rec.filter(|_| !self.pending_custom(target)).cloned();
        let mut range = rec
            .as_ref()
            .map_or(self.fit_draft.x_range, |r| r.spec.x_range);
        let mut bounds = rec
            .as_ref()
            .map(|r| r.spec.bounds.clone())
            .unwrap_or_default();
        let what = match field {
            Typed::From => {
                range.0 = v;
                "x from".to_string()
            }
            Typed::To => {
                range.1 = v;
                "x to".to_string()
            }
            Typed::Min(k) | Typed::Max(k) => {
                let Some(b) = bounds.get_mut(k) else { return };
                let low = matches!(field, Typed::Min(_));
                if low {
                    b.0 = v
                } else {
                    b.1 = v
                }
                let side = if low { "lower" } else { "upper" };
                let name = rec
                    .as_ref()
                    .and_then(|r| r.spec.model.params().get(k).map(|n| n.0.clone()))
                    .unwrap_or_default();
                format!("{side} bound of {name}")
            }
            Typed::Start(_) => return,
        };
        let label = match v {
            Some(v) => format!("Set {what} to {}", numfmt::value(v)),
            None => format!("Clear {what}"),
        };
        match rec {
            Some(rec) => {
                if rec.spec.x_range == range && rec.spec.bounds == bounds {
                    return;
                }
                let spec = Spec {
                    x_range: range,
                    bounds,
                    ..rec.spec
                };
                self.run_fit(target.clone(), spec, label);
            }
            None => {
                self.fit_draft.x_range = range;
                self.fit_refusal = None;
            }
        }
    }

    /// A key while a start value is open. Returns false when the field does not take it.
    pub fn param_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let Some(e) = self.param_edit.as_mut() else {
            return false;
        };
        if mods.cmd && key == crate::view::KEY_Z {
            e.edit.revert();
            return true;
        }
        match e.edit.key(text, key, mods.shift, mods.cmd) {
            KeyOutcome::Edited => true,
            KeyOutcome::Ignored => false,
            KeyOutcome::Commit | KeyOutcome::Next { .. } => {
                self.commit_param();
                true
            }
            KeyOutcome::Cancel => {
                self.param_edit = None;
                self.fit_refusal = None;
                true
            }
        }
    }

    // -- residuals and report in the workspace ------------------------------------------------

    /// The residual graph beside its source, X axes linked.
    fn open_residuals(&mut self, rec: &FitRecord) {
        let (Some(src), Some(res)) = (
            self.target_row(&rec.target),
            self.row_named(&rec.residual_graph),
        ) else {
            return;
        };
        // Its X range starts as the source's now (the source may have been zoomed since).
        let src_x = match self.window(src) {
            Some(Window::Graph(g)) => g.layers.get(rec.target.layer).map(|l| l.x.clone()),
            _ => None,
        };
        if let (Some(sx), Some(row)) = (src_x, self.rows.get(res).cloned())
            && let Some(Window::Graph(g)) = crate::rows::window_mut(&mut self.project, &row)
            && let Some(l) = g.layers.first_mut()
            && (l.x.from != sx.from || l.x.to != sx.to)
        {
            l.x.from = sx.from;
            l.x.to = sx.to;
            self.graphs.remove(&res);
        }
        if self.ws.find(res).is_some() {
            self.ws.open(res);
        } else {
            let pane = self.ws.find(src).map(|(p, _)| p).unwrap_or(self.ws.focus);
            if let Some(p) = self.ws.panes.get_mut(&pane)
                && let Some(i) = p.tabs.iter().position(|&x| x == src)
            {
                p.active = i;
            }
            self.ws.split(pane, Edge::Right, res);
        }
        self.linked_x.insert(src);
        self.linked_x.insert(res);
        self.flash = Some(format!(
            "{}: X linked with {}",
            rec.residual_graph, rec.target.graph
        ));
    }

    /// The report under the residuals, or beside the source when they are not open.
    fn open_report(&mut self, rec: &FitRecord) {
        let Some(rep) = self.row_named(&rec.report) else {
            return;
        };
        if self.ws.find(rep).is_some() {
            self.ws.open(rep);
            return;
        }
        let res = self.row_named(&rec.residual_graph);
        let src = self.target_row(&rec.target);
        match (
            res.and_then(|r| self.ws.find(r)),
            src.and_then(|s| self.ws.find(s)),
        ) {
            (Some((pane, _)), _) => {
                self.ws.split(pane, Edge::Bottom, rep);
            }
            (None, Some((pane, _))) => {
                self.ws.split(pane, Edge::Right, rep);
            }
            _ => self.ws.open(rep),
        }
    }

    // -- drawing the card -----------------------------------------------------------------------

    /// The short header above the card when the card takes the inspector: the plot, the points
    /// or the graph. Heights match [`Viewer::fit_card_top`].
    pub fn draw_card_header(&self, p: &mut Painter<'_>, ins: Rect) {
        let th = p.th;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let mut y = ins.y + INSPECTOR_PAD;
        let Some(t) = self.fit_target() else { return };
        let plot = self.target_plot(&t).cloned();
        let what = plot.as_ref().map(|pl| match &pl.x {
            Some(xr) => format!("{} vs {}", pl.y.column, xr.column),
            None => pl.y.column.clone(),
        });
        match &self.sel {
            Selection::Plot { .. } => {
                heading(p, x, &mut y, "Plot", what.as_deref().unwrap_or(""));
                if let Some(pl) = &plot {
                    kv(
                        p,
                        x,
                        &mut y,
                        w,
                        "Data",
                        &format!("{} \u{b7} {}", pl.y.book, pl.y.sheet),
                    );
                    let err = pl
                        .y_error
                        .as_ref()
                        .map_or("none".to_string(), |e| format!("{} (yEr)", e.column));
                    kv(p, x, &mut y, w, "Y error", &err);
                }
            }
            Selection::Rows { rows, .. } => {
                heading(p, x, &mut y, "Points", what.as_deref().unwrap_or(""));
                p.text(
                    x,
                    y + 2.0,
                    &format!(
                        "{} selected \u{b7} Shift-click adds",
                        plural(rows.len(), "row", "rows")
                    ),
                    12.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
                y += 20.0;
            }
            Selection::None => {
                let name = self
                    .graph_name_of(t.graph_row)
                    .map(|(_, n)| n)
                    .unwrap_or_default();
                heading(p, x, &mut y, "Graph", &name);
                kv(p, x, &mut y, w, "Fitted", what.as_deref().unwrap_or(""));
            }
            Selection::Axis { .. } | Selection::Cells { .. } | Selection::Object { .. } => return,
        }
        p.hline(x, x + w, y + 2.0, th.line);
    }

    pub fn draw_fit_card(&self, p: &mut Painter<'_>, ins: Rect) {
        let Some((t, card)) = self.fit_card_rects(ins) else {
            return;
        };
        let th = p.th;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let rec = self.shown_record(&t);
        let model = self.model_of(rec);
        let custom = self.custom_shown(&t);
        let weights = rec.map_or(self.fit_draft.weights, |r| r.spec.weights);
        let o = rec.and_then(FitRecord::outcome);
        let model_name = if custom {
            "Custom model".to_string()
        } else {
            model.name()
        };
        let mut y = card.top;
        heading(p, x, &mut y, "Fit", &model_name);

        // The badge: the status, and never more than it is.
        let badge = match (rec, o) {
            (Some(_), Some(o)) => Some((o.badge(), o.warns())),
            (Some(_), None) => Some(("Not fitted".to_string(), true)),
            _ => None,
        };
        if let Some((text, warn)) = badge {
            let tw = p.text_width(&text, 11.0, true);
            let b = r(x + w - tw - 16.0, card.top + 15.0, tw + 16.0, 20.0);
            let (bg, fg) = if warn {
                (with_alpha(th.warn, 0.14), th.warn)
            } else {
                (th.ok_bg, th.ok_fg)
            };
            p.round(b, 10.0, Some(bg), None);
            p.text(
                b.x + b.width / 2.0,
                b.y + b.height / 2.0,
                &text,
                11.0,
                true,
                fg,
                HAlign::Center,
            );
        }

        // Model chips.
        for (k, c) in card.chips.iter().enumerate() {
            let (chip, on) = match (CATALOGUE.get(k), &model) {
                (Some(m), _) => (m.chip(), !custom && m.same_chip(&model)),
                // The last chip names the further function in use.
                (None, ModelKind::Lib(f)) if k == layout::CHIPS - 1 && !custom => (f.name(), true),
                (None, _) if k == layout::CHIPS - 1 => ("More\u{2026}", false),
                (None, _) => ("Custom", custom),
            };
            if on {
                p.round(*c, 8., Some(th.selected), Some(th.focus));
            } else {
                crate::inspector::capsule(p, *c, false);
            }
            let fg = if on { th.selected_text } else { th.text };
            p.text(
                c.x + c.width / 2.0,
                c.y + c.height / 2.0,
                chip,
                12.0,
                on,
                fg,
                HAlign::Center,
            );
        }
        self.draw_formula(p, &t, &card);
        if let (Some([minus, val, plus]), ModelKind::Poly(n)) = (card.order, model) {
            let cy = minus.y + minus.height / 2.0;
            p.text(x, cy, "Order", 12.0, false, th.muted, HAlign::Left);
            for (b, s, on) in [(minus, "\u{2212}", n > 2), (plus, "+", n < MAX_ORDER)] {
                p.round(b, 6.0, Some(th.field), Some(th.line));
                let col = if on {
                    th.text
                } else {
                    with_alpha(th.muted, 0.5)
                };
                p.text(b.x + b.width / 2.0, cy, s, 14.0, false, col, HAlign::Center);
            }
            p.runs(
                val.x + val.width / 2.0,
                cy,
                vec![mono(&n.to_string(), 13.0, th.text)],
                HAlign::Center,
            );
        }

        // Weights: those of the error column only where the plot has one.
        let has_err = self.target_plot(&t).is_some_and(|pl| pl.y_error.is_some());
        let seg = card.weights;
        p.round(seg, 9., Some(th.inset), None);
        let quarter = seg.width / 4.0;
        for (i, (w, label, _)) in WEIGHTS.iter().enumerate() {
            let cell = r(seg.x + i as f64 * quarter, seg.y, quarter, seg.height);
            let on = *w == weights;
            crate::inspector::segment(p, crate::paint::inset(cell, 2.), on, false);
            let fg = if w.needs_column() && !has_err {
                with_alpha(th.muted, 0.6)
            } else {
                th.text
            };
            let run = p.fit_run(sans(label, 12.0, on, fg), quarter - 8.0);
            p.runs(
                cell.x + quarter / 2.0,
                cell.y + cell.height / 2.0,
                vec![run],
                HAlign::Center,
            );
        }

        // The x range.
        let range = rec.map_or(self.fit_draft.x_range, |r| r.spec.x_range);
        let typing = self.param_edit.as_ref().filter(|e| e.target == t.target);
        let cy = card.x_range[0].y + card.x_range[0].height / 2.0;
        p.text(x, cy, "x from", 12.0, false, th.muted, HAlign::Left);
        p.text(
            card.x_range[1].x - 14.0,
            cy,
            "to",
            12.0,
            false,
            th.muted,
            HAlign::Center,
        );
        for (b, v) in card.x_range.iter().zip([range.0, range.1]) {
            small_field(p, *b, v, "any");
        }
        if let (Some(rec), Some(_)) = (rec, o) {
            for (k, b) in card.bounds.iter().enumerate() {
                let (lo, hi) = rec.spec.bounds.get(k).copied().unwrap_or((None, None));
                let cy = b[0].y + b[0].height / 2.0;
                p.text(x, cy, "bounds", 11.0, false, th.muted, HAlign::Left);
                small_field(p, b[0], lo, "min");
                small_field(p, b[1], hi, "max");
                let group = rec.group.as_ref();
                let on = group.is_some_and(|g| g.shared.get(k).copied().unwrap_or(false));
                pill(p, b[2], "share", on, group.is_some());
            }
        }
        if let Some(e) = typing
            && let Some(b) = self.param_field()
            && !matches!(e.field, Typed::Start(_))
        {
            self.edit_box(p, b, &e.edit, self.fit_refusal.is_some());
        }

        // Parameters: value rounded to its error, the error to two digits; a fit that is not
        // a result shows only where it started.
        if let (Some(rec), Some(o)) = (rec, o) {
            let names = rec.spec.model.params();
            let editing = self
                .param_edit
                .as_ref()
                .filter(|e| e.target == t.target)
                .and_then(|e| match e.field {
                    Typed::Start(k) => Some(k),
                    _ => None,
                });
            for (k, row) in card.params.iter().enumerate() {
                let cy = row.row.y + row.row.height / 2.0;
                let (name, unit) = names[k].clone();
                let hovered = matches!(self.hover, Hover::Fit(FitHover::Param(h), _) if h == k);
                if hovered && editing != Some(k) {
                    p.round(
                        inset(
                            r(
                                row.row.x - 6.0,
                                row.row.y,
                                row.row.width + 6.0,
                                row.row.height,
                            ),
                            0.0,
                        ),
                        4.0,
                        Some(with_alpha(th.text, 0.05)),
                        None,
                    );
                }
                let label = p.fit_run(
                    mono(&param_label(&name, unit, Some(rec)), 12.0, th.muted),
                    54.0,
                );
                p.runs(row.row.x, cy, vec![label], HAlign::Left);
                let locked = o.fixed.get(k).copied().unwrap_or(false);
                if editing != Some(k) {
                    let vr = row.value.x + row.value.width;
                    if o.status.usable() {
                        let (v, e) = numfmt::with_error(o.params[k], o.std_errors[k]);
                        p.runs(vr, cy, vec![mono(&v, 12.0, th.text)], HAlign::Right);
                        let tail = if locked {
                            "locked".to_string()
                        } else {
                            e.map(|e| format!("\u{b1} {e}")).unwrap_or_default()
                        };
                        p.runs(
                            vr + layout::ERR_W - 6.0,
                            cy,
                            vec![mono(&tail, 12.0, th.muted)],
                            HAlign::Right,
                        );
                    } else {
                        p.runs(
                            vr,
                            cy,
                            vec![mono(&numfmt::value(o.starts[k]), 12.0, th.muted)],
                            HAlign::Right,
                        );
                        p.runs(
                            vr + layout::ERR_W - 6.0,
                            cy,
                            vec![mono("start", 12.0, th.muted)],
                            HAlign::Right,
                        );
                    }
                }
                lock_glyph(
                    p,
                    Point {
                        x: row.lock.x + row.lock.width / 2.0,
                        y: cy,
                    },
                    locked,
                    if locked {
                        th.accent
                    } else {
                        with_alpha(th.muted, 0.7)
                    },
                );
            }
            if let Some(e) = self.param_edit.as_ref().filter(|e| e.target == t.target)
                && matches!(e.field, Typed::Start(_))
                && let Some(b) = self.param_field()
            {
                self.edit_box(p, b, &e.edit, self.fit_refusal.is_some());
            }
        }

        if o.is_none() {
            self.draw_start_rows(p, &t, &card);
        }

        if let (Some(nr), Some((text, warn))) = (card.note, self.card_note(rec)) {
            let col = if warn { th.warn } else { th.muted };
            for (i, l) in note_lines(&text, w).iter().enumerate() {
                p.text(
                    nr.x,
                    nr.y + 8.0 + i as f64 * NOTE_LINE,
                    l,
                    11.0,
                    false,
                    col,
                    HAlign::Left,
                );
            }
        }

        if let (Some(s), Some(o)) = (card.stats, o) {
            let ic = fitting::criteria(o);
            let tiles = [
                ("Reduced \u{3c7}\u{b2}", o.reduced_chi2.map(numfmt::chi2)),
                ("Adj. R\u{b2}", o.adj_r_squared.map(numfmt::r_squared)),
                ("AIC", ic.map(|c| numfmt::sig(c.0, 5))),
                ("BIC", ic.map(|c| numfmt::sig(c.1, 5))),
            ];
            for (b, (label, v)) in s.iter().zip(tiles) {
                p.round(*b, 6.0, None, Some(th.line));
                p.text(
                    b.x + 9.0,
                    b.y + 14.0,
                    label,
                    11.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
                let (v, col) = match v {
                    Some(v) => (v, th.text),
                    None => ("not defined".to_string(), th.muted),
                };
                p.runs(
                    b.x + 9.0,
                    b.y + 32.0,
                    vec![mono(&v, 13.0, col)],
                    HAlign::Left,
                );
            }
        }
        if let (Some(c), Some(rec)) = (card.conventions, rec) {
            for (i, l) in note_lines(&Viewer::conventions(rec), w).iter().enumerate() {
                p.text(
                    c.x,
                    c.y + 7.0 + i as f64 * NOTE_LINE,
                    l,
                    11.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
            }
        }

        let bands = rec.map_or(self.fit_draft.bands, |r| r.spec.bands);
        pill(
            p,
            card.toggles[0],
            "Bounds",
            self.bounds_open(rec),
            rec.is_some(),
        );
        pill(p, card.toggles[1], "Conf. band", bands.0, true);
        pill(
            p,
            card.toggles[2],
            "Pred. band",
            bands.1 && weights == Weights::None,
            weights == Weights::None,
        );

        // The data: which columns and which rows; an action when the selection differs.
        let plot = self.target_plot(&t);
        let what = plot.map(|pl| match &pl.x {
            Some(xr) => format!("{} vs {}", pl.y.column, xr.column),
            None => pl.y.column.clone(),
        });
        let sel_rows: Vec<usize> = match &t.rows {
            Some(rs) => rs.iter().copied().collect(),
            None => Vec::new(),
        };
        let cy = card.range.y + card.range.height / 2.0;
        let (text, col) = match rec {
            Some(rec) if rec.spec.rows != t.rows => (
                match &t.rows {
                    None => "Fit all points of the plot instead".to_string(),
                    Some(_) => format!(
                        "Fit only the {} instead",
                        plural(sel_rows.len(), "selected point", "selected points")
                    ),
                },
                th.accent,
            ),
            Some(rec) => (
                format!("{} \u{b7} {}", what.unwrap_or_default(), rec.range_text()),
                th.muted,
            ),
            None => {
                let n = plot
                    .and_then(|pl| {
                        fitting::points(
                            &self.project,
                            pl,
                            t.rows.as_ref(),
                            Weights::None,
                            (None, None),
                        )
                        .ok()
                    })
                    .map(|pts| (pts.rows, pts.masked));
                let range = n.map_or("no points".to_string(), |(rows, masked)| {
                    let r = fitting::range_text(t.rows.is_some(), &rows);
                    match masked {
                        0 => r,
                        m => format!("{r}, {}", fitting::masked_note(m)),
                    }
                });
                (
                    format!("{} \u{b7} {range}", what.unwrap_or_default()),
                    th.muted,
                )
            }
        };
        let run = p.fit_run(sans(&text, 12.0, col == th.accent, col), w);
        p.runs(x, cy, vec![run], HAlign::Left);

        if let Some(s) = card.scope {
            let global = rec.is_some_and(|r| r.group.is_some());
            let n = self.layer_targets(&t).len();
            pill(p, s[0], &format!("Fit all {n} plots"), false, true);
            pill(p, s[1], "Global fit", global, true);
        }

        // Buttons.
        let labels: Vec<String> = if rec.is_some() {
            vec!["Residuals".into(), "Report".into(), "Remove".into()]
        } else {
            vec![format!("Fit {model_name}")]
        };
        for (b, label) in card.buttons.iter().zip(&labels) {
            let primary = rec.is_none();
            if primary {
                p.primary(*b, false);
            } else {
                crate::inspector::capsule(p, *b, false);
            }
            let fg = if primary { th.on_accent } else { th.text };
            p.text(
                b.x + b.width / 2.0,
                b.y + b.height / 2.0,
                label,
                12.0,
                true,
                fg,
                HAlign::Center,
            );
        }
    }

    // -- tooltips -----------------------------------------------------------------------------

    fn tooltip_lines(&self, h: FitHover) -> Vec<String> {
        match h {
            FitHover::Tip(s) => return note_lines(s, 300.0),
            FitHover::Model(k) => {
                return CATALOGUE
                    .get(k)
                    .map(|m| note_lines(&format!("{}: {}", m.name(), m.formula()), 300.0))
                    .unwrap_or_default();
            }
            _ => {}
        }
        let (rec, o) = match h {
            FitHover::Cell(..) => {
                let Some(rec) = self.hovered_report() else {
                    return Vec::new();
                };
                match rec.outcome() {
                    Some(o) => (rec, o),
                    None => return Vec::new(),
                }
            }
            _ => {
                let Some(t) = self.fit_target() else {
                    return Vec::new();
                };
                let Some(rec) = self.record_for(&t) else {
                    return Vec::new();
                };
                match rec.outcome() {
                    Some(o) => (rec, o),
                    None => return Vec::new(),
                }
            }
        };
        let names = rec.spec.model.params();
        let label = |k: usize| param_label(&names[k].0, names[k].1, None);
        match h {
            FitHover::Badge => {
                let mut t = o.status.explain(fitting::settings().max_iterations);
                if !o.poor.is_empty() {
                    t = format!("{} {}", fitting::POOR_RULE, t);
                }
                note_lines(&t, 300.0)
            }
            FitHover::Param(k) if !o.status.usable() => vec![format!(
                "{} started at {}: not a result",
                label(k),
                numfmt::full(o.starts[k])
            )],
            FitHover::Param(k) => {
                let mut v = vec![format!("{} = {}", label(k), numfmt::full(o.params[k]))];
                if o.fixed.get(k).copied().unwrap_or(false) {
                    v.push("Locked: not fitted, no error".into());
                    return v;
                }
                match o.std_errors[k] {
                    Some(se) => v.push(format!("Standard error {}", numfmt::full(se))),
                    None => v.push(
                        o.errors_absent
                            .clone()
                            .unwrap_or_else(|| "No standard error".into()),
                    ),
                }
                if let Some((a, b)) = o.conf_int[k] {
                    v.push(format!(
                        "{:.0} % interval {} to {}",
                        fitting::CONFIDENCE * 100.0,
                        numfmt::sig(a, 8),
                        numfmt::sig(b, 8)
                    ));
                }
                if let (Some(t), Some(pv)) = (o.t_values[k], o.p_values[k]) {
                    v.push(format!(
                        "t = {}, p = {}",
                        numfmt::sig(t, 4),
                        numfmt::p_value(pv)
                    ));
                }
                v.push(format!("Started at {}", numfmt::full(o.starts[k])));
                v
            }
            FitHover::Chi2 => {
                let mut v = vec![format!("\u{3c7}\u{b2} = {}", numfmt::full(o.chi2))];
                v.push(format!(
                    "{} points, {} fitted parameters, {}",
                    o.n_obs,
                    o.n_obs - o.dof,
                    plural(o.dof, "degree of freedom", "degrees of freedom")
                ));
                if o.masked > 0 {
                    v.push(fitting::masked_note(o.masked));
                }
                if let Some(c) = o.reduced_chi2 {
                    v.push(format!("Reduced \u{3c7}\u{b2} = {}", numfmt::full(c)));
                }
                v
            }
            FitHover::AdjR2 => {
                let mut v = Vec::new();
                if let Some(a) = o.adj_r_squared {
                    v.push(format!("Adj. R\u{b2} = {}", numfmt::full(a)));
                }
                if let Some(r2) = o.r_squared {
                    v.push(format!("R\u{b2} = {}", numfmt::full(r2)));
                }
                v
            }
            FitHover::Criteria => {
                let mut v = match fitting::criteria(o) {
                    Some((a, b)) => vec![
                        format!("AIC = n ln(\u{3c7}\u{b2}/n) + 2K = {}", numfmt::full(a)),
                        format!("BIC = n ln(\u{3c7}\u{b2}/n) + K ln n = {}", numfmt::full(b)),
                        "K counts the free parameters and the variance".into(),
                        "Lower is better, for fits of the same points".into(),
                    ],
                    None => vec!["Not defined for this fit".into()],
                };
                if let Some(line) = fitting::comparison(rec) {
                    v.extend(note_lines(&line, 300.0));
                }
                v
            }
            FitHover::Tip(_) | FitHover::Model(_) => Vec::new(),
            FitHover::Cell(i, j) => {
                let mut v = Vec::new();
                if let Some(c) = &o.correlation {
                    v.push(format!(
                        "Correlation of {} and {}: {}",
                        label(i),
                        label(j),
                        numfmt::full(c.get(i, j))
                    ));
                }
                if let Some(c) = &o.covariance {
                    v.push(format!("Covariance {}", numfmt::full(c.get(i, j))));
                }
                v
            }
        }
    }

    fn hovered_report(&self) -> Option<&FitRecord> {
        let Hover::Fit(_, at) = self.hover else {
            return None;
        };
        let views: Vec<(Rect, Option<usize>)> = {
            let center = self.chrome().center;
            let (panes, _) = self.ws.layout(center);
            panes
                .into_iter()
                .map(|(id, rect)| (rect, self.ws.panes[&id].current()))
                .collect()
        };
        let c = Point {
            x: at.x + at.width / 2.0,
            y: at.y + at.height / 2.0,
        };
        views
            .into_iter()
            .find(|(rect, _)| layout::contains(*rect, c))
            .and_then(|(_, t)| t)
            .and_then(|t| self.report_of(t))
            .map(|i| &self.fits.records[i])
    }

    /// The tooltip of the hovered fit number, under it (above when there is no room).
    pub fn draw_fit_tooltip(&self, p: &mut Painter<'_>) {
        let Hover::Fit(h, at) = self.hover else {
            return;
        };
        let lines = self.tooltip_lines(h);
        if lines.is_empty() {
            return;
        }
        let th = p.th;
        let w = lines
            .iter()
            .map(|l| p.width(&mono(l, 11.0, th.text)))
            .fold(0.0, f64::max)
            + 20.0;
        let hgt = lines.len() as f64 * 16.0 + 12.0;
        let (ww, wh) = (self.size.width, self.size.height);
        let x = (at.x + at.width - w).clamp(8.0, (ww - w - 8.0).max(8.0));
        let below = at.y + at.height + 6.0;
        let y = if below + hgt > wh - 30.0 {
            at.y - hgt - 6.0
        } else {
            below
        };
        let b = r(x, y, w, hgt);
        p.shadow(b);
        p.round(b, 6.0, Some(th.field), Some(th.line));
        for (i, l) in lines.iter().enumerate() {
            p.runs(
                b.x + 10.0,
                b.y + 14.0 + i as f64 * 16.0,
                vec![mono(l, 11.0, th.text)],
                HAlign::Left,
            );
        }
    }

    // -- the report pane ------------------------------------------------------------------------

    /// The fit report in pane `v`: the card's content in full, the correlation and covariance
    /// matrices and the confidence intervals. Scrolls when taller than the pane.
    pub fn draw_report(&mut self, p: &mut Painter<'_>, v: &PaneView, t: usize) {
        let Some(i) = self.report_of(t) else { return };
        let rec = self.fits.records[i].clone();
        let th = p.th;
        let b = v.parts.body;
        p.fill(b, th.panel);
        p.clip(b);
        let x = b.x + 22.0;
        let w = (b.width - 44.0).max(100.0);
        let scroll = self
            .report_scroll
            .get(&v.id)
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let mut y = b.y + 18.0 - scroll;
        self.report_hits.retain(|(hr, _)| {
            !layout::contains(
                b,
                Point {
                    x: hr.x + 1.0,
                    y: hr.y + 1.0,
                },
            )
        });

        // Title and badge, as the mockup.
        let title = format!("{} fit", rec.spec.model.name());
        p.text(x, y + 10.0, &title, 15.0, true, th.text, HAlign::Left);
        let badge = match &rec.result {
            Ok(o) => Some((o.badge(), o.warns())),
            Err(_) => Some(("Not fitted".to_string(), true)),
        };
        if let Some((text, warn)) = badge {
            let tw = p.text_width(&text, 11.0, true);
            let bb = r(x + w - tw - 16.0, y, tw + 16.0, 20.0);
            let (bg, fg) = if warn {
                (with_alpha(th.warn, 0.14), th.warn)
            } else {
                (th.ok_bg, th.ok_fg)
            };
            p.round(bb, 10.0, Some(bg), None);
            p.text(
                bb.x + bb.width / 2.0,
                bb.y + 10.0,
                &text,
                11.0,
                true,
                fg,
                HAlign::Center,
            );
        }
        y += 34.0;
        let src = format!(
            "{} vs {} \u{b7} {} \u{b7} {} \u{b7} {}",
            rec.source.y_name,
            rec.source.x_name,
            rec.source.book,
            rec.source.sheet,
            rec.range_text()
        );
        let run = p.fit_run(sans(&src, 12.0, false, th.muted), w);
        p.runs(x, y, vec![run], HAlign::Left);
        y += 18.0;
        let run = p.fit_run(mono(&rec.spec.model.formula(), 11.0, th.muted), w);
        p.runs(x, y, vec![run], HAlign::Left);
        y += 22.0;

        let o = match &rec.result {
            Err(e) => {
                for l in note_lines(&format!("{e}."), w) {
                    p.text(x, y, &l, 12.0, false, th.warn, HAlign::Left);
                    y += 17.0;
                }
                p.unclip();
                self.clamp_report_scroll(v.id, y + scroll - b.y, b.height);
                return;
            }
            Ok(o) => o.clone(),
        };
        let explain = o.status.explain(fitting::settings().max_iterations);
        let col = if o.status.warns() { th.warn } else { th.muted };
        for l in note_lines(&explain, w) {
            p.text(x, y, &l, 11.0, false, col, HAlign::Left);
            y += NOTE_LINE;
        }
        for reason in &o.poor {
            for l in note_lines(&format!("{reason}."), w) {
                p.text(x, y, &l, 11.0, false, th.warn, HAlign::Left);
                y += NOTE_LINE;
            }
        }
        y += 10.0;

        let names = rec.spec.model.params();
        let labels: Vec<String> = names
            .iter()
            .map(|(n, u)| param_label(n, *u, Some(&rec)))
            .collect();
        if !o.status.usable() {
            p.text(
                x,
                y,
                "Start values (the fit is not a result):",
                12.0,
                false,
                th.text,
                HAlign::Left,
            );
            y += 22.0;
            for (k, l) in labels.iter().enumerate() {
                p.runs(x, y, vec![mono(l, 12.0, th.muted)], HAlign::Left);
                p.runs(
                    x + 180.0,
                    y,
                    vec![mono(&numfmt::full(o.starts[k]), 12.0, th.text)],
                    HAlign::Right,
                );
                y += 20.0;
            }
            p.unclip();
            self.clamp_report_scroll(v.id, y + scroll - b.y, b.height);
            return;
        }

        // Parameter table: value, error, interval, t, p. Narrow panes drop t and p first.
        let wide = w >= 560.0;
        let cols: Vec<(&str, f64)> = if wide {
            vec![
                ("", 0.0),
                ("Value", 170.0),
                ("Std. error", 260.0),
                ("95 % interval", 440.0),
                ("t", 500.0),
                ("p", w.min(580.0)),
            ]
        } else {
            vec![
                ("", 0.0),
                ("Value", 150.0),
                ("Std. error", 230.0),
                ("95 % interval", w.min(400.0)),
            ]
        };
        for (head, cx) in cols.iter().skip(1) {
            p.text(x + cx, y, head, 11.0, false, th.muted, HAlign::Right);
        }
        y += 8.0;
        p.hline(x, x + cols.last().map_or(w, |c| c.1), y, th.line);
        y += 13.0;
        for (k, l) in labels.iter().enumerate() {
            let (val, err) = numfmt::with_error(o.params[k], o.std_errors[k]);
            let locked = o.fixed.get(k).copied().unwrap_or(false);
            let err = if locked {
                "locked".to_string()
            } else {
                err.unwrap_or_else(|| "none".into())
            };
            let ci = o.conf_int[k].map_or(String::new(), |(a, b)| {
                // The interval to the value's own last digit.
                let d = with_error_digits(o.params[k], o.std_errors[k]);
                format!("{} to {}", round_like(a, d), round_like(b, d))
            });
            let mut cells = vec![l.clone(), val, err, ci];
            if wide {
                cells.push(o.t_values[k].map_or(String::new(), |t| numfmt::sig(t, 3)));
                cells.push(o.p_values[k].map_or(String::new(), numfmt::p_value));
            }
            for (c, (s, (_, cx))) in cells.iter().zip(&cols).enumerate() {
                let col = if c == 0 || c == 2 { th.muted } else { th.text };
                if c == 0 {
                    p.runs(x, y, vec![mono(s, 12.0, col)], HAlign::Left);
                } else {
                    let run = p.fit_run(mono(s, 12.0, col), 170.0);
                    p.runs(x + cx, y, vec![run], HAlign::Right);
                }
            }
            self.report_hits
                .push((r(x, y - 10.0, cols[2].1 + 4.0, 20.0), FitHover::Param(k)));
            y += 20.0;
        }
        y += 6.0;
        let mut stats = Vec::new();
        if let Some(c) = o.reduced_chi2 {
            stats.push(format!("Reduced \u{3c7}\u{b2} {}", numfmt::chi2(c)));
        }
        if let Some(a) = o.adj_r_squared {
            stats.push(format!("Adj. R\u{b2} {}", numfmt::r_squared(a)));
        }
        if let Some(r2) = o.r_squared {
            stats.push(format!("R\u{b2} {}", numfmt::r_squared(r2)));
        }
        stats.push(plural(o.dof, "degree of freedom", "degrees of freedom"));
        if o.masked > 0 {
            stats.push(fitting::masked_note(o.masked));
        }
        for l in note_lines(&stats.join(" \u{b7} "), w) {
            p.text(x, y, &l, 12.0, false, th.text, HAlign::Left);
            y += 17.0;
        }
        for l in note_lines(&Viewer::conventions(&rec), w) {
            p.text(x, y, &l, 11.0, false, th.muted, HAlign::Left);
            y += NOTE_LINE;
        }
        if let Some(why) = &o.errors_absent {
            for l in note_lines(why, w) {
                p.text(x, y, &l, 11.0, false, th.muted, HAlign::Left);
                y += NOTE_LINE;
            }
        }
        y += 12.0;

        // Correlation and covariance.
        if let (Some(cor), Some(cov)) = (&o.correlation, &o.covariance) {
            let n = labels.len();
            let free: Vec<usize> = (0..n).filter(|&k| cor.get(k, k).is_finite()).collect();
            let cell_w = ((w - 70.0) / free.len().max(1) as f64).clamp(56.0, 86.0);
            for (caption, which) in [("CORRELATION", 0), ("COVARIANCE", 1)] {
                p.text(x, y, caption, 12.0, true, th.muted, HAlign::Left);
                y += 20.0;
                for (c, &j) in free.iter().enumerate() {
                    let run = p.fit_run(mono(&labels[j], 11.0, th.muted), cell_w - 6.0);
                    p.runs(
                        x + 70.0 + (c + 1) as f64 * cell_w - 6.0,
                        y,
                        vec![run],
                        HAlign::Right,
                    );
                }
                y += 18.0;
                for &i in &free {
                    let run = p.fit_run(mono(&labels[i], 11.0, th.muted), 64.0);
                    p.runs(x, y, vec![run], HAlign::Left);
                    for (c, &j) in free.iter().enumerate() {
                        let cell = r(x + 70.0 + c as f64 * cell_w, y - 9.0, cell_w - 2.0, 18.0);
                        let (s, col) = if which == 0 {
                            let v = cor.get(i, j);
                            if i != j {
                                p.fill(cell, with_alpha(th.accent, (v.abs() * 0.22).min(0.22)));
                            }
                            let strong = i != j && v.abs() >= 0.95;
                            (
                                numfmt::correlation(v),
                                if strong { th.warn } else { th.text },
                            )
                        } else {
                            (numfmt::sig(cov.get(i, j), 4), th.text)
                        };
                        let run = p.fit_run(mono(&s, 11.0, col), cell_w - 6.0);
                        p.runs(cell.x + cell_w - 6.0, y, vec![run], HAlign::Right);
                        self.report_hits.push((cell, FitHover::Cell(i, j)));
                    }
                    y += 20.0;
                }
                y += 10.0;
            }
            // Strongly correlated pairs, named.
            for (a, &i) in free.iter().enumerate() {
                for &j in &free[a + 1..] {
                    let v = cor.get(i, j);
                    if v.abs() >= 0.95 {
                        let s = format!(
                            "{} and {} correlate at {}: the data barely tell them apart.",
                            labels[i],
                            labels[j],
                            numfmt::correlation(v)
                        );
                        for l in note_lines(&s, w) {
                            p.text(x, y, &l, 11.0, false, th.warn, HAlign::Left);
                            y += NOTE_LINE;
                        }
                    }
                }
            }
        }
        p.unclip();
        self.clamp_report_scroll(v.id, y + scroll - b.y + 12.0, b.height);
    }

    fn clamp_report_scroll(&mut self, pane: PaneId, content: f64, view: f64) {
        let max = (content - view).max(0.0);
        self.note_max.insert(pane, max);
        let s = self.report_scroll.entry(pane).or_insert(0.0);
        *s = s.clamp(0.0, max);
    }
}

/// The decimal place `numfmt::with_error` rounds `v` to (as a count of decimals, may be
/// negative), or `None` without an error.
fn with_error_digits(v: f64, se: Option<f64>) -> Option<usize> {
    let (s, e) = numfmt::with_error(v, se);
    e?;
    Some(s.split_once('.').map_or(0, |(_, f)| f.len()))
}

/// `v` with `d` decimals, or eight significant digits without.
fn round_like(v: f64, d: Option<usize>) -> String {
    match d {
        Some(d) if v.abs() < 1e7 && d <= 12 => {
            let s = format!("{v:.d$}");
            if s.starts_with('-') && s.chars().all(|c| matches!(c, '-' | '0' | '.')) {
                s[1..].to_string()
            } else {
                s
            }
        }
        _ => numfmt::sig(v, 8),
    }
}

/// Caption and title, as the inspector's other sections start.
fn heading(p: &mut Painter<'_>, x: f64, y: &mut f64, caption: &str, title: &str) {
    let th = p.th;
    p.text(x, *y + 6.0, caption, 11.0, true, th.muted, HAlign::Left);
    let run = p.fit_run(sans(title, 15.0, true, th.text), 190.0);
    p.runs(x, *y + 25.0, vec![run], HAlign::Left);
    *y += layout::HEADING_H;
}

fn kv(p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64, k: &str, v: &str) {
    let th = p.th;
    let kw = 92.0;
    p.text(x, *y + 8.0, k, 12.0, false, th.muted, HAlign::Left);
    let vr = p.fit_run(sans(v, 12.0, false, th.text), w - kw);
    p.runs(x + kw, *y + 8.0, vec![vr], HAlign::Left);
    *y += 21.0;
}

/// A padlock centred on `c`: closed and filled when locked, open and outlined when not.
/// A field holding an optional number; `hint` where it is empty.
fn small_field(p: &mut Painter<'_>, b: Rect, v: Option<f64>, hint: &str) {
    let th = p.th;
    p.round(b, 5.0, Some(th.field), Some(th.line));
    let (text, col) = match v {
        Some(v) => (numfmt::value(v), th.text),
        None => (hint.to_string(), with_alpha(th.muted, 0.7)),
    };
    let run = p.fit_run(mono(&text, 11.0, col), b.width - 10.0);
    p.runs(b.x + 5.0, b.y + b.height / 2.0, vec![run], HAlign::Left);
}

/// A small button that is on or off; faded when it cannot be used.
fn pill(p: &mut Painter<'_>, b: Rect, label: &str, on: bool, enabled: bool) {
    let th = p.th;
    if on {
        p.round(b, 8.0, Some(th.selected), Some(th.focus));
    } else {
        crate::inspector::capsule(p, b, false);
    }
    let fg = if on {
        th.selected_text
    } else if enabled {
        th.text
    } else {
        with_alpha(th.muted, 0.6)
    };
    let run = p.fit_run(sans(label, 11.0, on, fg), b.width - 6.0);
    p.runs(
        b.x + b.width / 2.0,
        b.y + b.height / 2.0,
        vec![run],
        HAlign::Center,
    );
}

fn lock_glyph(p: &mut Painter<'_>, c: Point, locked: bool, col: Color) {
    let body = r(c.x - 4.5, c.y - 1.0, 9.0, 7.0);
    let lift = if locked { 0.0 } else { 2.0 };
    let (l, rr) = (c.x - 2.8, c.x + 2.8);
    let top = c.y - 5.5 - lift;
    let k = 2.8 * 0.552_284_749_8;
    let pt = |x: f64, y: f64| Point { x, y };
    let shackle = vec![
        PathCommand::MoveTo(pt(l, c.y - 1.0 - if locked { 0.0 } else { lift + 1.0 })),
        PathCommand::LineTo(pt(l, top + 2.8)),
        PathCommand::CubicTo(pt(l, top + 2.8 - k), pt(c.x - k, top), pt(c.x, top)),
        PathCommand::CubicTo(pt(c.x + k, top), pt(rr, top + 2.8 - k), pt(rr, top + 2.8)),
        PathCommand::LineTo(pt(rr, c.y - 1.0)),
    ];
    p.path(shackle, None, Some(stroke(col, 1.3)));
    if locked {
        p.round(body, 1.5, Some(col), None);
    } else {
        p.path(
            paint::round_path(inset(body, 0.6), 1.2),
            None,
            Some(stroke(col, 1.2)),
        );
    }
}
