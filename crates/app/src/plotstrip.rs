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
use crate::paint::{self, Painter, inset, sans, stroke, with_alpha};
use crate::rows::{self, Kind, Row};
use crate::selection::Selection;
use crate::split::{Edge, Workspace};
use crate::view::{Drag, Hover, Viewer};
use exodus_model::{Folder, Graph, PlotKind, Window};
use exodus_platform_mac::Modifiers;
use exodus_plot::{ProjectData, layout_with_warnings};
use exodus_scene::{Color, HAlign, PathCommand, Point, Rect, Scene};
use std::collections::HashMap;
use std::path::PathBuf;

const KEY_P: u16 = 35;
/// Tree rows that an undo took away, as history still names them: `PARK + k` is the row at
/// `NewGraphs::parked[k]`, until a redo brings it back.
const PARK: usize = usize::MAX / 2;

/// The plot strip while it is open.
pub struct Strip {
    pub book_row: usize,
    pub book: String,
    pub book_id: exodus_model::WindowId,
    pub sheet_name: String,
    pub plan: Plan,
    pub kind: PlotKind,
    /// The graph as it would be made, laid out for the preview.
    pub graph: Graph,
    pub scene: Result<Scene, String>,
    /// What is plotted, in words: `B ± C, D against A`.
    pub summary: String,
}

/// Graphs made in exodus: the strip, which graphs the Origin file does not hold, and the
/// companion file they are kept in.
#[derive(Default)]
pub struct NewGraphs {
    pub strip: Option<Strip>,
    /// Names of the graphs made in Exodus, in the order they were made.
    pub created: Vec<String>,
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

pub(crate) struct StripRects {
    pub(crate) panel: Rect,
    pub(crate) chips: Vec<Rect>,
    pub(crate) preview: Rect,
    pub(crate) create: Rect,
    pub(crate) cancel: Rect,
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
        matches!(self.sel, Selection::Cells { .. })
    }

