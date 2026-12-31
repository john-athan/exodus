//! What the window does with edits: inspector fields, the undo stack, axis handles, linked X
//! axes, page zoom and pan, the pointer shape and the saved layout. The rules themselves are
//! pure and tested in `edit.rs`, `textedit.rs`, `figure.rs` and `layoutfile.rs`; this file
//! connects them to the viewer's state.

use crate::desk::Arrangement;
use crate::edit::{self, AxisId, AxisRead, AxisStore, Command, End, Field};
use crate::figure::{AxisKind, Placement, Zoom};
use crate::layout::{self, Slot};
use crate::layoutfile;
use crate::platform::{Cursor, Modifiers};
use crate::rows::{self, Row};
use crate::split::{Dir, PaneId};
use crate::textedit::{Outcome, TextEdit};
use crate::view::{Drag, Hover, Viewer};
use exodus_model::{Axis, Project, Scale, Window};
use exodus_plot::ProjectData;
use exodus_scene::{Point, Rect, TextMetrics};
use std::path::{Path, PathBuf};

/// The project's axes, by tree row, and its fits.
pub struct ProjectAxes<'a> {
    pub project: &'a mut Project,
    pub rows: &'a [Row],
    pub fits: &'a mut crate::fitting::FitBook,
}

fn pick(l: &exodus_model::Layer, k: AxisKind) -> &Axis {
    match k {
        AxisKind::X => &l.x,
        AxisKind::Y => &l.y,
    }
}

/// The project's axes, read only.
pub struct ReadAxes<'a> {
    pub project: &'a Project,
    pub rows: &'a [Row],
}

fn read_axis<'a>(project: &'a Project, rows: &[Row], id: AxisId) -> Option<&'a Axis> {
    match rows::window(project, rows.get(id.graph)?)? {
        Window::Graph(g) => g.layers.get(id.layer).map(|l| pick(l, id.kind)),
        _ => None,
    }
}

fn read_layers(project: &Project, rows: &[Row], graph: usize) -> usize {
    match rows.get(graph).and_then(|r| rows::window(project, r)) {
        Some(Window::Graph(g)) => g.layers.len(),
        _ => 0,
    }
}

impl AxisRead for ReadAxes<'_> {
    fn axis(&self, id: AxisId) -> Option<&Axis> {
        read_axis(self.project, self.rows, id)
    }
    fn layers(&self, graph: usize) -> usize {
        read_layers(self.project, self.rows, graph)
    }
    fn x_family(&self, id: AxisId) -> Vec<usize> {
        x_family(self.project, self.rows, id)
    }
}

impl AxisRead for ProjectAxes<'_> {
    fn axis(&self, id: AxisId) -> Option<&Axis> {
        read_axis(self.project, self.rows, id)
    }
    fn layers(&self, graph: usize) -> usize {
        read_layers(self.project, self.rows, graph)
    }
    fn x_family(&self, id: AxisId) -> Vec<usize> {
        x_family(self.project, self.rows, id)
    }
}

fn x_family(project: &exodus_model::Project, rows: &[crate::rows::Row], id: AxisId) -> Vec<usize> {
    let Some(Window::Graph(g)) = rows.get(id.graph).and_then(|r| rows::window(project, r)) else {
        return Vec::new();
    };
    let root = |mut i: usize| {
        while let Some(k) = g.layers[i].link.filter(|k| k.x && k.layer < i) {
            i = k.layer;
        }
        i
    };
    if id.layer >= g.layers.len() {
        return Vec::new();
    }
    let mine = root(id.layer);
    (0..g.layers.len())
        .filter(|&i| i != id.layer && root(i) == mine)
        .collect()
}

impl AxisStore for ProjectAxes<'_> {
    fn axis_mut(&mut self, id: AxisId) -> Option<&mut Axis> {
        match rows::window_mut(self.project, self.rows.get(id.graph)?)? {
            Window::Graph(g) => g.layers.get_mut(id.layer).map(|l| match id.kind {
                AxisKind::X => &mut l.x,
                AxisKind::Y => &mut l.y,
            }),
            _ => None,
        }
    }

    fn restore_fits(&mut self, state: &crate::fitting::State) {
        state.restore(self.project, self.fits);
    }

    fn apply_style(&mut self, change: &crate::plotstyle::StyleChange, forward: bool) {
        if let Some(Window::Graph(g)) = self
            .rows
            .get(change.graph)
            .and_then(|r| rows::window_mut(self.project, r))
        {
            crate::plotstyle::apply(g, change, forward);
        }
    }

    fn apply_graph(&mut self, change: &crate::newgraph::GraphChange, forward: bool) {
        // Steps are made from the tree they apply to, so this is a bug if it happens: say so.
        if let Err(e) = change.apply(self.project, forward) {
            eprintln!("exodus: {}: {e}", if forward { "redo" } else { "undo" });
        }
    }

    fn apply_sheet(&mut self, change: &crate::sheetedit::SheetChange, forward: bool) {
        // A sheet the step added (a peak table) goes with it.
        if let Some(added) = &change.new_sheet
            && let Some(Window::Workbook(b)) = self
                .rows
                .get(change.book_row)
                .and_then(|r| rows::window_mut(self.project, r))
        {
            if forward {
                b.sheets.push((**added).clone());
            } else if b.sheets.last().is_some_and(|s| s.name == added.name) {
                b.sheets.pop();
            }
        }
        let sheet = self
            .rows
            .get(change.book_row)
            .and_then(|r| rows::window_mut(self.project, r))
            .and_then(|w| match w {
                Window::Workbook(b) => b.sheets.get_mut(change.sheet),
                _ => None,
            });
        let done = match sheet {
            Some(ws) => crate::sheetedit::apply(ws, &change.ops, forward),
            None => Err("the sheet is gone".into()),
        };
        // Steps are made from the sheet they apply to, so this is a bug if it happens: say so.
        if let Err(e) = done {
            eprintln!(
                "exodus: {} {} {}: {e}",
                if forward { "redo" } else { "undo" },
                change.book,
                change.sheet_name
            );
        }
    }
}

