//! Plot from the sheet: selected columns, Plot (the Plot menu, the grid's context menu, Cmd-P)
//! and a strip of plot types over the work area, each drawing a live preview of the real data;
//! Return or Create makes the graph as one undoable step, Esc cancels. The new graph joins the
//! folder on show and opens in a pane right of the focused one.
//!
//! Graphs made here are kept in a companion file beside the project until the `.opju` writer
//! can add windows (`graphstore.rs`, `docs/companion-graphs.md`); the tree marks them. The
//! roles, defaults and the step itself are pure and tested in `newgraph.rs`.

use crate::edit::Command;
use crate::graphstore::{self, Stored, Unusable};
use crate::interact::ProjectAxes;
use crate::layout;
use crate::newgraph::{self, GraphChange, KINDS, Plan, XRole};
use crate::paint::{self, Painter, inset, sans, stroke};
use crate::platform::{Cursor, Event, Modifiers, MouseButton, Redraw};
use crate::rows::{self, Kind, Row};
use crate::selection::Selection;
use crate::split::{Edge, Workspace};
use crate::view::{Drag, Hover, Viewer};
use exodus_model::{Designation, Folder, Graph, Heat, PlotKind, Window, Xyz};
use exodus_plot::{ProjectData, layout_with_warnings};
use exodus_scene::{Color, HAlign, PathCommand, Point, Rect, Scene, TextMetrics};
use std::collections::HashMap;
use std::path::PathBuf;

const KEY_P: u16 = 35;
/// Tree rows that an undo took away, as history still names them: `PARK + k` is the row at
/// `NewGraphs::parked[k]`, until a redo brings it back.
const PARK: usize = usize::MAX / 2;

/// The entry after `now` in `all`, round to the first.
fn next<T: Copy + PartialEq>(all: &[T], now: T) -> T {
    let i = all.iter().position(|&v| v == now);
    all[i.map_or(0, |i| (i + 1) % all.len())]
}

/// Whether a graph draws a heatmap, which Save keeps beside the file.
fn is_mapped(g: &Graph) -> bool {
    let plots = g.layers.iter().flat_map(|l| &l.plots);
    plots.into_iter().any(|p| p.kind == PlotKind::ColorMap)
}

/// The plot strip while it is open.
pub struct Strip {
    focus: Option<StripTarget>,
    hover: Option<StripTarget>,
    read: crate::sheets::Reading,
    pub book_row: usize,
    pub book: String,
    pub book_id: exodus_model::WindowId,
    pub sheet_name: String,
    pub plan: Plan,
    pub kind: PlotKind,
    /// The curves of another size than the first go on a second Y axis.
    pub second_y: bool,
    /// The graph as it would be made, laid out for the preview.
    pub graph: Graph,
    pub scene: Result<Scene, String>,
    /// What is plotted, in words: `B ± C, D against A`.
    pub summary: String,
    /// The selected columns.
    cols: std::ops::Range<usize>,
    /// The strip is over a matrix sheet, not over worksheet columns.
    matrix: bool,
    /// The choices of the heatmap type.
    pub heat: Heat,
    /// What the heatmap says about its grid.
    heat_notes: Vec<String>,
    /// What a heatmap of the selection plots, in words.
    heat_summary: Option<String>,
}

impl Strip {
    fn shown_summary(&self) -> &str {
        match &self.heat_summary {
            Some(h) if self.kind == PlotKind::ColorMap => h,
            _ => &self.summary,
        }
    }
}