    /// Opens the plot strip over the selected columns, or says in the status bar why not.
    pub fn begin_plot(&mut self) {
        self.context_menu = None;
        if self.cell_edit.is_some() {
            self.commit_or_drop();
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
        let mut plan = match newgraph::plan(&ws.columns, cols) {
            Ok(p) => p,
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
        let sheet_name = ws.name.clone();
        let (book, book_id) = (self.book_name(book_row), self.window_id(book_row));
        self.strip_cache.clear();
        self.strip_shown = None;
        let kind = self.newgraph.last_kind.unwrap_or(PlotKind::Line);
        self.newgraph.strip = Some(Strip {
            book_row,
            book,
            book_id,
            sheet_name,
            plan,
            kind,
            graph: Graph::default(),
            scene: Err(String::new()),
            summary,
        });
        self.strip_relayout();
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

    fn pick_kind(&mut self, k: PlotKind) {
        if let Some(s) = self.newgraph.strip.as_mut()
            && s.kind != k
        {
            s.kind = k;
            self.strip_relayout();
        }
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
        match key {
            crate::textedit::KEY_ESC => {
                self.newgraph.strip = None;
                self.flash = Some("Plot cancelled".into());
            }
            crate::textedit::KEY_RETURN | crate::textedit::KEY_ENTER => self.create_graph(),
            crate::textedit::KEY_LEFT => self.step_kind(-1),
            crate::textedit::KEY_RIGHT => self.step_kind(1),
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
        let c = self.chrome().center;
        let w = (c.width - 48.0).clamp(240.0, 760.0);
        let h = (c.height - 48.0).clamp(260.0, 620.0);
        let panel = r(
            c.x + ((c.width - w) / 2.0).max(0.0),
            c.y + ((c.height - h) / 2.0).max(0.0),
            w,
            h,
        );
        let notes = self.strip_notes(s).len().min(3) as f64;
        let chip_y = panel.y + 52.0 + notes * 16.0;
        let cw = (w - 32.0 - 5.0 * 6.0) / 6.0;
        let chips = (0..KINDS.len())
            .map(|i| r(panel.x + 16.0 + i as f64 * (cw + 6.0), chip_y, cw, 50.0))
            .collect();
        let foot = panel.y + h - 46.0;
        let create = r(panel.x + w - 16.0 - 150.0, foot, 150.0, 30.0);
        let cancel = r(create.x - 10.0 - 90.0, foot, 90.0, 30.0);
        let top = chip_y + 50.0 + 12.0;
        let preview = r(panel.x + 16.0, top, w - 32.0, (foot - 12.0 - top).max(40.0));
        Some(StripRects {
            panel,
            chips,
            preview,
            create,
            cancel,
        })
    }

    fn strip_notes(&self, s: &Strip) -> Vec<String> {
        let mut v = s.plan.notes.clone();
        v.extend(newgraph::kind_notes(&s.plan, s.kind));
        v
    }

    /// A press while the strip is open: a type, Create or Cancel; elsewhere the strip closes.
    /// Returns whether the strip took the press.
    pub fn strip_press(&mut self, pos: Point) -> bool {
        let Some(rs) = self.strip_rects() else {
            return false;
        };
        if let Some(i) = rs.chips.iter().position(|c| layout::contains(*c, pos)) {
            self.pick_kind(KINDS[i]);
        } else if layout::contains(rs.create, pos) {
            self.create_graph();
        } else if layout::contains(rs.cancel, pos) || !layout::contains(rs.panel, pos) {
            self.newgraph.strip = None;
            self.flash = Some("Plot cancelled".into());
        }
        true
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
        let name = s.graph.name.clone();
        let plots = s.graph.layers.first().map_or(0, |l| l.plots.len());
        let change = GraphChange {
            folder,
            index: f.windows.len(),
            graph: s.graph,
        };
        let cmd = Command {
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
        self.newgraph.last_kind = Some(s.kind);
        self.graph_changed(&change, true);
        let kept = if self.newgraph.path.is_some() && self.newgraph.frozen.is_none() {
            "kept beside the project, not in the Origin file yet"
        } else {
            "not saved: kept for this session"
        };
        self.flash = Some(format!(
            "{name}: {} from {} ({kept})",
            crate::draw::plural(plots, "plot", "plots"),
            crate::view::shown_name(&self.project, s.book_id, &s.book)
        ));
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
        let name = change.graph.name.clone();
        if forward {
            if !self.newgraph.created.contains(&name) {
                self.newgraph.created.push(name);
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
                let f = match self.new_graph_from.get(&change.graph.name) {
                    Some(&p) if self.ws.panes.contains_key(&p) => p,
                    _ => self.ws.focus,
                };
                self.new_graph_from.insert(change.graph.name.clone(), f);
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
        self.stats_cache = None;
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
        self.newgraph.saved = text;
        self.rows = rows::flatten(&self.project);
        self.file_ranges = crate::bandzoom::file_ranges(&self.project, &self.rows);
        self.graphs.clear();
        self.folder = self.opening_folder();
        self.ws = self.arrange_folder(&self.folder);
    }

    /// The companion text for the graphs made here, `None` when there are none.
    pub(crate) fn companion_text(&self) -> Option<String> {
        let stored: Vec<Stored> = self
            .newgraph
            .created
            .iter()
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
        let c = if active { th.on_accent } else { th.accent };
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

    fn marker_tooltip(&self, p: &mut Painter<'_>) {
        let Hover::Tree(row) = self.hover else {
            return;
        };
        if !self.made_here(row) {
            return;
        }
        let vis = self.visible_rows();
        let Some(k) = vis.iter().position(|&i| i == row) else {
            return;
        };
        let rr = layout::tree_row(self.chrome().tree, k, self.tree_scroll);
        let th = p.th;
        let where_ = match (&self.newgraph.path, &self.newgraph.frozen) {
            (Some(path), None) => format!(
                "kept in {} beside it",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            _ => "kept for this session only".to_string(),
        };
        let lines = [
            "Made in Exodus: not in the Origin file yet".to_string(),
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

    /// The plot strip over everything, and the tooltip of a tree marker.
    pub fn draw_plot_strip(&self, p: &mut Painter<'_>) {
        self.marker_tooltip(p);
        let (Some(s), Some(rs)) = (self.newgraph.strip.as_ref(), self.strip_rects()) else {
            return;
        };
        let th = p.th;
        // The work area dims behind the strip.
        let c = self.chrome().center;
        p.fill(
            c,
            with_alpha(Color::BLACK, if th.text.r > 128 { 0.35 } else { 0.18 }),
        );
        let panel = rs.panel;
        p.shadow(panel);
        p.round(panel, 10.0, Some(th.side), Some(th.line));
        let tx = panel.x + 16.0;
        let head = format!(
            "{} \u{b7} {}",
            crate::view::shown_name(&self.project, s.book_id, &s.book),
            s.sheet_name
        );
        p.text(
            tx,
            panel.y + 22.0,
            "Plot",
            15.0,
            true,
            th.text,
            HAlign::Left,
        );
        let hw = p.text_width("Plot", 15.0, true);
        let rest = p.fit_run(
            sans(
                &format!("  {head} \u{b7} {}", s.summary),
                13.0,
                false,
                th.muted,
            ),
            panel.width - 32.0 - hw,
        );
        p.runs(tx + hw, panel.y + 22.0, vec![rest], HAlign::Left);
        let notes = self.strip_notes(s);
        for (i, n) in notes.iter().take(3).enumerate() {
            let run = p.fit_run(sans(n, 11.0, false, th.muted), panel.width - 32.0);
            p.runs(
                tx,
                panel.y + 44.0 + i as f64 * 16.0,
                vec![run],
                HAlign::Left,
            );
        }
        for (chip, k) in rs.chips.iter().zip(KINDS) {
            let on = k == s.kind;
            let (bg, fg) = if on {
                (th.accent, th.on_accent)
            } else {
                (th.field, th.text)
            };
            p.round(*chip, 6.0, Some(bg), if on { None } else { Some(th.line) });
            let g = r(chip.x + chip.width / 2.0 - 14.0, chip.y + 8.0, 28.0, 16.0);
            kind_glyph(p, k, g, fg);
            let label = if k == PlotKind::Bar {
                format!("11 {}", newgraph::kind_title(k))
            } else {
                newgraph::kind_title(k).to_string()
            };
            let run = p.fit_run(sans(&label, 12.0, on, fg), chip.width - 8.0);
            p.runs(
                chip.x + chip.width / 2.0,
                chip.y + 38.0,
                vec![run],
                HAlign::Center,
            );
        }
        // The preview: the page as it will be, scaled to fit.
        let pv = rs.preview;
        p.fill(pv, th.backdrop);
        match &s.scene {
            Ok(scene) => {
                let (gw, gh) = (s.graph.width, s.graph.height);
                let k = ((pv.width - 24.0) / gw)
                    .min((pv.height - 24.0) / gh)
                    .max(0.01);
                let page = r(
                    pv.x + (pv.width - gw * k) / 2.0,
                    pv.y + (pv.height - gh * k) / 2.0,
                    gw * k,
                    gh * k,
                );
                p.shadow(page);
                p.fill(page, th.page);
                p.clip(page);
                p.document(&scene.items, k, page.x, page.y);
                p.unclip();
                p.path(
                    paint::rect_path(inset(page, -0.5)),
                    None,
                    Some(stroke(th.page_edge, 1.0)),
                );
            }
            Err(e) => {
                let cols = ((pv.width - 32.0) / 6.5).max(8.0) as usize;
                for (i, l) in paint::wrap(&format!("Cannot lay out: {e}"), cols)
                    .iter()
                    .enumerate()
                {
                    p.text(
                        pv.x + 16.0,
                        pv.y + 20.0 + i as f64 * 16.0,
                        l,
                        12.0,
                        false,
                        th.warn,
                        HAlign::Left,
                    );
                }
            }
        }
        p.text(
            tx,
            rs.create.y + 15.0,
            "Return creates \u{b7} Esc cancels \u{b7} 1 to 6 or arrows pick a type",
            11.0,
            false,
            th.muted,
            HAlign::Left,
        );
        p.round(rs.cancel, 6.0, Some(th.field), Some(th.line));
        p.text(
            rs.cancel.x + rs.cancel.width / 2.0,
            rs.cancel.y + 15.0,
            "Cancel",
            13.0,
            false,
            th.text,
            HAlign::Center,
        );
        let ok = s.scene.is_ok();
        p.round(
            rs.create,
            6.0,
            Some(if ok { th.accent } else { th.line }),
            None,
        );
        p.text(
            rs.create.x + rs.create.width / 2.0,
            rs.create.y + 15.0,
            &format!("Create {}", s.graph.name),
            13.0,
            true,
            if ok { th.on_accent } else { th.muted },
            HAlign::Center,
        );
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
            // An e-cigarette lying down: mouthpiece left, body, the lit end right, and a puff.
            let mid = g.y + g.height * 0.62;
            p.round(r(g.x, mid - 1.5, 5.0, 3.0), 1.5, Some(c), None);
            p.round(r(g.x + 5.0, mid - 2.5, 19.0, 5.0), 2.5, None, Some(c));
            p.fill(r(g.x + 18.0, mid - 1.0, 4.0, 2.0), c);
            p.circle(
                Point {
                    x: g.x + 26.0,
                    y: mid,
                },
                1.3,
                Some(c),
                None,
            );
            p.circle(
                Point {
                    x: g.x + 2.5,
                    y: g.y + 4.0,
                },
                1.6,
                None,
                Some(stroke(c, 0.8)),
            );
            p.circle(
                Point {
                    x: g.x + 6.5,
                    y: g.y + 2.2,
                },
                2.0,
                None,
                Some(stroke(c, 0.8)),
            );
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
        PlotKind::ColorMap => {}
    }
}