/// A field being typed into.
#[derive(Clone, Debug, PartialEq)]
pub struct Editing {
    pub axis: AxisId,
    pub field: Field,
    pub edit: TextEdit,
    /// Typed over the figure (a double-clicked title) in this pane, not in the inspector.
    pub on_figure: Option<PaneId>,
}

/// Input that was not applied, and why. Shown under the slot it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub axis: AxisId,
    pub slot: Slot,
    pub text: String,
}

/// The companion layout file of a project file.
pub fn layout_path_for(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".exodus-layout");
    crate::graphstore::legacy_or(file.with_file_name(name), file, ".ordinate-layout")
}

/// Lines a refusal takes in the inspector, at about 5.6 points per character of 11 pt text.
pub fn note_lines(text: &str, width: f64) -> Vec<String> {
    crate::paint::wrap(text, (width / 5.7).max(8.0) as usize)
}

/// Most lines a note under a field takes: a longer one ends in an ellipsis, so the controls
/// below it stay on screen.
pub const NOTE_MAX_LINES: usize = 4;

impl Viewer {
    /// `text` wrapped to lines no wider than `width` points as the interface font measures them
    /// (11 pt), at most [`NOTE_MAX_LINES`] of them, the last cut with an ellipsis.
    pub fn note_lines(&self, text: &str, width: f64) -> Vec<String> {
        let ui = self.ui;
        let w = |t: &str| {
            ui.width(&crate::paint::sans(
                t,
                11.0,
                false,
                exodus_scene::Color::BLACK,
            ))
        };
        let max = width.max(40.0);
        let mut lines = crate::paint::wrap_width(text, max, &w);
        if lines.len() > NOTE_MAX_LINES {
            lines.truncate(NOTE_MAX_LINES);
            let mut last = lines.pop().unwrap_or_default();
            while !last.is_empty() && w(&format!("{last}\u{2026}")) > max {
                last.pop();
            }
            lines.push(format!("{last}\u{2026}"));
        }
        lines
    }