/// Graphs made in exodus: the strip, which graphs the Origin file does not hold, and the
/// companion file they are kept in.
#[derive(Default)]
pub struct NewGraphs {
    pub strip: Option<Strip>,
    /// The sheet that makes a figure of panels (`panelview.rs`).
    pub figure: Option<crate::panelview::FigureStrip>,
    /// Graphs chosen in the sidebar for combining into one figure.
    pub marked: Vec<exodus_model::WindowId>,
    /// Names of the graphs made in Exodus, in the order they were made.
    pub created: Vec<String>,
    /// Names of those a save has written into the file since.
    pub in_file: std::collections::BTreeSet<String>,
    /// The companion file; `None` keeps them for the session only (offscreen renders).
    pub path: Option<PathBuf>,
    /// The companion text last read or written.
    pub saved: String,
    /// Why the companion file is left alone: it could not be read, so it is never replaced.
    pub frozen: Option<String>,
    /// The last write (or removal) of the companion file failed: the graphs made here are not
    /// on disk as they are, the window counts as edited and closing asks.
    pub failed: bool,
    /// Tree paths of graphs an undo took away (see [`PARK`]).
    pub parked: Vec<Vec<usize>>,
    /// The type picked last, for the next strip.
    pub last_kind: Option<PlotKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StripTarget {
    Kind(usize),
    /// A choice of the heatmap type: draw (0), colours (1), grid (2).
    Choice(usize),
    /// Curves of very different size go on a second Y axis.
    SecondY,
    /// The curves become panels: the figure sheet takes over.
    Panels,
    Cancel,
    Create,
}
impl StripRects {
    fn hit(&self, p: Point) -> Option<StripTarget> {
        if self.second_y.is_some_and(|b| layout::contains(b, p)) {
            Some(StripTarget::SecondY)
        } else if self.panels.is_some_and(|b| layout::contains(b, p)) {
            Some(StripTarget::Panels)
        } else if layout::contains(self.create, p) {
            Some(StripTarget::Create)
        } else if layout::contains(self.cancel, p) {
            Some(StripTarget::Cancel)
        } else if layout::contains(self.clip, p) {
            self.chips
                .iter()
                .position(|b| layout::contains(*b, p))
                .map(StripTarget::Kind)
                .or_else(|| {
                    self.choices
                        .iter()
                        .position(|b| layout::contains(*b, p))
                        .map(StripTarget::Choice)
                })
        } else {
            None
        }
    }
}
pub(crate) struct StripRects {
    clip: Rect,
    max: f64,
    offset: f64,
    notes_y: f64,
    lines: Vec<String>,
    storage: Vec<String>,
    pub(crate) panel: Rect,
    pub(crate) chips: Vec<Rect>,
    /// Draw, colours and grid of the heatmap type; empty for the other types.
    pub(crate) choices: Vec<Rect>,
    pub(crate) preview: Rect,
    pub(crate) create: Rect,
    pub(crate) cancel: Rect,
    /// Both offered for two or more curves.
    pub(crate) second_y: Option<Rect>,
    pub(crate) panels: Option<Rect>,
}

/// Whether the first `rows` cells hold a number (stops at the first one).
fn has_number(data: &exodus_model::ColumnData, rows: usize) -> bool {
    use exodus_model::{Cell, ColumnData, is_missing};
    let num = |x: f64| !(is_missing(x) || x.is_nan());
    match data {
        ColumnData::Numeric(v) => v.iter().take(rows).any(|&x| num(x)),
        ColumnData::Mixed(v) => v
            .iter()
            .take(rows)
            .any(|c| matches!(c, Cell::Number(x) if num(*x))),
        ColumnData::Text(_) => false,
    }
}

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

/// The curves of a plan in words: `B ± C, D against A (X)`.
fn summary(cols: &[exodus_model::Column], plan: &Plan) -> String {
    let name = |c: usize| cols[c].name.clone();
    let xs: Vec<String> = plan
        .curves
        .iter()
        .map(|c| match c.x {
            XRole::Column(x) => name(x),
            XRole::Categories(x) => format!("{} (names)", name(x)),
            XRole::Index => "row numbers".to_string(),
        })
        .collect();
    let ys: Vec<String> = plan
        .curves
        .iter()
        .map(|c| match c.y_error {
            Some(e) => format!("{} \u{b1} {}", name(c.y), name(e)),
            None => name(c.y),
        })
        .collect();
    if xs.iter().all(|x| *x == xs[0]) {
        format!("{} against {}", ys.join(", "), xs[0])
    } else {
        ys.iter()
            .zip(&xs)
            .map(|(y, x)| format!("{y} against {x}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn find_graph<'a>(f: &'a Folder, name: &str, path: &mut Vec<usize>) -> Option<&'a Graph> {
    for w in &f.windows {
        if let Window::Graph(g) = w
            && g.name == name
        {
            return Some(g);
        }
    }
    for (i, s) in f.folders.iter().enumerate() {
        path.push(i);
        if let Some(g) = find_graph(s, name, path) {
            return Some(g);
        }
        path.pop();
    }
    None
}

fn names_lower(f: &Folder, out: &mut Vec<String>) {
    for w in &f.windows {
        let n = match w {
            Window::Workbook(b) => &b.name,
            Window::Matrix(m) => &m.name,
            Window::Graph(g) => &g.name,
            Window::Note(n) => &n.name,
        };
        out.push(n.to_ascii_lowercase());
    }
    for s in &f.folders {
        names_lower(s, out);
    }
}

/// Gives every tab of `ws` its new tree row; a tab whose window is gone closes.
fn remap_ws(ws: &mut Workspace, map: &dyn Fn(usize) -> Option<usize>) {
    let gone: Vec<usize> = ws
        .panes
        .values()
        .flat_map(|p| p.tabs.iter().copied())
        .filter(|&t| map(t).is_none())
        .collect();
    for t in gone {
        ws.forget(t);
    }
    for p in ws.panes.values_mut() {
        for t in &mut p.tabs {
            *t = map(*t).unwrap_or(*t);
        }
    }
}

fn remap_keys<K: Copy + Eq + std::hash::Hash, V>(
    m: &mut HashMap<K, V>,
    f: &dyn Fn(K) -> Option<K>,
) {
    let old = std::mem::take(m);
    m.extend(old.into_iter().filter_map(|(k, v)| Some((f(k)?, v))));
}

impl Viewer {
    // -- opening the strip ----------------------------------------------------------------

    /// Whether Plot has columns to work on: cells, columns or rows of a worksheet selected.
    pub fn can_plot(&self) -> bool {
        matches!(self.sel, Selection::Cells { .. }) || self.matrix_in_focus().is_some()
    }

    /// The tree row of the matrix window in focus.
    fn matrix_in_focus(&self) -> Option<usize> {
        let row = self.ws.focused().current()?;
        matches!(self.window(row), Some(Window::Matrix(_))).then_some(row)
    }

    /// Opens the strip over the matrix sheet on show.
    fn begin_matrix_plot(&mut self, row: usize) {
        let Some(Window::Matrix(m)) = self.window(row) else {
            return;
        };
        let sheet = self.sheet_for(row).min(m.sheets.len().saturating_sub(1));
        let Some(sheet_name) = m.sheets.get(sheet).map(|s| s.name.clone()) else {
            self.sheet_warning = Some("Plot: the matrix has no sheet".into());
            return;
        };
        let (book, book_id) = (m.name.clone(), m.id);
        self.open_strip(Strip {
            focus: None,
            hover: None,
            read: Default::default(),
            book_row: row,
            book,
            book_id,
            sheet_name,
            plan: Plan {
                curves: Vec::new(),
                notes: Vec::new(),
            },
            kind: PlotKind::ColorMap,
            graph: Graph::default(),
            scene: Err(String::new()),
            summary: "matrix values".into(),
            cols: 0..0,
            matrix: true,
            second_y: false,
            heat: Heat::default(),
            heat_notes: Vec::new(),
            heat_summary: None,
        });
    }

    fn open_strip(&mut self, strip: Strip) {
        self.strip_cache.clear();
        self.strip_shown = None;
        self.newgraph.strip = Some(strip);
        self.strip_relayout();
    }

    /// Opens the plot strip over the selected columns, or says in the status bar why not.
    pub fn begin_plot(&mut self) {
        self.context_menu = None;
        if self.cell_edit.is_some() {
            self.commit_or_drop();
        }
        if let Some(row) = self.matrix_in_focus() {
            return self.begin_matrix_plot(row);
        }
        let Some((book_row, sheet, sel)) = self.cells_sel() else {
            self.sheet_warning =
                Some("Plot: select worksheet columns first (click a column header)".into());
            return;
        };
        let ext = self.extent(book_row, sheet);
        let cols = sel.block(ext.rows, ext.cols).cols;
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let xyz = crate::heatgraph::xyz_columns(&ws.columns, cols.clone());
        let marked_z = cols.clone().any(|c| {
            ws.columns
                .get(c)
                .is_some_and(|c| c.designation == Designation::Z)
        });
        let mut plan = match newgraph::plan(&ws.columns, cols.clone()) {
            Ok(p) => p,
            Err(_) if xyz.is_ok() => Plan {
                curves: Vec::new(),
                notes: Vec::new(),
            },
            Err(e) => {
                self.sheet_warning = Some(format!("Plot: {e}"));
                return;
            }
        };
        // A Y column without one number plots nothing: say so rather than show an empty page.
        for c in &plan.curves {
            let Some(col) = ws.columns.get(c.y) else {
                continue;
            };
            if !has_number(&col.data, ext.rows) {
                plan.notes.push(format!(
                    "{} has no numbers (all cells are empty), so its plot is empty",
                    col.name
                ));
            }
        }
        let summary = summary(&ws.columns, &plan);
        let heat_summary = xyz.as_ref().ok().map(|&[x, y, z]| {
            let name = |c: usize| ws.columns[c].name.clone();
            format!("{} over {} and {}", name(z), name(x), name(y))
        });
        let sheet_name = ws.name.clone();
        let (book, book_id) = (self.book_name(book_row), self.window_id(book_row));
        let kind = match self.newgraph.last_kind {
            _ if xyz.is_ok() && (marked_z || plan.curves.is_empty()) => PlotKind::ColorMap,
            Some(PlotKind::ColorMap) | None => PlotKind::Line,
            Some(k) => k,
        };
        self.open_strip(Strip {
            focus: None,
            hover: None,
            read: Default::default(),
            book_row,
            book,
            book_id,
            sheet_name,
            plan,
            kind,
            second_y: false,
            graph: Graph::default(),
            scene: Err(String::new()),
            summary,
            cols,
            matrix: false,
            heat: Heat::default(),
            heat_notes: Vec::new(),
            heat_summary,
        });
    }

    /// Plot from the selected columns as type `kind` in one go: the strip's steps (open, pick
    /// the type, Create) without waiting for the person to press them. A refusal stays in the
    /// status bar, or the strip stays open with the reason when the page cannot be drawn.
    pub fn plot_as(&mut self, kind: PlotKind) {
        self.begin_plot();
        if self.newgraph.strip.is_none() {
            return;
        }
        self.pick_kind(kind);
        self.create_graph();
    }

    /// Builds the strip's graph for its type and lays it out with the real data.
    fn strip_relayout(&mut self) {
        let Some(s) = self.newgraph.strip.as_ref() else {
            return;
        };
        // A type laid out before in this session (the selection and the data cannot change
        // under an open strip) comes back as it was, moved rather than copied: paging through
        // the types costs a layout only the first time.
        let kind = s.kind;
        if let Some(old) = self.strip_shown.filter(|&o| o != kind)
            && let Some(s) = self.newgraph.strip.as_mut()
        {
            let g = std::mem::take(&mut s.graph);
            let sc = std::mem::replace(&mut s.scene, Err(String::new()));
            self.strip_cache.push((old, g, sc));
        }
        self.strip_shown = Some(kind);
        if let Some(i) = self.strip_cache.iter().position(|(k, _, _)| *k == kind) {
            let (_, graph, scene) = self.strip_cache.swap_remove(i);
            if let Some(s) = self.newgraph.strip.as_mut() {
                s.graph = graph;
                s.scene = scene;
            }
            return;
        }
        let Some(s) = self.newgraph.strip.as_ref() else {
            return;
        };
        if s.kind == PlotKind::ColorMap || s.matrix || s.plan.curves.is_empty() {
            return self.strip_layout_other();
        }
        let Some(ws) = self.worksheet(
            s.book_row,
            match self.window(s.book_row) {
                Some(w) => crate::table::sheet_index(w, &s.sheet_name),
                None => 0,
            },
        ) else {
            self.newgraph.strip = None;
            return;
        };
        let src = newgraph::Source {
            book: &s.book,
            book_id: s.book_id,
            sheet: &s.sheet_name,
            columns: &ws.columns,
        };
        let name = newgraph::unique_name(&self.project);
        let mut graph = newgraph::build(&src, &s.plan, s.kind, &name);
        if s.second_y {
            graph = crate::panels::split_y(&self.project, graph, &self.metrics);
        }
        // A legend that would be cut at the page's edge moves or is set smaller first.
        for li in 0..graph.layers.len() {
            crate::figfit::place_legend(&self.project, &mut graph, li, &self.metrics, true);
        }
        graph.id = self.project.next_window_id();
        let data = ProjectData::from_project(&self.project);
        let scene = layout_with_warnings(&graph, &data, &self.metrics)
            .map(|l| l.scene)
            .map_err(|e| e.to_string());
        if let Some(s) = self.newgraph.strip.as_mut() {
            s.graph = graph;
            s.scene = scene;
        }
    }

    /// Lays out what `newgraph::build` does not: a heatmap, or the reason a type cannot be
    /// made from what is selected.
    fn strip_layout_other(&mut self) {
        let Some(s) = self.newgraph.strip.as_ref() else {
            return;
        };
        let name = newgraph::unique_name(&self.project);
        let made = if s.kind != PlotKind::ColorMap {
            Err(if s.matrix {
                "A matrix plots as a heatmap or a contour graph.".to_string()
            } else {
                "No Y column among the selected for this type.".to_string()
            })
        } else {
            self.strip_heatmap(s, &name)
        };
        let (graph, scene, notes) = match made {
            Ok((mut graph, notes)) => {
                graph.id = self.project.next_window_id();
                let data = ProjectData::from_project(&self.project);
                let scene = layout_with_warnings(&graph, &data, &self.metrics)
                    .map(|l| l.scene)
                    .map_err(|e| e.to_string());
                (graph, scene, notes)
            }
            Err(e) => (Graph::default(), Err(e), Vec::new()),
        };
        if let Some(s) = self.newgraph.strip.as_mut() {
            s.graph = graph;
            s.scene = scene;
            s.heat_notes = notes;
        }
    }

    fn strip_heatmap(&self, s: &Strip, name: &str) -> Result<(Graph, Vec<String>), String> {
        use crate::heatgraph::{From, build, xyz_columns};
        let data = ProjectData::from_project(&self.project);
        if s.matrix {
            let title = match self.window(s.book_row) {
                Some(Window::Matrix(m)) if !m.label.trim().is_empty() => m.label.clone(),
                _ => s.book.clone(),
            };
            let from = From::Matrix {
                book: &s.book,
                book_id: s.book_id,
                sheet: &s.sheet_name,
                title,
            };
            return build(&data, &from, &s.heat, name);
        }
        let sheet = self
            .window(s.book_row)
            .map_or(0, |w| crate::table::sheet_index(w, &s.sheet_name));
        let ws = self
            .worksheet(s.book_row, sheet)
            .ok_or("the worksheet is gone")?;
        let cols = xyz_columns(&ws.columns, s.cols.clone())?;
        let src = newgraph::Source {
            book: &s.book,
            book_id: s.book_id,
            sheet: &s.sheet_name,
            columns: &ws.columns,
        };
        build(&data, &From::Columns(src, cols), &s.heat, name)
    }

    /// The next choice of draw (0), colours (1) or grid (2), and the preview again.
    fn strip_choose(&mut self, which: usize) {
        let Some(s) = self.newgraph.strip.as_mut() else {
            return;
        };
        match which {
            0 => s.heat.draw = next(&crate::heatview::DRAWS, s.heat.draw),
            1 => s.heat.scheme = next(&crate::heatview::SCHEMES, s.heat.scheme),
            _ if !s.matrix => {
                let size = s.heat.xyz.as_ref().and_then(|z| z.size);
                let size = next(&crate::heatview::GRIDS, size);
                s.heat.xyz = Some(Xyz {
                    size,
                    ..Xyz::default()
                });
            }
            _ => return,
        }
        s.graph = Graph::default();
        self.strip_cache.retain(|c| c.0 != PlotKind::ColorMap);
        self.strip_shown = None;
        self.strip_relayout();
    }

    fn pick_kind(&mut self, k: PlotKind) {
        if let Some(s) = self.newgraph.strip.as_mut()
            && s.kind != k
        {
            s.kind = k;
            self.strip_relayout();
        }
    }

    fn toggle_second_y(&mut self) {
        if let Some(s) = self.newgraph.strip.as_mut() {
            s.second_y = !s.second_y;
            self.strip_cache.clear();
            self.strip_shown = None;
            self.strip_relayout();
        }
    }

    /// One panel per column: the strip's curves, each in its own panel.
    fn panels_from_strip(&mut self) {
        let Some(s) = self.newgraph.strip.as_ref() else {
            return;
        };
        let layer = match s.graph.layers.as_slice() {
            [one] => one.clone(),
            many => {
                let mut one = many[0].clone();
                one.plots = many.iter().flat_map(|l| l.plots.clone()).collect();
                one
            }
        };
        let cells = crate::panels::panels_of(&self.project, &layer);
        let from = format!("{}, {}", s.sheet_name, s.summary);
        self.begin_figure(cells, crate::panels::Arrange::default(), from);
    }

    fn step_kind(&mut self, d: isize) {
        let Some(s) = self.newgraph.strip.as_ref() else {
            return;
        };
        let i = KINDS.iter().position(|&k| k == s.kind).unwrap_or(0) as isize;
        let n = KINDS.len() as isize;
        self.pick_kind(KINDS[(i + d).rem_euclid(n) as usize]);
    }

    /// Keys: Cmd-P opens the strip; while it is open it takes every key (Esc cancels, Return
    /// creates, arrows and 1 to 6 pick a type).
    pub fn strip_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if self.newgraph.strip.is_none() {
            if key == KEY_P && mods.cmd && !mods.shift && !mods.alt && !mods.ctrl {
                self.begin_plot();
                return true;
            }
            return false;
        }
        use StripTarget::*;
        let s = self.newgraph.strip.as_mut().expect("open strip");
        let kind = Kind(KINDS.iter().position(|&k| k == s.kind).unwrap_or(0));
        match key {
            crate::textedit::KEY_TAB => {
                let next = match (mods.shift, s.focus) {
                    (false, None) | (true, Some(Cancel)) | (false, Some(Create)) => kind,
                    (true, Some(Create)) | (false, Some(Kind(_) | Choice(_))) => Cancel,
                    _ => Create,
                };
                if matches!(next, Kind(_)) {
                    s.read.offset = 0.;
                }
                s.focus = Some(next);
            }
            crate::textedit::KEY_ESC => self.cancel_strip(),
            crate::textedit::KEY_RETURN | crate::textedit::KEY_ENTER | 49 => {
                if s.focus == Some(Cancel) {
                    self.cancel_strip()
                } else if let Some(Choice(i)) = s.focus {
                    self.strip_choose(i)
                } else {
                    self.create_graph()
                }
            }
            crate::textedit::KEY_LEFT | crate::textedit::KEY_RIGHT => {
                s.focus = None;
                s.read.offset = 0.;
                self.step_kind(if key == crate::textedit::KEY_LEFT {
                    -1
                } else {
                    1
                })
            }
            _ if !mods.cmd && s.kind == PlotKind::ColorMap && matches!(text, "d" | "c" | "g") => {
                let which = ["d", "c", "g"].iter().position(|&k| k == text);
                self.strip_choose(which.unwrap_or(0));
            }
            _ if !mods.cmd => {
                if let Some(k) = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|d| d.checked_sub(1))
                    .and_then(|d| KINDS.get(d))
                {
                    self.pick_kind(*k);
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn strip_rects(&self) -> Option<StripRects> {
        let s = self.newgraph.strip.as_ref()?;
        let w = (self.size.width - 24.).clamp(242., 848.);
        let h = (self.size.height - 24.).clamp(200., 718.);
        let panel = r(
            (self.size.width - w) / 2.,
            (self.size.height - h) / 2.,
            w,
            h,
        );
        let narrow = w < 675.;
        let pad = if narrow { 16. } else { 24. };
        let left = panel.x + pad;
        let width = w - 2. * pad;
        let clip = r(panel.x + 4., panel.y + 64., w - 8., h - 129.);
        let per = if narrow { 4 } else { 7 };
        let cw = (width - 6. * (per - 1) as f64) / per as f64;
        let ch = if h < 460. { 38. } else { 56. };
        let columns = KINDS.len().div_ceil(per);
        let mut y = clip.y + 12.;
        let mut chips: Vec<_> = (0..KINDS.len())
            .map(|i| {
                r(
                    left + (i % per) as f64 * (cw + 6.),
                    y + (i / per) as f64 * (ch + 6.),
                    cw,
                    ch,
                )
            })
            .collect();
        y += columns as f64 * (ch + 6.) + 7.;
        let mut choices = Vec::new();
        if s.kind == PlotKind::ColorMap {
            let n = if s.matrix { 2 } else { 3 };
            let cw = (width - 6. * (n - 1) as f64) / n as f64;
            choices = (0..n)
                .map(|i| r(left + i as f64 * (cw + 6.), y, cw, 28.))
                .collect();
            y += 36.;
        }
        let notes = self.strip_notes(s);
        let mut lines = Vec::new();
        for n in notes.iter().take(24) {
            lines.extend(paint::wrap_width(n, width, &|txt| {
                self.ui.width(&sans(txt, 12., false, Color::BLACK))
            }));
        }
        if notes.len() > 24 {
            lines.push(format!("{} more messages", notes.len() - 24));
        }
        let notes_y = y;
        if !lines.is_empty() {
            y += lines.len() as f64 * 17. + 8.;
        }
        let info = if s.kind == PlotKind::ColorMap {
            "The Origin file cannot take a new heatmap yet: Save keeps it in a file beside \
             the project, not in the project file."
        } else if self.save.example && !crate::platform::WEB {
            "Save a copy of the example to keep new graphs."
        } else if self.newgraph.frozen.is_some() || self.newgraph.path.is_none() {
            "The new graph stays in this session. Export it to keep a figure."
        } else {
            "Save writes a new graph into the project file."
        };
        let storage = paint::wrap_width(info, width, &|txt| {
            self.ui.width(&sans(txt, 12., false, Color::BLACK))
        });
        let info_h = storage.len() as f64 * 17. + 15.;
        let min = if h < 510. { 102. } else { 170. };
        let ph = (clip.y + clip.height - y - info_h).max(min);
        let max = (y + ph + info_h - clip.y - clip.height).max(0.);
        let offset = s.read.offset.clamp(0., max);
        for b in chips.iter_mut().chain(&mut choices) {
            b.y -= offset;
        }
        let preview = r(left, y - offset, width, ph);
        let by = panel.y + panel.height - 51.;
        let bw = (width - 89.).min(156.);
        let create = r(left + width - bw, by, bw, 36.);
        let cancel = r(create.x - 88., by, 78., 36.);
        let curves = s.plan.curves.len() > 1;
        let second_y = curves
            .then(|| r(left, by, 150., 36.))
            .filter(|b| b.x + b.width < cancel.x - 6.);
        let panels = second_y
            .map(|b| r(b.x + b.width + 8., by, 150., 36.))
            .filter(|b| b.x + b.width < cancel.x - 6.);
        Some(StripRects {
            second_y,
            panels,
            panel,
            chips,
            choices,
            preview,
            create,
            cancel,
            clip,
            max,
            offset,
            storage,
            lines,
            notes_y: notes_y - offset,
        })
    }

    fn strip_notes(&self, s: &Strip) -> Vec<String> {
        if s.kind == PlotKind::ColorMap {
            return s.heat_notes.clone();
        }
        let mut v = s.plan.notes.clone();
        if !s.second_y
            && s.graph
                .layers
                .first()
                .is_some_and(|l| crate::panels::ranges_differ(&self.project, &l.plots))
        {
            v.push(
                "The columns have very different ranges. \"Second Y axis\" gives the odd ones their own."
                    .into(),
            );
        }
        v.extend(newgraph::kind_notes(&s.plan, s.kind));
        v
    }

    pub fn describe_strip(&self) -> String {
        let Some(s) = self.newgraph.strip.as_ref() else {
            return String::new();
        };
        match s.focus {
            Some(StripTarget::Cancel) => "Cancel new graph".into(),
            Some(StripTarget::Create) => format!("Create {}", s.graph.name),
            _ => format!(
                "New graph. {}. {}. {}. {}. Use left and right to change the plot type.",
                s.book,
                s.sheet_name,
                s.shown_summary(),
                newgraph::kind_title(s.kind)
            ),
        }
    }

    /// Keep a preview over the same, unmodified selection until it closes.
    pub fn strip_event(&mut self, event: &Event) -> Option<Redraw> {
        if self.newgraph.figure.is_some() {
            return self.figure_event(event);
        }
        self.newgraph.strip.as_ref()?;
        match event {
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let g = self.strip_rects()?;
                match g.hit(*pos) {
                    Some(StripTarget::Kind(i)) => self.pick_kind(KINDS[i]),
                    Some(StripTarget::Choice(i)) => self.strip_choose(i),
                    Some(StripTarget::Create) => self.create_graph(),
                    Some(StripTarget::SecondY) => self.toggle_second_y(),
                    Some(StripTarget::Panels) => self.panels_from_strip(),
                    a if a == Some(StripTarget::Cancel) || !layout::contains(g.panel, *pos) => {
                        self.cancel_strip()
                    }
                    _ => {}
                }
            }
            Event::MouseMove { pos, .. } => {
                let hit = self.strip_rects()?.hit(*pos);
                self.cursor = if hit.is_some() {
                    Cursor::PointingHand
                } else {
                    Cursor::Arrow
                };
                let strip = self.newgraph.strip.as_mut()?;
                if hit == strip.hover {
                    return Some(Redraw::No);
                }
                strip.hover = hit
            }
            Event::Scroll { .. }
            | Event::KeyDown {
                key: 115 | 116 | 119 | 121 | 125 | 126,
                ..
            } => {
                let g = self.strip_rects()?;
                let s = self.newgraph.strip.as_mut()?;
                s.read.max = g.max;
                s.read.offset = g.offset;
                s.read.scroll(event);
                s.hover = None
            }
            Event::KeyDown {
                text, key, mods, ..
            } => {
                self.strip_key(text, *key, *mods);
                self.persist_layout()
            }
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => return None,
            _ => return Some(Redraw::No),
        }
        Some(Redraw::Yes)
    }

    fn cancel_strip(&mut self) {
        self.newgraph.strip = None;
        self.flash = Some("Plot cancelled".into());
    }

    // -- making the graph -------------------------------------------------------------------

    /// Makes the strip's graph: one undoable step that adds it to the folder on show (the root
    /// when that is the fits' folder, whose steps restore it whole).
    pub fn create_graph(&mut self) {
        let Some(s) = self.newgraph.strip.take() else {
            return;
        };
        if s.scene.is_err() {
            self.newgraph.strip = Some(s);
            return;
        }
        let plots: usize = s.graph.layers.iter().map(|l| l.plots.len()).sum();
        let what = format!(
            "{} from {}",
            crate::draw::plural(plots, "plot", "plots"),
            crate::view::shown_name(&self.project, s.book_id, &s.book)
        );
        self.newgraph.last_kind = Some(s.kind);
        self.add_new_graph(s.graph, &what);
    }

    /// Adds `graph`, made of `what`, to the folder on show as one undoable step.
    pub(crate) fn add_new_graph(&mut self, graph: Graph, what: &str) {
        let mut folder = self.folder.clone();
        if let Some(i) = self.fits.folder
            && folder.first() == Some(&i)
        {
            folder.clear();
        }
        let mut f = &self.project.root;
        for &i in &folder {
            match f.folders.get(i) {
                Some(x) => f = x,
                None => return,
            }
        }
        let name = graph.name.clone();
        let heat = graph
            .layers
            .iter()
            .any(|l| l.plots.iter().any(|p| p.heat.is_some()));
        let change = GraphChange {
            folder,
            index: f.windows.len(),
            books: Vec::new(),
            graphs: vec![graph],
            matrices: Vec::new(),
            rescale: None,
        };
        let cmd = Command {
            tree: None,
            label: format!("New {name}"),
            changes: Vec::new(),
            fit: None,
            sheet: None,
            graph: Some(Box::new(change.clone())),
            style: None,
        };
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.graph_changed(&change, true);
        let kept = if heat && self.newgraph.path.is_some() {
            "kept in a file beside the project: the Origin file cannot take it"
        } else if self.example_graphs_need_copy() {
            "save a copy to keep this graph"
        } else if self.newgraph.path.is_some() && self.newgraph.frozen.is_none() {
            "kept beside the project until Save writes it into the file"
        } else {
            "not saved: kept for this session"
        };
        self.flash = Some(format!("{name}: {what} ({kept})"));
    }

    /// The tree after a graph was added (`forward`) or taken away: rows again, and everything
    /// that names a tree row (tabs, zooms, selection, history, ...) given the row's new number.
    /// An added graph in the folder on show opens right of the focused pane.
    pub fn graph_changed(&mut self, change: &GraphChange, forward: bool) {
        let old_rows: Vec<Row> = std::mem::take(&mut self.rows);
        let new_rows = rows::flatten(&self.project);
        let index: HashMap<(Vec<usize>, bool), usize> = new_rows
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.path.clone(), r.is_window), i))
            .collect();
        let map = |r: usize| -> Option<usize> {
            let o = old_rows.get(r)?;
            let p = change.moved_path(&o.path, o.is_window, forward)?;
            index.get(&(p, o.is_window)).copied()
        };
        // History: a row taken away is parked under its path until a redo brings it back.
        let parked = &mut self.newgraph.parked;
        self.history.renumber(&mut |r| {
            if r >= PARK {
                return parked
                    .get(r - PARK)
                    .and_then(|p| index.get(&(p.clone(), true)).copied())
                    .unwrap_or(r);
            }
            if let Some(n) = map(r) {
                return n;
            }
            let Some(o) = old_rows.get(r) else {
                return r;
            };
            let k = match parked.iter().position(|p| *p == o.path) {
                Some(k) => k,
                None => {
                    parked.push(o.path.clone());
                    parked.len() - 1
                }
            };
            PARK + k
        });
        self.renumber_rows(&map);
        self.rows = new_rows;
        if forward {
            for b in &change.books {
                for s in &b.sheets {
                    self.history.track_import(b.id, &s.name);
                }
            }
        }
        // A result shows beside its data, which keep the focus and the selection.
        if !change.books.is_empty() {
            let names = change.graphs.iter().map(|g| &g.name);
            if !forward {
                self.newgraph
                    .created
                    .retain(|n| !change.graphs.iter().any(|g| g.name == *n));
                return;
            }
            let first = index.get(&(change.path(), true)).copied();
            let ranges = crate::bandzoom::file_ranges(&self.project, &self.rows);
            for (k, name) in names.enumerate() {
                if !self.newgraph.created.contains(name) && !self.newgraph.in_file.contains(name) {
                    self.newgraph.created.push(name.clone());
                }
                let Some(row) = first.map(|r| r + k) else {
                    continue;
                };
                for (id, v) in ranges.iter().filter(|(id, _)| id.graph == row) {
                    self.file_ranges.insert(*id, *v);
                }
                if change.folder == self.folder {
                    self.show_result(row);
                }
            }
            // With several graphs the first one stays on top.
            if let Some(row) = first
                && change.graphs.len() > 1
                && change.folder == self.folder
            {
                self.show_result(row);
            }
            return;
        }
        if let Some(first) = change.matrices.first() {
            if forward {
                for m in &change.matrices {
                    if !self.images.made.contains(&m.name) {
                        self.images.made.push(m.name.clone());
                    }
                }
                if change.folder == self.folder
                    && let Some(&row) = index.get(&(change.path(), true))
                {
                    self.show_result(row);
                }
            } else {
                self.images.picture.numbers.remove(&first.id);
            }
            self.images.picture.mark = None;
            return;
        }
        let Some(name) = change.graphs.first().map(|g| g.name.clone()) else {
            return;
        };
        if forward {
            if !self.newgraph.created.contains(&name) && !self.newgraph.in_file.contains(&name) {
                self.newgraph.created.push(name.clone());
            }
            let Some(&row) = index.get(&(change.path(), true)) else {
                return;
            };
            for (id, v) in crate::bandzoom::file_ranges(&self.project, &self.rows) {
                if id.graph == row {
                    self.file_ranges.insert(id, v);
                }
            }
            if change.folder == self.folder {
                // The pane Create split, also on Redo: undoing closed the new pane and moved
                // the focus, and splitting another pane would break a maximized layout.
                let f = match self.new_graph_from.get(&name) {
                    Some(&p) if self.ws.panes.contains_key(&p) => p,
                    _ => self.ws.focus,
                };
                self.new_graph_from.insert(name.clone(), f);
                self.ws.focus = f;
                self.ws.split(f, Edge::Right, row);
                let (center, f) = (self.chrome().center, self.ws.focus);
                self.ws.reveal(center, f);
                self.ensure_graph(row);
            }
        } else {
            self.newgraph.created.retain(|n| *n != name);
            // The focus goes back to the pane the graph was split from.
            if let Some(&p) = self.new_graph_from.get(&name)
                && self.ws.panes.contains_key(&p)
            {
                self.ws.focus = p;
            }
        }
    }

    /// Gives every tree row the window keeps its new number (`map`; `None`: the row is gone).
    pub(crate) fn renumber_rows(&mut self, map: &dyn Fn(usize) -> Option<usize>) {
        self.newgraph.strip = None;
        // A trace resolves both source columns to tree rows. A new window
        // earlier in the tree can move those rows without changing the
        // layout of the graph itself. Resolve again on the next frame.
        self.studio.traces.serial = 0;
        self.studio.traces.items.clear();
        self.studio.traces.palette = false;
        self.studio.line_preview = None;
        self.studio.keyboard = None;
        self.studio.pressed_sample = None;
        remap_ws(&mut self.ws, map);
        remap_keys(&mut self.zooms, &|(p, r)| Some((p, map(r)?)));
        remap_keys(&mut self.scroll, &|k| {
            Some(crate::view::GridKey {
                book: map(k.book)?,
                ..k
            })
        });
        for shelf in self.shelved.values_mut() {
            remap_ws(&mut shelf.ws, map);
            remap_keys(&mut shelf.zooms, &|(p, r)| Some((p, map(r)?)));
            remap_keys(&mut shelf.scroll, &|k| {
                Some(crate::view::GridKey {
                    book: map(k.book)?,
                    ..k
                })
            });
        }
        for ws in self.other_view.values_mut() {
            remap_ws(ws, map);
        }
        self.collapsed = self.collapsed.iter().filter_map(|&r| map(r)).collect();
        self.linked_x = self.linked_x.iter().filter_map(|&r| map(r)).collect();
        remap_keys(&mut self.file_ranges, &|mut id| {
            id.graph = map(id.graph)?;
            Some(id)
        });
        let old_graphs = std::mem::take(&mut self.graphs);
        for (r, mut g) in old_graphs {
            if let Some(n) = map(r) {
                g.linked = g.linked.and_then(|(b, s)| Some((map(b)?, s)));
                self.graphs.insert(n, g);
            }
        }
        self.sel = match std::mem::take(&mut self.sel) {
            Selection::Axis { graph, layer, kind } => match map(graph) {
                Some(graph) => Selection::Axis { graph, layer, kind },
                None => Selection::None,
            },
            Selection::Plot { graph, layer, plot } => match map(graph) {
                Some(graph) => Selection::Plot { graph, layer, plot },
                None => Selection::None,
            },
            Selection::Cells {
                book_row,
                book,
                sheet,
                grid,
            } => match map(book_row) {
                Some(book_row) => Selection::Cells {
                    book_row,
                    book,
                    sheet,
                    grid,
                },
                None => Selection::None,
            },
            other => other,
        };
        self.set_values = self.set_values.take().and_then(|mut f| {
            f.book_row = map(f.book_row)?;
            Some(f)
        });
        // What is typed or held refers to rows: it ends here.
        self.cell_edit = None;
        self.editing = None;
        self.refusal = None;
        self.live = None;
        self.context_menu = None;
        // Tree rows moved: results keyed by row are stale.
        self.analysis.forget();
        self.hover = Hover::None;
        self.drag = Drag::None;
        let m = &mut self.motion;
        m.tabs.finish_all();
        m.tab_at.clear();
        m.axes.finish_all();
        m.marks.finish_all();
        m.hover.finish_all();
        remap_keys(&mut m.heavy, &|r| map(r));
    }

    // -- the companion file -----------------------------------------------------------------

    /// Reads the companion file at `path` and puts its graphs into their folders, as the
    /// project was opened (before any layout). A file that cannot be read is named in the
    /// status bar and the warnings, and is never written over.
    pub fn load_companion(&mut self, path: &std::path::Path) {
        self.newgraph.path = Some(path.to_path_buf());
        let refuse = |v: &mut Viewer, why: String| {
            let msg = format!(
                "Graphs made in Exodus not loaded: {}: {why}; the file is left as it is",
                path.display()
            );
            v.reader_warnings.push(msg.clone());
            v.status_note = Some(msg.clone());
            v.newgraph.frozen = Some(msg);
        };
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => return refuse(self, e.to_string()),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return refuse(self, "it is not UTF-8 text".into());
        };
        let stored = match graphstore::parse(&text) {
            Ok(s) => s,
            Err(e @ Unusable::Newer(_)) | Err(e @ Unusable::Broken(_)) => {
                return refuse(self, e.to_string());
            }
        };
        self.adopt_stored(stored);
        self.newgraph.saved = text;
        self.rows = rows::flatten(&self.project);
        self.file_ranges = crate::bandzoom::file_ranges(&self.project, &self.rows);
        self.graphs.clear();
        self.folder = self.opening_folder();
        self.ws = self.arrange_folder(&self.folder);
    }

    /// Makes the graphs made here those of companion text `text` (a restore starts from the
    /// graphs as they were when its journal began). What names tree rows starts over.
    pub(crate) fn replace_companion(&mut self, text: &str) -> Result<(), String> {
        let stored = if text.is_empty() {
            Vec::new()
        } else {
            graphstore::parse(text).map_err(|e| e.to_string())?
        };
        fn strip(f: &mut exodus_model::Folder, made: &[String]) {
            f.windows
                .retain(|w| !matches!(w, Window::Graph(g) if made.contains(&g.name)));
            f.folders.iter_mut().for_each(|s| strip(s, made));
        }
        let made = std::mem::take(&mut self.newgraph.created);
        strip(&mut self.project.root, &made);
        self.adopt_stored(stored);
        self.rows = rows::flatten(&self.project);
        self.file_ranges = crate::bandzoom::file_ranges(&self.project, &self.rows);
        self.graphs.clear();
        self.zooms.clear();
        self.scroll.clear();
        self.linked_x.clear();
        self.collapsed.clear();
        self.shelved.clear();
        self.other_view.clear();
        self.sel = crate::selection::Selection::None;
        self.anchor = None;
        self.folder = self.opening_folder();
        self.ws = self.arrange_folder(&self.folder);
        Ok(())
    }

    fn adopt_stored(&mut self, stored: Vec<Stored>) {
        for s in stored {
            let Stored { folder, mut graph } = s;
            // A reference keeps its book id only while that window still has the name it
            // was written with (the Origin file may have changed since); otherwise, and in a
            // version 1 file, the book is found by name below.
            let project = &self.project;
            graph.refs_mut(&mut |r| {
                let same = project.root.window(r.book_id).is_some_and(|w| {
                    matches!(w, Window::Workbook(_) | Window::Matrix(_)) && w.name() == r.book
                });
                if !same {
                    r.book_id = exodus_model::WindowId::NONE;
                }
            });
            graph.id = self.project.next_window_id();
            let path = match self.folder_by_names(&folder) {
                Some(p) => p,
                None => {
                    self.reader_warnings.push(format!(
                        "{}: its folder /{} is not in the project: shown at the top",
                        graph.name,
                        folder.join("/")
                    ));
                    Vec::new()
                }
            };
            let mut taken = Vec::new();
            names_lower(&self.project.root, &mut taken);
            if taken.contains(&graph.name.to_ascii_lowercase()) {
                let new = newgraph::unique_name(&self.project);
                self.reader_warnings.push(format!(
                    "{} made in Exodus is now {new}: the Origin file has a window called {}",
                    graph.name, graph.name
                ));
                graph.name = new;
            }
            let mut f = &mut self.project.root;
            for &i in &path {
                f = &mut f.folders[i];
            }
            self.newgraph.created.push(graph.name.clone());
            f.windows.push(Window::Graph(graph));
        }
        for name in self.project.link_refs() {
            self.reader_warnings.push(format!(
                "a graph made in Exodus plots from {name}, a name several books have: \
                 it shows the first of them"
            ));
        }
    }

    /// The companion text for the graphs made here, `None` when there are none.
    pub(crate) fn companion_text(&self) -> Option<String> {
        self.companion_text_without(&[])
    }

    /// The same without the graphs named in `written`.
    pub(crate) fn companion_text_without(&self, written: &[String]) -> Option<String> {
        let stored: Vec<Stored> = self
            .newgraph
            .created
            .iter()
            .filter(|n| !written.contains(n))
            .filter_map(|n| {
                let mut path = Vec::new();
                let g = find_graph(&self.project.root, n, &mut path)?;
                Some(Stored {
                    folder: self.folder_names(&path)?,
                    graph: g.clone(),
                })
            })
            .collect();
        (!stored.is_empty()).then(|| graphstore::print(&stored))
    }

    /// Writes the companion file when the graphs made here changed (made, edited, undone), and
    /// deletes it when the last one is gone. The Origin file is never touched.
    pub fn persist_graphs(&mut self) {
        let Some(path) = self.newgraph.path.clone() else {
            return;
        };
        if self.newgraph.frozen.is_some() {
            return;
        }
        match self.companion_text() {
            // Only a write that succeeded counts as saved: a failed one is tried again with the
            // next change, and until then the window is edited.
            Some(text) if text != self.newgraph.saved => {
                match graphstore::write_atomic(&path, &text) {
                    Ok(()) => {
                        self.newgraph.saved = text;
                        self.newgraph.failed = false;
                    }
                    Err(e) => {
                        self.status_note =
                            Some(format!("Graphs not saved: {}: {e}", path.display()));
                        self.newgraph.failed = true;
                    }
                }
            }
            None if !self.newgraph.saved.is_empty() => match std::fs::remove_file(&path) {
                Ok(()) => {
                    self.newgraph.saved.clear();
                    self.newgraph.failed = false;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.newgraph.saved.clear();
                    self.newgraph.failed = false;
                }
                Err(e) => {
                    self.status_note = Some(format!("Could not remove {}: {e}", path.display()));
                    self.newgraph.failed = true;
                }
            },
            _ => {}
        }
    }

    // -- drawing ------------------------------------------------------------------------------

    /// Whether tree row `row` is a graph made here.
    pub(crate) fn made_here(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|r| r.kind == Kind::Graph)
            && matches!(self.window(row), Some(Window::Graph(g)) if self.newgraph.created.contains(&g.name))
    }

    /// The mark of a graph made here, in its tree row: a small open ring.
    pub fn tree_marker(&self, p: &mut Painter<'_>, row_rect: Rect, row: usize, active: bool) {
        if !self.made_here(row) {
            return;
        }
        let th = p.th;
        let c = if active { th.selected_text } else { th.link };
        p.circle(
            pt(
                row_rect.x + row_rect.width - 24.0,
                row_rect.y + row_rect.height / 2.0,
            ),
            3.5,
            None,
            Some(stroke(c, 1.5)),
        );
    }

    pub fn marker_tooltip(&self, p: &mut Painter<'_>) {
        let Hover::Tree(row) = self.hover else {
            return;
        };
        if !self.made_here(row) {
            return;
        }
        let Some(rr) = self.navigator(self.chrome().tree).get(row) else {
            return;
        };
        let th = p.th;
        let where_ = match (&self.newgraph.path, &self.newgraph.frozen) {
            (Some(path), None) => format!(
                "kept in {} beside it",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            _ if self.example_graphs_need_copy() => "save a copy to keep this graph".to_string(),
            _ => "kept for this session only".to_string(),
        };
        let lines = [
            if matches!(self.window(row), Some(Window::Graph(g)) if is_mapped(g)) {
                "Made in Exodus: the Origin file cannot take a heatmap".to_string()
            } else {
                "Made in Exodus: Save writes it into the file".to_string()
            },
            where_,
        ];
        let w = lines
            .iter()
            .map(|l| p.text_width(l, 11.0, false))
            .fold(0.0, f64::max)
            + 20.0;
        let b = r(
            (rr.x + rr.width - 30.0).min(self.size.width - w - 8.0),
            rr.y + rr.height + 4.0,
            w,
            42.0,
        );
        p.shadow(b);
        p.round(b, 6.0, Some(th.field), Some(th.line));
        for (i, l) in lines.iter().enumerate() {
            p.text(
                b.x + 10.0,
                b.y + 13.0 + i as f64 * 16.0,
                l,
                11.0,
                i == 0,
                if i == 0 { th.text } else { th.muted },
                HAlign::Left,
            );
        }
    }

    /// Plotting is a preview until Create. Only the graph scene goes onto paper.
    pub fn draw_plot_strip(&self, p: &mut Painter<'_>) {
        if self.newgraph.figure.is_some() {
            self.draw_figure_strip(p);
            return;
        }
        use crate::inspector::{scroll_thumb, short};
        use crate::studio::{mid, rect};
        let (Some(s), Some(rs)) = (self.newgraph.strip.as_ref(), self.strip_rects()) else {
            return;
        };
        let th = p.th;
        self.modal(p, rs.panel, 23.);
        let tx = rs.preview.x;
        let width = rs.preview.width;
        let title = if width < 380. { "Plot" } else { "New Graph" };
        let label = p.text_width(title, 20., true) + 18.;
        p.text(
            tx,
            rs.panel.y + 34.,
            title,
            20.,
            true,
            th.text,
            HAlign::Left,
        );
        let book = crate::view::shown_name(&self.project, s.book_id, &s.book);
        short(
            p,
            rect(tx + label, rs.panel.y + 4., width - label, 60.),
            &format!("{book}  ›  {}  ·  {}", s.sheet_name, s.shown_summary()),
            13.,
            false,
            th.muted,
            HAlign::Left,
        );
        for y in [rs.clip.y, rs.clip.y + rs.clip.height] {
            p.hline(tx, tx + width, y, th.line);
        }
        let ring = |p: &mut Painter<'_>, b: Rect, radius: f64| {
            p.path(
                paint::round_path(inset(b, -2.), radius + 2.),
                None,
                Some(stroke(th.focus, 2.)),
            )
        };
        p.clip(rs.clip);
        for (i, (b, k)) in rs.chips.iter().zip(KINDS).enumerate() {
            let on = k == s.kind;
            let target = Some(StripTarget::Kind(i));
            let fg = if on { th.link } else { th.text };
            if s.focus == target {
                ring(p, *b, 10.);
            }
            p.round(
                *b,
                10.,
                Some(if on {
                    th.selected
                } else if s.hover == target {
                    th.inset
                } else {
                    th.field
                }),
                Some(if on { th.link } else { th.line }),
            );
            let icon = b.height >= 50.;
            if icon {
                let g = rect(mid(*b).x - 14., b.y + 9., 28., 16.);
                kind_glyph(p, k, g, fg);
            }
            let label = if k == PlotKind::LineSymbol && b.width < 98. {
                "Line + dot"
            } else {
                newgraph::kind_title(k)
            };
            short(
                p,
                rect(
                    b.x + 3.,
                    b.y + if icon { 23. } else { 0. },
                    b.width - 6.,
                    b.height - if icon { 23. } else { 0. },
                ),
                label,
                if b.width < 85. { 11. } else { 12. },
                on,
                fg,
                HAlign::Center,
            );
        }
        for (i, b) in rs.choices.iter().enumerate() {
            let target = Some(StripTarget::Choice(i));
            if s.focus == target {
                ring(p, *b, 8.);
            }
            let fill = if s.hover == target {
                th.inset
            } else {
                th.field
            };
            p.round(*b, 8., Some(fill), Some(th.line));
            let size = s.heat.xyz.as_ref().and_then(|z| z.size);
            let label = match i {
                0 => format!("Draw: {}", crate::heatview::draw_name(s.heat.draw)),
                1 => format!("Colours: {}", crate::heatview::scheme_name(s.heat.scheme)),
                _ => match size {
                    Some((x, y)) => format!("Grid: {x} x {y}"),
                    None => "Grid: from the data".into(),
                },
            };
            short(p, *b, &label, 12., false, th.text, HAlign::Center);
        }
        for (i, line) in rs.lines.iter().enumerate() {
            p.text(
                tx,
                rs.notes_y + 8. + i as f64 * 17.,
                line,
                12.,
                false,
                th.warn,
                HAlign::Left,
            )
        }
        let pv = rs.preview;
        p.round(pv, 14., Some(th.well), None);
        match &s.scene {
            Ok(scene) => {
                let page = crate::compare::fit(scene.width, scene.height, inset(pv, 17.));
                crate::compare::paper(p, scene, page)
            }
            Err(e) => {
                p.clip(pv);
                let lines = paint::wrap_width(
                    &format!("The graph can’t be drawn. {e}"),
                    pv.width - 32.,
                    &|txt| p.text_width(txt, 13., false),
                );
                for (i, line) in lines.iter().enumerate() {
                    p.text(
                        tx + 16.,
                        pv.y + 23. + i as f64 * 18.,
                        line,
                        13.,
                        false,
                        th.warn,
                        HAlign::Left,
                    )
                }
                p.unclip();
            }
        }
        for (i, line) in rs.storage.iter().enumerate() {
            p.text(
                tx,
                pv.y + pv.height + 16. + i as f64 * 17.,
                line,
                12.,
                false,
                th.muted,
                HAlign::Left,
            )
        }
        p.unclip();
        scroll_thumb(p, rs.clip, rs.offset, rs.max);
        if width > 515. && rs.second_y.is_none() {
            short(
                p,
                rect(tx, rs.create.y, rs.cancel.x - tx - 8., 36.),
                "Use ← or → to try another plot type.",
                12.,
                false,
                th.muted,
                HAlign::Left,
            );
        }
        for (b, label, on, target) in [
            (
                rs.second_y,
                "Second Y axis",
                s.second_y,
                StripTarget::SecondY,
            ),
            (rs.panels, "Panels...", false, StripTarget::Panels),
        ] {
            let Some(b) = b else { continue };
            let fill = if on {
                th.selected
            } else if s.hover == Some(target) {
                th.inset
            } else {
                th.field
            };
            p.round(b, 18., Some(fill), Some(if on { th.link } else { th.line }));
            short(
                p,
                b,
                label,
                13.,
                on,
                if on { th.link } else { th.text },
                HAlign::Center,
            );
        }
        for target in [StripTarget::Cancel, StripTarget::Create] {
            let create = target == StripTarget::Create;
            let b = if create { rs.create } else { rs.cancel };
            let hover = s.hover == Some(target);
            if s.focus == Some(target) {
                ring(p, b, 18.);
            }
            let color = if create && s.scene.is_ok() {
                p.primary(b, hover);
                th.on_accent
            } else {
                p.round(
                    b,
                    18.,
                    Some(if hover { th.selected } else { th.inset }),
                    None,
                );
                if create { th.muted } else { th.text }
            };
            let name = if create {
                format!("Create {}", s.graph.name)
            } else {
                "Cancel".into()
            };
            short(
                p,
                rect(b.x + 8., b.y, b.width - 16., b.height),
                &name,
                13.,
                true,
                color,
                HAlign::Center,
            )
        }
    }
}