    fn axes(&mut self) -> ProjectAxes<'_> {
        ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        }
    }

    pub fn axis_of(&self, id: AxisId) -> Option<&Axis> {
        match self.window(id.graph)? {
            Window::Graph(g) => g.layers.get(id.layer).map(|l| pick(l, id.kind)),
            _ => None,
        }
    }

    pub fn selected_axis(&self) -> Option<AxisId> {
        match self.sel {
            crate::selection::Selection::Axis { graph, layer, kind } => {
                Some(AxisId { graph, layer, kind })
            }
            _ => None,
        }
    }

    pub fn graph_name(&self, row: usize) -> String {
        match self.window(row) {
            Some(Window::Graph(g)) => g.name.clone(),
            _ => self
                .rows
                .get(row)
                .map(|r| r.text.clone())
                .unwrap_or_default(),
        }
    }

    /// Lays the graphs out again at the next frame.
    pub fn relayout(&mut self, graphs: &[usize]) {
        for g in graphs.iter().copied().chain(self.layout_rows()) {
            self.graphs.remove(&g);
        }
    }

    fn label_for(id: AxisId, what: &str) -> String {
        let k = match id.kind {
            AxisKind::X => "X",
            AxisKind::Y => "Y",
        };
        format!("{k} {what}")
    }

    /// Runs the edit of axis `id` to `after` as one command (with linked axes). A refusal is
    /// kept for the inspector to show under `slot`.
    pub fn run_axis(&mut self, id: AxisId, after: Axis, what: &str, slot: Slot) -> bool {
        let linked = self.linked_x.clone();
        let names = |g: usize| self.graph_name(g);
        let label = Viewer::label_for(id, what);
        let store = ReadAxes {
            project: &self.project,
            rows: &self.rows,
        };
        let made = edit::command(&store, id, after, &linked, &names, &label);
        match made {
            Err(text) => {
                self.refusal = Some(Refusal {
                    axis: id,
                    slot,
                    text,
                });
                false
            }
            Ok(cmd) => {
                self.refusal = None;
                let graphs = cmd.graphs();
                let mut store = ProjectAxes {
                    project: &mut self.project,
                    rows: &self.rows,
                    fits: &mut self.fits,
                };
                let changes = cmd.changes.clone();
                self.history.run(&mut store, cmd);
                self.relayout(&graphs);
                self.glide_changes(&changes, true);
                self.flash = Some(label);
                true
            }
        }
    }

    /// Starts typing into field `f` of axis `id`; a field being typed into is applied first.
    pub fn begin_edit(&mut self, id: AxisId, f: Field, on_figure: Option<PaneId>) {
        if let Some(e) = &self.editing
            && e.axis == id
            && e.field == f
            && e.on_figure == on_figure
        {
            return;
        }
        if self.editing.is_some() {
            self.commit_edit();
            self.editing = None;
        }
        let Some(axis) = self.axis_of(id) else { return };
        self.editing = Some(Editing {
            axis: id,
            field: f,
            edit: TextEdit::new(&edit::field_text(axis, f)),
            on_figure,
        });
    }

    /// Applies what was typed. On a refusal the field stays open with the reason under it.
    pub fn commit_edit(&mut self) -> bool {
        let Some(e) = self.editing.clone() else {
            return true;
        };
        let Some(axis) = self.axis_of(e.axis).cloned() else {
            self.editing = None;
            return true;
        };
        let slot = Slot::Field(e.field);
        match edit::with_field(&axis, e.field, &e.edit.text) {
            Err(text) => {
                self.refusal = Some(Refusal {
                    axis: e.axis,
                    slot,
                    text,
                });
                false
            }
            Ok(after) => {
                self.editing = None;
                if after == axis {
                    self.refusal = None;
                    return true;
                }
                let what = match e.field {
                    Field::From | Field::To => "range",
                    Field::MajorStep => "major step",
                    Field::MinorTicks => "minor ticks",
                    Field::Title => "title",
                };
                let ok = self.run_axis(e.axis, after, what, slot);
                if !ok {
                    // Refused by a linked graph: keep the text so it can be changed.
                    self.editing = Some(e);
                }
                ok
            }
        }
    }

    /// Drops what was typed.
    pub fn cancel_edit(&mut self) {
        self.editing = None;
        self.refusal = None;
    }

    /// A key while a field is open. Returns false when the field does not take it.
    pub fn edit_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let Some(e) = self.editing.as_mut() else {
            return false;
        };
        if mods.cmd && key == crate::view::KEY_Z {
            e.edit.revert();
            return true;
        }
        match e.edit.key(text, key, mods.shift, mods.cmd) {
            Outcome::Edited => true,
            Outcome::Ignored => false,
            Outcome::Commit => {
                self.commit_edit();
                true
            }
            Outcome::Cancel => {
                self.cancel_edit();
                true
            }
            Outcome::Next { back } => {
                let (id, f, fig) = (e.axis, e.field, e.on_figure);
                if self.commit_edit() && fig.is_none() {
                    let next = if back { f.prev() } else { f.next() };
                    self.begin_edit(id, next, None);
                }
                true
            }
        }
    }

    pub fn set_scale(&mut self, id: AxisId, scale: Scale) {
        let Some(axis) = self.axis_of(id).cloned() else {
            return;
        };
        if axis.scale == scale {
            return;
        }
        match edit::with_scale(&axis, scale) {
            Ok(after) => {
                self.run_axis(id, after, "scale", Slot::Scale);
            }
            Err(text) => {
                self.refusal = Some(Refusal {
                    axis: id,
                    slot: Slot::Scale,
                    text,
                })
            }
        }
    }

    pub fn undo(&mut self, redo: bool) {
        self.cell_edit = None;
        self.editing = None;
        self.refusal = None;
        self.param_edit = None;
        self.fit_refusal = None;
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        let done: Option<Command> = if redo {
            self.history.redo(&mut store).cloned()
        } else {
            self.history.undo(&mut store).cloned()
        };
        match done {
            Some(cmd) => {
                self.after_command(&cmd, redo);
                // The ranges glide back (or forward again), and what changed lights up.
                self.glide_changes(&cmd.changes, redo);
                self.mark_command(&cmd, redo);
                let verb = if redo { "Redid" } else { "Undid" };
                self.flash = Some(format!("{verb} {}", cmd.label));
            }
            None => {
                self.flash = Some(if redo {
                    "Nothing to redo".into()
                } else {
                    "Nothing to undo".into()
                })
            }
        }
    }

    /// What follows a step carried out on the project by the history: the tree, selections,
    /// computed cells and layouts catch up (`forward`: run or redone, else undone).
    pub(crate) fn after_command(&mut self, cmd: &Command, forward: bool) {
        if let Some(t) = &cmd.tree {
            self.tree_undone(t, forward);
        }
        if cmd.fit.is_some() {
            self.fits_changed();
        }
        if let Some(g) = &cmd.graph {
            self.graph_changed(g, forward);
        }
        if let Some(s) = &cmd.style {
            // Save compares only the texts marked as changed: a restored step marks them too.
            for e in &s.edits {
                match e {
                    crate::plotstyle::PlotEdit::Objects { .. } => {
                        crate::objects::mark_touched(self.window_id(s.graph), s.layer);
                    }
                    crate::plotstyle::PlotEdit::Layers(all) => {
                        for (layer, _) in all {
                            crate::objects::mark_touched(self.window_id(s.graph), *layer);
                        }
                    }
                    _ => {}
                }
            }
            self.style_undone();
        }
        if let Some(s) = &cmd.sheet {
            // By id: a graph added or taken away in the same step moves the rows.
            let row = self.row_of(s.book_id).unwrap_or(s.book_row);
            self.sheet_changed(row);
            // What changed comes into view: its book turns to its sheet.
            self.reveal_sheet(row, s.sheet);
        }
        self.relayout(&cmd.graphs());
        self.resync_sources();
    }

    /// The scales the inspector's segmented control offers for `axis`: the three common
    /// ones, and the axis's own when it is a rarer one.
    pub fn scale_options(axis: &Axis) -> Vec<Scale> {
        let mut v = vec![Scale::Linear, Scale::Log10, Scale::Ln];
        if !v.contains(&axis.scale) {
            v.push(axis.scale);
        }
        v
    }

    pub fn press_inspector(&mut self, ins: Rect, p: Point) {
        let Some(id) = self.selected_axis() else {
            return;
        };
        let panel = self.axis_panel_rects(ins, id);
        if let Some(f) = panel.field_at(p) {
            self.begin_edit(id, f, None);
            return;
        }
        if self.fmt_press(ins, p) {
            return;
        }
        if layout::contains(panel.scale, p)
            && let Some(axis) = self.axis_of(id).cloned()
        {
            let opts = Viewer::scale_options(&axis);
            let k = ((p.x - panel.scale.x) / (panel.scale.width / opts.len() as f64)).floor();
            if let Some(&s) = opts.get(k.max(0.0) as usize) {
                self.set_scale(id, s);
            }
        }
    }

    /// The box the open field is drawn in.
    pub fn editing_box(&mut self) -> Option<Rect> {
        let e = self.editing.as_ref()?;
        if e.on_figure.is_some() {
            return self.figure_field();
        }
        let ins = self.detail_inspector()?;
        Some(self.axis_panel_rects(ins, e.axis).field(e.field))
    }

    /// How far the open field's text is scrolled left so the caret stays inside `inner`.
    pub fn edit_scroll(&self, e: &TextEdit, inner: f64) -> f64 {
        let (shown, caret, _) = e.shown();
        let before: String = shown.chars().take(caret).collect();
        let x = self.ui.width(&crate::paint::sans(
            &before,
            13.0,
            false,
            exodus_scene::Color::BLACK,
        ));
        (x - inner + 2.0).max(0.0)
    }

    /// Puts the caret of the open field where `p` is.
    pub fn place_caret(&mut self, p: Point) {
        let Some(b) = self.editing_box() else { return };
        let Some(e) = self.editing.as_ref() else {
            return;
        };
        let inner = b.width - 18.0;
        let x = p.x - (b.x + 9.0) + self.edit_scroll(&e.edit, inner);
        let ui = self.ui;
        if let Some(e) = self.editing.as_mut() {
            e.edit.place(x, &|s: &str| {
                ui.width(&crate::paint::sans(
                    s,
                    13.0,
                    false,
                    exodus_scene::Color::BLACK,
                ))
            });
        }
    }

    // -- axis handles ------------------------------------------------------------------------

    /// The handle of the selected axis under `p` in pane `pane` showing graph `t`.
    pub fn handle_at(&self, pane: PaneId, t: usize, body: Rect, p: Point) -> Option<(AxisId, End)> {
        let id = self.selected_axis().filter(|id| id.graph == t)?;
        let pl = self.placement(pane, t, body)?;
        let ax = self
            .graphs
            .get(&t)?
            .geom
            .axes
            .iter()
            .find(|a| a.layer == id.layer && a.kind == id.kind)?;
        let near = |q: Point| (q.x - p.x).abs() <= 7.0 && (q.y - p.y).abs() <= 7.0;
        if near(pl.to_screen(ax.b)) {
            Some((id, End::To))
        } else if near(pl.to_screen(ax.a)) {
            Some((id, End::From))
        } else {
            None
        }
    }

    /// Moves a held handle to `pos`: the range changes live, linked graphs with it. The
    /// command is recorded when the button is released.
    pub fn drag_handle(&mut self, pane: PaneId, id: AxisId, end: End, start: &Axis, pos: Point) {
        let views = self.pane_views();
        let Some(v) = views.iter().find(|v| v.id == pane) else {
            return;
        };
        let Some(pl) = self.placement(pane, id.graph, v.parts.body) else {
            return;
        };
        let Some(ax) = self.graphs.get(&id.graph).and_then(|g| {
            g.geom
                .axes
                .iter()
                .find(|a| a.layer == id.layer && a.kind == id.kind)
                .copied()
        }) else {
            return;
        };
        let q = pl.to_page(pos);
        let (vx, vy) = (ax.b.x - ax.a.x, ax.b.y - ax.a.y);
        let len2 = vx * vx + vy * vy;
        if len2 <= 0.0 {
            return;
        }
        let t = ((q.x - ax.a.x) * vx + (q.y - ax.a.y) * vy) / len2;
        let Some((from, to)) = edit::drag_range(start, end, t) else {
            self.refusal = Some(Refusal {
                axis: id,
                slot: Slot::Field(Field::From),
                text: "This scale cannot be dragged; type the range instead".into(),
            });
            return;
        };
        let after = Axis {
            from,
            to,
            ..start.clone()
        };
        // Back to where the drag started, then the whole change again from there.
        self.revert_live();
        let linked = self.linked_x.clone();
        let label = Viewer::label_for(id, "range");
        let names = |g: usize| self.graph_name(g);
        let probe = ReadAxes {
            project: &self.project,
            rows: &self.rows,
        };
        let made = edit::validate(&after)
            .and_then(|()| edit::command(&probe, id, after, &linked, &names, &label));
        match made {
            Ok(cmd) => {
                self.refusal = None;
                let mut store = self.axes();
                edit::apply(&mut store, &cmd, true);
                self.relayout(&cmd.graphs());
                self.live = Some(cmd);
            }
            Err(text) => {
                self.refusal = Some(Refusal {
                    axis: id,
                    slot: Slot::Field(Field::From),
                    text,
                });
            }
        }
    }

    /// Undoes a live drag's changes without recording anything.
    pub fn revert_live(&mut self) {
        if let Some(cmd) = self.live.take() {
            let mut store = self.axes();
            edit::apply(&mut store, &cmd, false);
            self.relayout(&cmd.graphs());
        }
    }

    /// The button came up on a handle: what the drag did becomes one undoable command.
    pub fn finish_handle(&mut self) {
        if let Some(cmd) = self.live.take() {
            self.flash = Some(cmd.label.clone());
            self.history.record(cmd);
        }
    }

    // -- linked X axes --------------------------------------------------------------------

    pub fn toggle_link(&mut self, graph: usize) {
        if !self.linked_x.remove(&graph) {
            self.linked_x.insert(graph);
            self.flash = Some(format!(
                "{}: X linked with {} other graph{}",
                self.graph_name(graph),
                self.linked_x.len() - 1,
                if self.linked_x.len() == 2 { "" } else { "s" }
            ));
        } else {
            self.flash = Some(format!("{}: X no longer linked", self.graph_name(graph)));
        }
    }

    // -- zoom and pan ------------------------------------------------------------------------

    /// The pane, graph and body under `p`, if it shows a laid-out figure.
    pub fn figure_under(&mut self, p: Point) -> Option<(PaneId, usize, Rect)> {
        if self.page_mode() == crate::studio::Page::Compare {
            return None;
        }
        let v = self
            .pane_at(p)
            .filter(|v| layout::contains(v.parts.body, p))?;
        let t = v.tab?;
        self.placement(v.id, t, v.parts.body)?;
        Some((v.id, t, v.parts.body))
    }

    fn set_view(&mut self, pane: PaneId, t: usize, body: Rect, pl: Placement) {
        let Some(g) = self.graphs.get(&t) else { return };
        let (w, h) = (g.width, g.height);
        let fit = Placement::fit(w, h, body, layout::PAGE_MARGIN);
        if pl.scale <= fit.scale * 1.001 {
            // At or below the fit the page is shown whole and centred, with no pan kept.
            self.zooms.remove(&(pane, t));
            return;
        }
        let pl = pl.keep_in(w, h, body, 40.0);
        self.zooms.insert((pane, t), Zoom::of(pl, w, h, body));
    }

    pub fn zoom_at(&mut self, p: Point, factor: f64) -> bool {
        let Some((pane, t, body)) = self.figure_under(p) else {
            return false;
        };
        let Some(pl) = self.placement(pane, t, body) else {
            return false;
        };
        self.set_view(pane, t, body, pl.zoom_at(p, factor));
        true
    }

    pub fn pan_at(&mut self, p: Point, dx: f64, dy: f64) -> bool {
        let Some((pane, t, body)) = self.figure_under(p) else {
            return false;
        };
        let Some(pl) = self.placement(pane, t, body) else {
            return false;
        };
        self.set_view(pane, t, body, pl.pan(dx, dy));
        true
    }

    /// Back to the whole page in the focused pane.
    pub fn fit_focused(&mut self) {
        let f = self.ws.focus;
        if let Some(t) = self.ws.focused().current() {
            self.zooms.remove(&(f, t));
        }
    }

    // -- pointer -------------------------------------------------------------------------------

    /// The pointer shape for `p` when no button is held.
    pub fn cursor_at(&mut self, p: Point) -> Cursor {
        let ch = self.chrome();
        if self.context_menu.is_some() || ch.shielded(p) {
            return Cursor::Arrow;
        }
        if self.studio.traces.palette {
            return if self.palette_target(p).is_some() {
                Cursor::PointingHand
            } else {
                Cursor::Arrow
            };
        }
        if self.tool_at(p).is_some()
            || layout::contains(ch.tree, p) && self.navigator(ch.tree).hit(p).is_some()
        {
            return Cursor::PointingHand;
        }
        if self.compare_cursor(p) {
            return Cursor::ResizeLeftRight;
        }
        if self.page_mode() == crate::studio::Page::Compare && layout::contains(ch.center, p) {
            return Cursor::Arrow;
        }
        if let Some(c) = self.tree_cursor(p) {
            return c;
        }
        if layout::contains(ch.search, p) {
            return Cursor::IBeam;
        }
        if let Some(ins) = ch.inspector
            && layout::contains(ins, p)
        {
            if let Some((c, _)) = self.panel_target(ins, p) {
                return if c == crate::inspector::Control::Width {
                    Cursor::ResizeLeftRight
                } else {
                    Cursor::PointingHand
                };
            }
            if self.plot_panel(ins).is_some() {
                return Cursor::Arrow;
            }
            let ins = self.detail_contents(ins);
            match self.over_sheet_field(ins, p) {
                Some(true) => return Cursor::IBeam,
                Some(false) => return Cursor::PointingHand,
                None => {}
            }
            if let Some(id) = self.selected_axis() {
                let panel = self.axis_panel_rects(ins, id);
                if panel.field_at(p).is_some() {
                    return Cursor::IBeam;
                }
                if layout::contains(panel.scale, p) {
                    return Cursor::PointingHand;
                }
            }
            return Cursor::Arrow;
        }
        if !layout::contains(ch.center, p) || self.show_warnings {
            return Cursor::Arrow;
        }
        if self.dock_at(p).and_then(|d| d.hit(p)).is_some() {
            return Cursor::PointingHand;
        }
        if let Some(d) = self.ws.divider_at(ch.center, p) {
            return match d.dir {
                Dir::Row => Cursor::ResizeLeftRight,
                Dir::Column => Cursor::ResizeUpDown,
            };
        }
        if let Some(c) = self.desk_cursor(p) {
            return c;
        }
        let Some(v) = self.pane_at(p) else {
            return Cursor::Arrow;
        };
        if v.tabs.iter().any(|(_, r)| layout::contains(*r, p))
            || v.grid
                .as_ref()
                .is_some_and(|(_, _, g)| g.sheet_bar.is_some_and(|b| layout::contains(b, p)))
            || v.badge.is_some_and(|b| layout::contains(b, p))
        {
            return Cursor::PointingHand;
        }
        if let Some((key, sheet, g)) = &v.grid
            && self.column_edge_at(*key, *sheet, g, p).is_some()
        {
            return Cursor::ResizeLeftRight;
        }
        if let Some(t) = v.tab
            && let Some((id, _)) = self.handle_at(v.id, t, v.parts.body, p)
        {
            return self.resize_cursor(id);
        }
        if let Some(e) = &self.editing
            && e.on_figure == Some(v.id)
            && self.figure_field().is_some_and(|r| layout::contains(r, p))
        {
            return Cursor::IBeam;
        }
        if matches!(self.hover, Hover::Figure(_, crate::figure::Hit::Axis(_))) {
            return Cursor::PointingHand;
        }
        Cursor::Arrow
    }

    /// The pointer shape while a button is held.
    pub fn cursor_dragging(&self) -> Option<Cursor> {
        Some(match &self.drag {
            Drag::Divider(d) => match d.dir {
                Dir::Row => Cursor::ResizeLeftRight,
                Dir::Column => Cursor::ResizeUpDown,
            },
            Drag::Wipe { .. } | Drag::LineWidth { .. } | Drag::ColumnEdge(_) => {
                Cursor::ResizeLeftRight
            }
            Drag::Moving { .. } | Drag::Frame { grip: None, .. } => Cursor::ClosedHand,
            Drag::Frame { grip: Some(g), .. } => crate::deskview::grip_cursor(*g),
            Drag::Handle { axis, .. } => self.resize_cursor(*axis),
            Drag::Band { .. } | Drag::Zoom { .. } => Cursor::Crosshair,
            Drag::Object { .. } | Drag::Columns { .. } | Drag::Turn { .. } => Cursor::ClosedHand,
            _ => return None,
        })
    }

    /// Whether axis `id` is drawn along the page: the X axis, unless its layer has X and Y
    /// exchanged.
    pub(crate) fn runs_across(&self, id: AxisId) -> bool {
        let drawn = self.graphs.get(&id.graph).and_then(|g| {
            let mut axes = g.geom.axes.iter();
            axes.find(|a| a.layer == id.layer && a.kind == id.kind)
        });
        drawn.map_or(id.kind == AxisKind::X, |a| a.across())
    }

    fn resize_cursor(&self, id: AxisId) -> Cursor {
        if self.runs_across(id) {
            Cursor::ResizeLeftRight
        } else {
            Cursor::ResizeUpDown
        }
    }

    /// The inspector boxes for axis `id`, with room for its refusal if there is one.
    pub fn axis_panel_rects(&self, ins: Rect, id: AxisId) -> layout::AxisPanel {
        let note = self
            .refusal
            .as_ref()
            .filter(|r| r.axis == id)
            .map(|r| (r.slot, note_lines(&r.text, ins.width - 32.0).len()));
        layout::axis_panel(ins, note.map(|n| n.0), note.map_or(0, |n| n.1))
    }

    // -- axis titles on the page ------------------------------------------------------------

    /// The page rectangle of the title of axis `id`, as drawn.
    pub fn title_rect(&self, id: AxisId) -> Option<Rect> {
        let Some(Window::Graph(g)) = self.window(id.graph) else {
            return None;
        };
        let axis = self.axis_of(id)?;
        let data = ProjectData::from_project(&self.project);
        let text = crate::figure::resolve_title(g, id.layer, &axis.title, &data);
        let style = exodus_plot::Style::new(
            12.0,
            exodus_scene::FontFamily::Sans,
            exodus_scene::Color::BLACK,
        );
        let runs = exodus_plot::parse_rich_text(&text, &style).runs;
        let scene = self.graphs.get(&id.graph)?.scene.as_ref()?;
        crate::figure::find_text(&scene.items, &runs, &self.metrics)
    }

    /// The axis whose title is under page point `q` of graph `t`.
    pub fn title_at(&self, t: usize, q: Point) -> Option<AxisId> {
        let g = self.graphs.get(&t)?;
        g.geom.axes.iter().find_map(|a| {
            let id = AxisId {
                graph: t,
                layer: a.layer,
                kind: a.kind,
            };
            let r = self.title_rect(id)?;
            let grown = crate::paint::inset(r, -4.0);
            layout::contains(grown, q).then_some(id)
        })
    }

    /// Where the field over a double-clicked title is on screen.
    pub fn figure_field(&mut self) -> Option<Rect> {
        let e = self.editing.clone()?;
        let pane = e.on_figure?;
        let views = self.pane_views();
        let v = views.iter().find(|v| v.id == pane)?;
        let pl = self.placement(pane, e.axis.graph, v.parts.body)?;
        let r = self.title_rect(e.axis).unwrap_or_else(|| {
            // A title that is empty is not drawn; the field goes where it would be.
            let ax = self.graphs.get(&e.axis.graph).and_then(|g| {
                g.geom
                    .axes
                    .iter()
                    .find(|a| a.layer == e.axis.layer && a.kind == e.axis.kind)
                    .copied()
            });
            match ax {
                Some(a) if a.across() => Rect {
                    x: (a.a.x + a.b.x) / 2.0,
                    y: a.a.y + 30.0,
                    width: 0.0,
                    height: 14.0,
                },
                Some(a) => Rect {
                    x: a.a.x - 40.0,
                    y: (a.a.y + a.b.y) / 2.0,
                    width: 0.0,
                    height: 0.0,
                },
                None => Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                },
            }
        });
        let c = pl.to_screen(Point {
            x: r.x + r.width / 2.0,
            y: r.y + r.height / 2.0,
        });
        let w = (r.width.max(r.height) * pl.scale + 40.0).clamp(180.0, 420.0);
        Some(Rect {
            x: (c.x - w / 2.0).round(),
            y: (c.y - 15.0).round(),
            width: w.round(),
            height: 30.0,
        })
    }

    // -- the layout file ---------------------------------------------------------------------

    pub fn window_name(&self, row: usize) -> Option<String> {
        Some(match self.window(row)? {
            Window::Workbook(b) => b.name.clone(),
            Window::Matrix(m) => m.name.clone(),
            Window::Graph(g) => g.name.clone(),
            Window::Note(n) => n.name.clone(),
        })
    }

    /// The layout file's text: the folder shown, the linked graphs, and the workspace of every
    /// folder the user rearranged. A folder still in its automatic arrangement is left out, so
    /// it is arranged afresh, by the rules of the Exodus that opens it, every time.
    pub fn layout_text(&self) -> String {
        let linked: Vec<usize> = self.linked_x.iter().copied().collect();
        let mut folders: Vec<(layoutfile::FolderPath, &crate::split::Workspace)> = self
            .workspaces()
            .into_iter()
            .filter_map(|(f, ws)| Some((self.folder_names(&f)?, ws)))
            .collect();
        for (f, ws) in &self.other_view {
            folders.extend(self.folder_names(f).map(|n| (n, ws)));
        }
        let active = self.folder_names(&self.folder).unwrap_or_default();
        let named = |r: usize| {
            let id = self.window(r)?.id().0;
            Some(layoutfile::Named::new(id, &self.window_name(r)?))
        };
        let mut saved = layoutfile::save(active, &folders, &linked, &named);
        saved.sources = self.source_list();
        saved.view = self.view;
        layoutfile::print(&saved)
    }

    /// Writes the layout file when the layout changed since it was last read or written.
    pub fn persist_layout(&mut self) {
        // The desk's stack as the step left it.
        self.ws.settle();
        self.persist_graphs();
        let Some(path) = self.layout_path.clone() else {
            return;
        };
        let text = self.layout_text();
        if text == self.saved_layout {
            return;
        }
        // Written beside and renamed, so a crash never leaves half a file.
        let tmp = path.with_extension("exodus-layout.tmp");
        let res = std::fs::write(&tmp, &text).and_then(|()| std::fs::rename(&tmp, &path));
        match res {
            Ok(()) => self.saved_layout = text,
            Err(e) => {
                self.status_note = Some(format!("Layout not saved: {}: {e}", path.display()));
                // Do not try again on every event.
                self.saved_layout = text;
            }
        }
    }

    /// Reads the layout file at `path`, if there is one. A file that cannot be used is left
    /// alone and named in the status bar; the layout stays as it is.
    pub fn read_layout(&mut self, path: &Path) {
        let text = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                self.layout_warning(format!("cannot read {}: {e}", path.display()));
                return;
            }
        };
        let Ok(text) = String::from_utf8(text) else {
            self.layout_warning("it is not UTF-8 text".into());
            return;
        };
        let saved = match layoutfile::parse(&text) {
            Ok(s) => s,
            Err(layoutfile::Unusable::Older(_)) => {
                // Not a fault of the file: said once, in the status bar only. The file is
                // replaced the next time something worth saving changes.
                self.status_note = Some(
                    "Saved arrangement is from an older Exodus: folders arranged afresh".into(),
                );
                return;
            }
            Err(layoutfile::Unusable::Broken(e)) => {
                self.layout_warning(e);
                return;
            }
        };
        // A window by its id when the file gives one and the window there still has that name;
        // otherwise (a version 3 file, a project changed since) by its name.
        let by_id = |n: &layoutfile::Named| {
            (n.id != 0)
                .then(|| self.row_of(exodus_model::WindowId(n.id)))
                .flatten()
                .filter(|&r| self.window_name(r).as_deref() == Some(n.name.as_str()))
        };
        let by_name = |name: &str| {
            (0..self.rows.len())
                .find(|&r| self.rows[r].is_window && self.window_name(r).as_deref() == Some(name))
        };
        let row_of = |n: &layoutfile::Named| by_id(n).or_else(|| by_name(&n.name));
        // Every folder first, so a file that cannot be used changes nothing.
        let mut missing = Vec::new();
        let mut restored = std::collections::BTreeMap::new();
        let mut other = std::collections::BTreeMap::new();
        for (path, desk) in &saved.desks {
            let Some(folder) = self.folder_by_names(path) else {
                missing.push(format!("folder {}", path.join("/")));
                continue;
            };
            let (ws, gone) = layoutfile::restore_desk(desk, &row_of);
            missing.extend(gone);
            match saved.view {
                Arrangement::Desktop => restored.insert(folder, ws),
                Arrangement::Grid => other.insert(folder, ws),
            };
        }
        for (path, fl) in &saved.folders {
            let Some(folder) = self.folder_by_names(path) else {
                missing.push(format!("folder {}", path.join("/")));
                continue;
            };
            // Without an id, a name two windows share (in two folders) is the one in this
            // folder first.
            let here = |n: &layoutfile::Named| {
                by_id(n)
                    .or_else(|| {
                        (0..self.rows.len()).find(|&r| {
                            self.rows[r].is_window
                                && self.folder_of(r).as_ref() == Some(&folder)
                                && self.window_name(r).as_deref() == Some(n.name.as_str())
                        })
                    })
                    .or_else(|| by_name(&n.name))
            };
            match layoutfile::restore(fl, &here) {
                None => {
                    self.layout_warning("its panes do not form one layout".into());
                    return;
                }
                Some((ws, gone)) => {
                    missing.extend(gone);
                    match saved.view {
                        Arrangement::Desktop => other.insert(folder, ws),
                        Arrangement::Grid => restored.insert(folder, ws),
                    };
                }
            }
        }
        let mut linked = Vec::new();
        for n in &saved.linked_x {
            match row_of(n) {
                Some(r) => linked.push(r),
                None => missing.push(n.name.clone()),
            }
        }
        let sources: Vec<(layoutfile::Source, usize)> = saved
            .sources
            .iter()
            .filter_map(|s| Some((s.clone(), row_of(&s.window)?)))
            .collect();
        let active = match &saved.active {
            None => self.folder.clone(),
            Some(names) => self.folder_by_names(names).unwrap_or_else(|| {
                missing.push(format!("folder {}", names.join("/")));
                self.folder.clone()
            }),
        };
        self.view = saved.view;
        self.other_view = other;
        self.ws = restored
            .remove(&active)
            .unwrap_or_else(|| self.arrange_folder(&active));
        self.folder = active;
        self.refit_folder();
        self.reveal_shown_folder();
        self.zooms.clear();
        self.scroll.clear();
        self.report_scroll.clear();
        self.shelved = restored
            .into_iter()
            .map(|(f, ws)| (f, crate::folderview::Shelf::of(ws)))
            .collect();
        self.linked_x = linked.into_iter().collect();
        self.restore_sources(sources);
        self.saved_layout = self.layout_text();
        if !missing.is_empty() {
            missing.dedup();
            self.status_note = Some(format!(
                "Layout: {} no longer in the project, left out",
                missing.join(", ")
            ));
        }
    }

    fn layout_warning(&mut self, why: String) {
        let s = format!("Layout file ignored: {why}");
        self.reader_warnings.push(s.clone());
        self.status_note = Some(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_file_sits_beside_the_project() {
        let p = layout_path_for(Path::new("/data/run 3/R0-2.opj"));
        assert_eq!(p, Path::new("/data/run 3/R0-2.opj.exodus-layout"));
    }
}