/// A small picture of a plot type in the box `g`.
fn kind_glyph(p: &mut Painter<'_>, k: PlotKind, g: Rect, c: Color) {
    let at = |fx: f64, fy: f64| pt(g.x + fx * g.width, g.y + fy * g.height);
    let wave = [
        (0.0, 0.85),
        (0.25, 0.45),
        (0.5, 0.6),
        (0.75, 0.15),
        (1.0, 0.3),
    ];
    let line = |p: &mut Painter<'_>| {
        let mut cmds = vec![PathCommand::MoveTo(at(wave[0].0, wave[0].1))];
        cmds.extend(
            wave[1..]
                .iter()
                .map(|&(x, y)| PathCommand::LineTo(at(x, y))),
        );
        p.path(cmds, None, Some(stroke(c, 1.5)));
    };
    let dots = |p: &mut Painter<'_>| {
        for &(x, y) in &wave {
            p.circle(at(x, y), 2.0, Some(c), None);
        }
    };
    match k {
        PlotKind::Line => line(p),
        PlotKind::Scatter => dots(p),
        PlotKind::ColorMap => {
            for (i, t) in [0.1, 0.45, 0.7, 0.45, 0.75, 0.95].into_iter().enumerate() {
                let color = exodus_plot::scheme_color(Default::default(), t);
                let (col, row) = ((i % 3) as f64, (i / 3) as f64);
                p.fill(
                    r(g.x + 2.0 + col * 8.0, g.y + row * 8.0, 8.0, 8.0),
                    crate::plotstyleview::col(color),
                );
            }
        }
        PlotKind::LineSymbol => {
            line(p);
            dots(p);
        }
        PlotKind::Column | PlotKind::StackedColumn | PlotKind::Area | PlotKind::StackedArea => {
            for (i, h) in [0.5, 0.9, 0.65].iter().enumerate() {
                let x = g.x + 3.0 + i as f64 * 8.5;
                p.fill(r(x, g.y + g.height * (1.0 - h), 6.0, g.height * h), c);
            }
        }
        PlotKind::Bar => {
            for (i, w) in [0.62, 0.96, 0.42].into_iter().enumerate() {
                p.round(
                    r(g.x + 1., g.y + 0.5 + i as f64 * 6., (g.width - 2.) * w, 3.8),
                    0.7,
                    Some(c),
                    None,
                );
            }
        }
        PlotKind::Box => {
            for (i, (lo, q1, q3, hi)) in [(0.95, 0.7, 0.35, 0.1), (0.85, 0.55, 0.25, 0.0)]
                .iter()
                .enumerate()
            {
                let cx = g.x + 7.0 + i as f64 * 14.0;
                p.line(
                    pt(cx, g.y + g.height * hi),
                    pt(cx, g.y + g.height * lo),
                    stroke(c, 1.0),
                );
                let b = r(cx - 4.0, g.y + g.height * q3, 8.0, g.height * (q1 - q3));
                p.fill(b, c);
            }
        }
    }
}
