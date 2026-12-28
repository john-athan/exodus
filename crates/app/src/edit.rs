//! Editing axes: what an input means, whether it is allowed, and the commands that carry it out
//! on an undo stack. Pure: no drawing, no window. The view turns clicks and keys into calls here.
//!
//! A command stores every axis it touches before and after, so undo and redo are plain
//! assignments and a linked edit over several graphs is one step.

use crate::figure::AxisKind;
use crate::table::number;
use exodus_model::{Axis, Scale};
use exodus_plot::{AxisMap, transform};
use std::collections::BTreeSet;

/// One axis of one layer of the graph shown by tree row `graph`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AxisId {
    pub graph: usize,
    pub layer: usize,
    pub kind: AxisKind,
}

/// The editable fields of the axis inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    From,
    To,
    MajorStep,
    MinorTicks,
    Title,
}

impl Field {
    /// The field Tab moves to.
    pub fn next(self) -> Field {
        match self {
            Field::From => Field::To,
            Field::To => Field::MajorStep,
            Field::MajorStep => Field::MinorTicks,
            Field::MinorTicks => Field::Title,
            Field::Title => Field::From,
        }
    }

    pub fn prev(self) -> Field {
        match self {
            Field::From => Field::Title,
            Field::To => Field::From,
            Field::MajorStep => Field::To,
            Field::MinorTicks => Field::MajorStep,
            Field::Title => Field::MinorTicks,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub axis: AxisId,
    pub before: Axis,
    pub after: Axis,
}

/// One undoable step: every axis it changes, or a fit (whose snapshots hold everything it
/// changes in the project).
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// What the step did, for the status bar ("Undo X range").
    pub label: String,
    pub changes: Vec<Change>,
    pub fit: Option<Box<crate::fitting::Swap>>,
    /// Cells and structure of one worksheet (`sheetedit.rs`).
    pub sheet: Option<Box<crate::sheetedit::SheetChange>>,
    /// A graph added to a folder (`newgraph.rs`).
    pub graph: Option<Box<crate::newgraph::GraphChange>>,
    /// Plot styles of one layer, or plots hidden (`plotstyle.rs`).
    pub style: Option<Box<crate::plotstyle::StyleChange>>,
    /// A change of the project's structure (`treeedit.rs`): the view reads the file's bytes
    /// before or after it again.
    pub tree: Option<Box<crate::treeedit::TreeChange>>,
}

impl Command {
    /// The graphs (tree rows) the command touches, each once.
    pub fn graphs(&self) -> Vec<usize> {
        let set: BTreeSet<usize> = self
            .changes
            .iter()
            .map(|c| c.axis.graph)
            .chain(self.style.iter().map(|s| s.graph))
            .collect();
        set.into_iter().collect()
    }
}

/// Where axes are read. The view implements it over the open project; tests over a map.
pub trait AxisRead {
    fn axis(&self, id: AxisId) -> Option<&Axis>;
    /// Number of layers of the graph at tree row `graph` (0 when it is not a graph).
    fn layers(&self, graph: usize) -> usize;
    /// The other layers of the graph that share the X axis of layer `id` (linked layers).
    fn x_family(&self, _id: AxisId) -> Vec<usize> {
        Vec::new()
    }
}

/// Where axes are changed.
pub trait AxisStore: AxisRead {
    fn axis_mut(&mut self, id: AxisId) -> Option<&mut Axis>;
    /// Puts the fits back to `state` (a fit command's before or after).
    fn restore_fits(&mut self, _state: &crate::fitting::State) {}
    /// Carries out a worksheet change, or takes it back.
    fn apply_sheet(&mut self, _change: &crate::sheetedit::SheetChange, _forward: bool) {}
    /// Adds a graph to the project, or takes it out again.
    fn apply_graph(&mut self, _change: &crate::newgraph::GraphChange, _forward: bool) {}
    /// Carries out a plot style change, or takes it back.
    fn apply_style(&mut self, _change: &crate::plotstyle::StyleChange, _forward: bool) {}
}

/// Sets every axis of `cmd` to its `after` (or, undoing, its `before`) value.
pub fn apply(store: &mut dyn AxisStore, cmd: &Command, forward: bool) {
    let changes: Box<dyn Iterator<Item = &Change>> = if forward {
        Box::new(cmd.changes.iter())
    } else {
        Box::new(cmd.changes.iter().rev())
    };
    for c in changes {
        if let Some(a) = store.axis_mut(c.axis) {
            *a = if forward {
                c.after.clone()
            } else {
                c.before.clone()
            };
        }
    }
    if let Some(swap) = &cmd.fit {
        store.restore_fits(if forward { &swap.after } else { &swap.before });
    }
    if let Some(sheet) = &cmd.sheet {
        store.apply_sheet(sheet, forward);
    }
    if let Some(graph) = &cmd.graph {
        store.apply_graph(graph, forward);
    }
    if let Some(style) = &cmd.style {
        store.apply_style(style, forward);
    }
}

/// A command on a stack, with the number it was recorded under (for the saved mark).
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: u64,
    cmd: Command,
}

/// Where the file on disk is in the history: before the first command, at the state after
/// command `id`, or no longer reachable by undo and redo (its redo dropped by a new command
/// after sheet changes were undone past it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Saved {
    #[default]
    Start,
    After(u64),
    Lost,
}

/// What the history did, for the crash journal (`recovery.rs`), by entry number.
#[derive(Clone, Debug, PartialEq)]
pub enum Noted {
    Run(u64),
    Undo(u64),
    Redo(u64),
    Saved,
    /// A record of something done outside the history (an import).
    Extra(Vec<u8>),
}

/// The undo and redo stacks, and where the last save was in them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    next: u64,
    saved: Saved,
    /// The sheets (book id, sheet name) the file holds; `None`: every sheet counts as the file's.
    file_sheets: Option<BTreeSet<(exodus_model::WindowId, String)>>,
    /// Steps not yet taken by the crash journal.
    pub noted: Vec<Noted>,
}

impl History {
    /// Names the sheets the file holds: changes to any other (a fit's curve book) are not
    /// written by Save and do not make the window edited.
    pub fn set_file_sheets(&mut self, sheets: BTreeSet<(exodus_model::WindowId, String)>) {
        self.file_sheets = Some(sheets);
    }

    /// A workbook or sheet just imported is itself a pending project change.
    /// Later cell edits on it participate in the ordinary undo and save marks.
    pub fn track_import(&mut self, book: exodus_model::WindowId, sheet: &str) {
        if let Some(sheets) = &mut self.file_sheets {
            sheets.insert((book, sheet.to_owned()));
        }
    }

    /// Whether a command changes what Save writes: cells, rows, columns and their labels of a
    /// sheet the file holds.
    fn saveable(&self, cmd: &Command) -> bool {
        cmd.sheet.as_ref().is_some_and(|s| {
            (!s.ops.is_empty() || s.new_sheet.is_some())
                && self
                    .file_sheets
                    .as_ref()
                    .is_none_or(|f| f.contains(&(s.book_id, s.sheet_name.clone())))
        })
    }

    /// The commands done and not undone, oldest first.
    pub fn done(&self) -> impl Iterator<Item = &Command> {
        self.undo.iter().map(|e| &e.cmd)
    }

    /// Whether a done (not undone) command matches `f`.
    #[cfg(test)]
    pub fn any_done(&self, f: impl Fn(&Command) -> bool) -> bool {
        self.undo.iter().any(|e| f(&e.cmd))
    }

    /// Whether a done sheet change is one Save does not write (a sheet the file lacks).
    #[cfg(test)]
    pub fn has_unwritten_sheet_change(&self) -> bool {
        self.undo.iter().any(|e| {
            e.cmd.sheet.as_ref().is_some_and(|s| !s.ops.is_empty()) && !self.saveable(&e.cmd)
        })
    }
}

impl History {
    /// Changes whenever a step is recorded, undone or redone (what the project search keys its
    /// index on).
    pub fn revision(&self) -> (usize, usize, u64) {
        (self.undo.len(), self.redo.len(), self.next)
    }

    /// Applies `cmd` and records it; anything undone before can no longer be redone.
    pub fn run(&mut self, store: &mut dyn AxisStore, cmd: Command) {
        apply(store, &cmd, true);
        self.record(cmd);
    }

    /// Records a command whose changes are already in the store (a drag shown live).
    pub fn record(&mut self, cmd: Command) {
        let fit_same = cmd.fit.as_ref().is_none_or(|s| s.before == s.after);
        let sheet_same = cmd
            .sheet
            .as_ref()
            .is_none_or(|s| s.ops.is_empty() && s.new_sheet.is_none());
        if cmd.changes.iter().all(|c| c.before == c.after)
            && fit_same
            && sheet_same
            && cmd.graph.is_none()
            && cmd.tree.is_none()
            && cmd.style.as_ref().is_none_or(|s| s.edits.is_empty())
        {
            return;
        }
        self.drop_redo();
        self.next += 1;
        self.undo.push(Entry { id: self.next, cmd });
        self.noted.push(Noted::Run(self.next));
    }

    /// The command recorded as entry `id`, done or undone.
    pub fn get(&self, id: u64) -> Option<&Command> {
        let mut all = self.undo.iter().chain(&self.redo);
        all.find(|e| e.id == id).map(|e| &e.cmd)
    }

    /// The numbers of every entry, done or undone.
    pub fn ids(&self) -> impl Iterator<Item = u64> {
        self.undo.iter().chain(&self.redo).map(|e| e.id)
    }

    /// A step the file already holds, put back on the undo stack (a restore that then takes
    /// it back): the saved state is the one after it.
    pub fn preload_done(&mut self, cmd: Command) {
        self.next += 1;
        self.undo.push(Entry { id: self.next, cmd });
        if self.saved == Saved::Start {
            self.saved = Saved::After(self.next);
        }
    }

    /// A step the file does not hold, put on the redo stack (a restore that then redoes it).
    pub fn preload_undone(&mut self, cmd: Command) {
        self.next += 1;
        self.redo.push(Entry { id: self.next, cmd });
    }

    /// Drops what could be redone. When the saved state is among it, the saved state can no
    /// longer be reached; if only fit steps lie between, the file is as saved now. An axis
    /// step counts as unsaved here: whether its graph is the file's is not known to the history.
    fn drop_redo(&mut self) {
        if let Saved::After(id) = self.saved
            && let Some(k) = self.redo.iter().position(|e| e.id == id)
        {
            self.saved = if self.redo[k..].iter().any(|e| {
                self.saveable(&e.cmd)
                    || !e.cmd.changes.is_empty()
                    || e.cmd.style.is_some()
                    || e.cmd.graph.as_ref().is_some_and(|g| !g.books.is_empty())
                    || e.cmd.tree.is_some()
            }) {
                Saved::Lost
            } else {
                self.top()
            };
        }
        self.redo.clear();
    }

    pub(crate) fn top(&self) -> Saved {
        self.undo
            .last()
            .map_or(Saved::Start, |e| Saved::After(e.id))
    }

    /// Whether the sheets differ from the file as last saved (or opened): a cell, row, column
    /// or label step lies between the saved state and now, done or undone.
    #[cfg(test)]
    pub fn dirty(&self) -> bool {
        self.dirty_with(&|_| false)
    }

    /// [`History::dirty`], also counting the steps `also` names (the axis steps of the file's
    /// own graphs, which Save writes too).
    pub fn dirty_with(&self, also: &dyn Fn(&Command) -> bool) -> bool {
        let between: &[Entry] = match self.saved {
            Saved::Lost => return true,
            // Saved before the first step: every step done since lies between.
            Saved::Start => &self.undo,
            Saved::After(id) => {
                if let Some(k) = self.undo.iter().position(|e| e.id == id) {
                    &self.undo[k + 1..]
                } else if let Some(k) = self.redo.iter().position(|e| e.id == id) {
                    // Undone past the save: the saved step and every one after it.
                    &self.redo[k..]
                } else {
                    return true;
                }
            }
        };
        between
            .iter()
            .any(|e| self.saveable(&e.cmd) || also(&e.cmd))
    }

    /// The file now holds the sheets as they are: the state reached now is the saved one.
    pub fn mark_saved(&mut self) {
        self.mark_saved_at(self.top());
    }

    /// The user may have edited, undone, or branched away while the host was writing.
    /// dirty_with treats an unreachable mark exactly as a lost saved state.
    pub(crate) fn mark_saved_at(&mut self, mark: Saved) {
        self.saved = mark;
        self.noted.push(Noted::Saved);
    }

    /// Undoes the last command and returns it.
    pub fn undo(&mut self, store: &mut dyn AxisStore) -> Option<&Command> {
        let e = self.undo.pop()?;
        apply(store, &e.cmd, false);
        self.noted.push(Noted::Undo(e.id));
        self.redo.push(e);
        self.redo.last().map(|e| &e.cmd)
    }

    /// What Undo would undo now, for the menu ("X range of 2 linked graphs").
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.cmd.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.cmd.label.as_str())
    }

    /// Gives every tree row the commands name (graphs of axis changes, books of sheet
    /// changes) its number after the tree changed: `map` takes the old number to the new.
    pub fn renumber(&mut self, map: &mut dyn FnMut(usize) -> usize) {
        for e in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            let c = &mut e.cmd;
            for ch in &mut c.changes {
                ch.axis.graph = map(ch.axis.graph);
            }
            if let Some(s) = &mut c.sheet {
                s.book_row = map(s.book_row);
            }
            if let Some(s) = &mut c.style {
                s.graph = map(s.graph);
            }
        }
    }

    pub fn redo(&mut self, store: &mut dyn AxisStore) -> Option<&Command> {
        let e = self.redo.pop()?;
        apply(store, &e.cmd, true);
        self.noted.push(Noted::Redo(e.id));
        self.undo.push(e);
        self.undo.last().map(|e| &e.cmd)
    }
}

fn is_log(s: Scale) -> bool {
    matches!(s, Scale::Log10 | Scale::Ln | Scale::Log2)
}

/// Whether `axis` can be drawn. The reason is written for the person who typed the value.
pub fn validate(axis: &Axis) -> Result<(), String> {
    let (a, b) = (axis.from, axis.to);
    if !a.is_finite() || !b.is_finite() {
        return Err("From and To must be finite numbers".into());
    }
    if a == b {
        return Err("From and To are equal: the axis would have no length".into());
    }
    if is_log(axis.scale) && (a <= 0.0 || b <= 0.0) {
        return Err(format!(
            "A log scale cannot show {} to {}: From and To must be above 0",
            number(a),
            number(b)
        ));
    }
    if axis.scale == Scale::Reciprocal && a.min(b) <= 0.0 && a.max(b) >= 0.0 {
        return Err("A 1/x scale cannot include 0".into());
    }
    if let Some(s) = axis.major_step
        && !(s.is_finite() && s > 0.0)
    {
        return Err("Major step must be a number above 0, or Auto".into());
    }
    if axis.minor_count > 100 {
        return Err("Minor ticks must be 100 or fewer".into());
    }

    // Whatever the plot crate still refuses (a break the new range leaves outside, a step
    // that makes too many ticks) is refused here too, in its words.
    AxisMap::new(axis, 100.0).map_err(|e| e.to_string())?;
    exodus_plot::ticks(
        axis.scale,
        axis.from,
        axis.to,
        axis.major_step,
        axis.minor_count,
        6,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A number as typed: the fixed format, no locale (a comma is not a decimal point). A leading
/// `+`, surrounding spaces and the minus sign U+2212 are accepted.
pub fn parse_number(s: &str) -> Result<f64, String> {
    let t = s.trim().replace('\u{2212}', "-");
    let t = t.strip_prefix('+').unwrap_or(&t);
    if t.is_empty() {
        return Err("Type a number".into());
    }
    if t.contains(',') {
        return Err(format!("{s:?} is not a number: use a point for decimals"));
    }
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => Err(format!("{:?} is not a number", s.trim())),
    }
}

/// From or To as typed: on an axis labelled with dates also a date, `yyyy/m/d [hh:mm[:ss]]`
/// (`dates.rs`), stored as Origin's day number.
fn parse_bound(axis: &Axis, text: &str) -> Result<f64, String> {
    if crate::dates::is_date_axis(axis)
        && let Some(v) = crate::dates::parse(text)
    {
        return Ok(v);
    }
    parse_number(text).map_err(|e| {
        if crate::dates::is_date_axis(axis) {
            crate::dates::not_a_date(text)
                .unwrap_or_else(|| format!("{e}; a date is typed as 2023/9/1 or 2023/9/1 12:30"))
        } else {
            e
        }
    })
}

/// From or To as a field shows it: a date on a date axis when the date gives the value back bit
/// for bit, else the number.
fn bound_text(axis: &Axis, v: f64) -> String {
    if crate::dates::is_date_axis(axis)
        && let Some(d) = crate::dates::format(v)
        && crate::dates::parse(&d).map(f64::to_bits) == Some(v.to_bits())
    {
        return d;
    }
    number(v)
}

/// The text a field starts editing with.
pub fn field_text(axis: &Axis, f: Field) -> String {
    match f {
        Field::From => bound_text(axis, axis.from),
        Field::To => bound_text(axis, axis.to),
        Field::MajorStep => axis.major_step.map_or_else(|| "Auto".into(), number),
        Field::MinorTicks => axis.minor_count.to_string(),
        Field::Title => axis.title.clone(),
    }
}

/// `axis` with field `f` set from `text`, or why `text` cannot go there. The result is
/// validated as a whole: From typed above a log axis's To is fine, a log range down to 0 not.
pub fn with_field(axis: &Axis, f: Field, text: &str) -> Result<Axis, String> {
    let mut a = axis.clone();
    match f {
        Field::From => a.from = parse_bound(axis, text)?,
        Field::To => a.to = parse_bound(axis, text)?,
        Field::MajorStep => {
            let t = text.trim();
            a.major_step = if t.is_empty() || t.eq_ignore_ascii_case("auto") {
                None
            } else {
                Some(parse_number(t)?)
            };
            // A log axis over two decades or more puts its majors on powers and passes the
            // step by, so the plot crate's tick count limit never sees it. A typed step is held
            // to that limit as on a linear axis, in the axis's units, as a shorter log axis
            // uses it. Only a typed one: a file's own step is drawn as Origin left it.
            if is_log(a.scale)
                && let Some(s) = a.major_step
                && s.is_finite()
                && s > 0.0
            {
                exodus_plot::ticks(Scale::Linear, a.from, a.to, Some(s), 0, 6).map_err(|e| {
                    let why = match e {
                        exodus_plot::PlotError::TooManyTicks { count } => {
                            format!("it would give about {} ticks", number(count))
                        }
                        e => e.to_string(),
                    };
                    format!(
                        "Major step {} on this log axis from {} to {}: {why}. Type a larger step, or Auto",
                        number(s),
                        number(a.from),
                        number(a.to)
                    )
                })?;
            }
        }
        Field::MinorTicks => {
            let t = text.trim();
            a.minor_count = t
                .parse::<u32>()
                .map_err(|_| format!("{t:?} is not a whole number of ticks"))?;
        }
        Field::Title => a.title = text.to_string(),
    }
    validate(&a)?;
    Ok(a)
}

pub fn with_scale(axis: &Axis, scale: Scale) -> Result<Axis, String> {
    let a = Axis {
        scale,
        ..axis.clone()
    };
    validate(&a)?;
    Ok(a)
}

/// The command that sets axis `id` to `after`. When it is the X axis of a graph in `linked`,
/// its range also goes to the X axis of every layer of the other linked graphs, in the same
/// command; if any of them cannot take it, nothing changes and the reason names that graph.
pub fn command(
    store: &dyn AxisRead,
    id: AxisId,
    after: Axis,
    linked: &BTreeSet<usize>,
    names: &dyn Fn(usize) -> String,
    label: &str,
) -> Result<Command, String> {
    let before = store
        .axis(id)
        .cloned()
        .ok_or_else(|| "The axis is no longer there".to_string())?;
    let range_moved = before.from != after.from || before.to != after.to;
    let mut changes = vec![Change {
        axis: id,
        before,
        after: after.clone(),
    }];
    if id.kind == AxisKind::X && range_moved && linked.contains(&id.graph) {
        for &g in linked.iter().filter(|&&g| g != id.graph) {
            for layer in 0..store.layers(g) {
                let other = AxisId {
                    graph: g,
                    layer,
                    kind: AxisKind::X,
                };
                let Some(b) = store.axis(other) else { continue };
                let a = Axis {
                    from: after.from,
                    to: after.to,
                    ..b.clone()
                };
                validate(&a).map_err(|e| format!("Linked {}: {e}", names(g)))?;
                if a != *b {
                    changes.push(Change {
                        axis: other,
                        before: b.clone(),
                        after: a,
                    });
                }
            }
        }
    }
    // Layers that share the X axis follow it: the right axis of a double Y graph, panels.
    if id.kind == AxisKind::X {
        for layer in store.x_family(id) {
            let other = AxisId { layer, ..id };
            if changes.iter().any(|c| c.axis == other) {
                continue;
            }
            let Some(b) = store.axis(other) else { continue };
            let a = Axis {
                from: after.from,
                to: after.to,
                scale: after.scale,
                major_step: after.major_step,
                ..b.clone()
            };
            if a != *b {
                changes.push(Change {
                    axis: other,
                    before: b.clone(),
                    after: a,
                });
            }
        }
    }
    let mut cmd = Command {
        tree: None,
        label: label.to_string(),
        changes,
        fit: None,
        sheet: None,
        graph: None,
        style: None,
    };
    let n = cmd.graphs().len();
    if n > 1 {
        cmd.label = format!("{label} of {n} linked graphs");
    }
    Ok(cmd)
}

/// The command that sets the X and Y axis of one layer at once (a zoom rectangle, a reset to
/// the file's ranges): one undoable step, the X range carried to linked graphs as in
/// [`command`]. Either axis that cannot take its range refuses the whole command.
pub fn command_xy(
    store: &dyn AxisRead,
    x: (AxisId, Axis),
    y: (AxisId, Axis),
    linked: &BTreeSet<usize>,
    names: &dyn Fn(usize) -> String,
    label: &str,
) -> Result<Command, String> {
    validate(&x.1).map_err(|e| format!("X: {e}"))?;
    validate(&y.1).map_err(|e| format!("Y: {e}"))?;
    let cx = command(store, x.0, x.1, linked, names, label)?;
    let cy = command(store, y.0, y.1, &BTreeSet::new(), names, label)?;
    let mut cmd = Command {
        tree: None,
        label: label.to_string(),
        changes: cx
            .changes
            .into_iter()
            .chain(cy.changes)
            .filter(|c| c.before != c.after)
            .collect(),
        fit: None,
        sheet: None,
        graph: None,
        style: None,
    };
    let n = cmd.graphs().len();
    if n > 1 {
        cmd.label = format!("{label} of {n} linked graphs");
    }
    Ok(cmd)
}

/// The range of `axis` between fractions `t0` and `t1` of its line (0 at `from`, 1 at `to`,
/// in either order), in the axis's direction and on its scale, rounded to about three
/// significant digits of the new span. `None` when a rectangle cannot set it: a probability
/// scale, or an axis with a break.
pub fn zoom_range(axis: &Axis, t0: f64, t1: f64) -> Option<(f64, f64)> {
    if !axis.breaks.is_empty() || !(t0.is_finite() && t1.is_finite()) {
        return None;
    }
    let s = axis.scale;
    let (f0, f1) = (transform(s, axis.from)?, transform(s, axis.to)?);
    let (lo, hi) = (t0.min(t1), t0.max(t1));
    let a = untransform(s, f0 + lo * (f1 - f0))?;
    let b = untransform(s, f0 + hi * (f1 - f0))?;
    let (ta, tb) = if is_log(s) {
        (tidy_log(a), tidy_log(b))
    } else {
        let span = (b - a).abs();
        (tidy(a, span), tidy(b, span))
    };
    // Rounding must never make the range empty: then the exact values stay.
    Some(if ta == tb { (a, b) } else { (ta, tb) })
}

/// Which end of an axis a handle moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// The `from` end (where the axis line starts).
    From,
    To,
}

/// `v` rounded to about three significant digits of `span`, so a dragged range reads 523, not
/// 523.4517. Rounding never reaches the other end: a zero span leaves `v` alone.
fn tidy(v: f64, span: f64) -> f64 {
    if !(span.is_finite() && span > 0.0) || v == 0.0 {
        return v;
    }
    let step = 10f64.powf(span.log10().floor() - 2.0);
    let r = (v / step).round() * step;
    // Printing goes through the fixed number format, so only the float noise needs removing.
    format!("{r:.12e}").parse().unwrap_or(r)
}

fn untransform(scale: Scale, t: f64) -> Option<f64> {
    let v = match scale {
        Scale::Linear => t,
        Scale::Log10 | Scale::Ln | Scale::Log2 => t.exp(),
        Scale::Reciprocal => 1.0 / t,
        Scale::Probability => return None,
    };
    v.is_finite().then_some(v)
}

/// The range after the `end` handle of an axis was dragged to fraction `t` of the axis line
/// (0 at `from`, 1 at `to`): the value that was at the end now sits under the pointer and the
/// other end stays. Pulling the end handle inwards (t < 1) zooms out, outwards zooms in.
/// `None` when the scale cannot be dragged; `t` is kept away from the fixed end.
pub fn drag_range(axis: &Axis, end: End, t: f64) -> Option<(f64, f64)> {
    let s = axis.scale;
    let (f0, t0) = (transform(s, axis.from)?, transform(s, axis.to)?);
    match end {
        End::To => {
            let t = t.max(0.08);
            let to = untransform(s, f0 + (t0 - f0) / t)?;
            let span = (to - axis.from).abs();
            let to = if is_log(s) {
                tidy_log(to)
            } else {
                tidy(to, span)
            };
            Some((axis.from, to))
        }
        End::From => {
            let t = t.min(0.92);
            let from = untransform(s, (f0 - t * t0) / (1.0 - t))?;
            let span = (axis.to - from).abs();
            let from = if is_log(s) {
                tidy_log(from)
            } else {
                tidy(from, span)
            };
            Some((from, axis.to))
        }
    }
}

/// Three significant digits of a positive value.
fn tidy_log(v: f64) -> f64 {
    if !(v.is_finite() && v > 0.0) {
        return v;
    }
    tidy(v, 10f64.powf(v.log10().floor()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Map(HashMap<AxisId, Axis>);

    impl AxisStore for Map {
        fn axis_mut(&mut self, id: AxisId) -> Option<&mut Axis> {
            self.0.get_mut(&id)
        }
    }

    impl AxisRead for Map {
        fn axis(&self, id: AxisId) -> Option<&Axis> {
            self.0.get(&id)
        }
        fn layers(&self, graph: usize) -> usize {
            self.0
                .keys()
                .filter(|k| k.graph == graph)
                .map(|k| k.layer + 1)
                .max()
                .unwrap_or(0)
        }
    }

    fn x(graph: usize) -> AxisId {
        AxisId {
            graph,
            layer: 0,
            kind: AxisKind::X,
        }
    }

    fn axis(from: f64, to: f64) -> Axis {
        Axis {
            from,
            to,
            ..Axis::default()
        }
    }

    #[test]
    fn a_major_step_too_small_for_a_log_axis_is_refused() {
        let log = Axis {
            scale: Scale::Log10,
            ..axis(0.01, 10.0)
        };
        let e = with_field(&log, Field::MajorStep, "1e-300").unwrap_err();
        assert!(e.contains("ticks"), "{e}");
        assert!(with_field(&log, Field::MajorStep, "1").is_ok());
        assert!(with_field(&log, Field::MajorStep, "Auto").is_ok());
    }

    fn store() -> Map {
        let mut m = Map::default();
        m.0.insert(x(1), axis(0.0, 10.0));
        m.0.insert(x(2), axis(0.0, 12.0));
        m.0.insert(
            AxisId {
                kind: AxisKind::Y,
                ..x(2)
            },
            axis(0.0, 1.0),
        );
        m.0.insert(AxisId { layer: 1, ..x(2) }, axis(0.0, 5.0));
        m.0.insert(x(3), axis(1.0, 1000.0));
        m
    }

    fn name(g: usize) -> String {
        format!("Graph{g}")
    }

    #[test]
    fn undo_and_redo_restore_exactly() {
        let mut s = store();
        let mut h = History::default();
        let after = with_field(&s.0[&x(1)], Field::To, "20").unwrap();
        let cmd = command(&s, x(1), after, &BTreeSet::new(), &name, "X range").unwrap();
        h.run(&mut s, cmd);
        assert_eq!(s.0[&x(1)].to, 20.0);
        let after = with_field(&s.0[&x(1)], Field::Title, "Time (ns)").unwrap();
        let cmd = command(&s, x(1), after, &BTreeSet::new(), &name, "X title").unwrap();
        h.run(&mut s, cmd);
        assert_eq!(h.undo(&mut s).unwrap().label, "X title");
        assert_eq!(s.0[&x(1)].title, "");
        assert_eq!(h.undo(&mut s).unwrap().label, "X range");
        assert_eq!(s.0[&x(1)], axis(0.0, 10.0));
        assert!(h.undo(&mut s).is_none());
        h.redo(&mut s);
        assert_eq!(s.0[&x(1)].to, 20.0);
        // A new command drops what could be redone.
        let after = with_field(&s.0[&x(1)], Field::From, "-5").unwrap();
        let cmd = command(&s, x(1), after, &BTreeSet::new(), &name, "X range").unwrap();
        h.run(&mut s, cmd);
        assert!(h.redo(&mut s).is_none());
    }

    fn sheet_step(label: &str) -> Command {
        use crate::sheetedit::{Meta, Op, SheetChange};
        Command {
            tree: None,
            label: label.into(),
            changes: Vec::new(),
            fit: None,
            sheet: Some(Box::new(SheetChange {
                book_row: 0,
                sheet: 0,
                book_id: exodus_model::WindowId(1),
                book: "Book1".into(),
                sheet_name: "Sheet1".into(),
                ops: vec![Op::Meta {
                    col: 0,
                    old: Meta::default(),
                    new: Meta {
                        units: label.into(),
                        ..Meta::default()
                    },
                }],
                new_sheet: None,
            })),
            graph: None,
            style: None,
        }
    }

    fn axis_step(s: &Map, to: &str) -> Command {
        let after = with_field(&s.0[&x(1)], Field::To, to).unwrap();
        command(s, x(1), after, &BTreeSet::new(), &name, "X range").unwrap()
    }

    #[test]
    fn only_sheet_steps_make_the_document_dirty() {
        let mut s = store();
        let mut h = History::default();
        assert!(!h.dirty());
        // An axis is not written into the file: not dirty, but it is a change Save leaves.
        let c = axis_step(&s, "20");
        h.run(&mut s, c);
        assert!(!h.dirty());
        assert!(h.any_done(|c| !c.changes.is_empty()));
        h.record(sheet_step("a"));
        assert!(h.dirty());
        h.undo(&mut s);
        assert!(!h.dirty());
        h.redo(&mut s);
        assert!(h.dirty());
    }

    #[test]
    fn dirty_follows_undo_and_redo_across_a_save() {
        let mut s = store();
        let mut h = History::default();
        h.record(sheet_step("a"));
        h.record(sheet_step("b"));
        h.mark_saved();
        assert!(!h.dirty());
        // Undoing past the save is unsaved; redoing back to it is saved again.
        h.undo(&mut s);
        assert!(h.dirty());
        h.redo(&mut s);
        assert!(!h.dirty());
        // A graph step after the save leaves the sheets as saved.
        let c = axis_step(&s, "30");
        h.run(&mut s, c);
        assert!(!h.dirty());
        h.record(sheet_step("c"));
        assert!(h.dirty());
        h.undo(&mut s);
        assert!(!h.dirty());
        // Undo the axis and b, then a new sheet step: the saved state cannot come back.
        h.undo(&mut s);
        h.undo(&mut s);
        assert!(h.dirty());
        h.record(sheet_step("d"));
        assert!(h.dirty());
        h.undo(&mut s);
        assert!(
            h.dirty(),
            "after d is undone the sheets are as after a, not as saved"
        );
        h.mark_saved();
        assert!(!h.dirty());
    }

    #[test]
    fn a_change_to_a_sheet_the_file_lacks_is_not_saved_nor_cleared_by_a_save() {
        let mut s = store();
        let mut h = History::default();
        h.set_file_sheets(BTreeSet::from([(
            exodus_model::WindowId(1),
            "Sheet1".to_string(),
        )]));
        // A cell of a fit's curve book: Save does not write it, so it never counts as saved.
        let mut fit = sheet_step("curve");
        if let Some(c) = fit.sheet.as_mut() {
            c.book = "FitCurve1".into();
            c.book_id = exodus_model::WindowId(9);
        }
        h.record(fit);
        assert!(!h.dirty());
        assert!(h.has_unwritten_sheet_change());
        h.mark_saved();
        assert!(h.has_unwritten_sheet_change());
        h.record(sheet_step("a"));
        assert!(h.dirty());
        h.undo(&mut s);
        h.undo(&mut s);
        assert!(!h.has_unwritten_sheet_change());
    }

    #[test]
    fn axis_steps_of_the_files_graphs_count_as_unsaved() {
        let mut s = store();
        let mut h = History::default();
        let file_axes = |c: &Command| !c.changes.is_empty();
        h.record(sheet_step("a"));
        let c = axis_step(&s, "30");
        h.run(&mut s, c);
        assert!(h.dirty_with(&file_axes));
        h.mark_saved();
        assert!(!h.dirty_with(&file_axes));
        // The saved axis step undone: the sheets are as saved, the file's axis is not.
        h.undo(&mut s);
        assert!(!h.dirty());
        assert!(h.dirty_with(&file_axes));
        // Replaced by another: the saved state cannot be reached again, so it is unsaved.
        let c = axis_step(&s, "40");
        h.run(&mut s, c);
        assert!(h.dirty());
    }

    #[test]
    fn invalid_input_is_refused_with_a_reason() {
        let a = axis(0.0, 10.0);
        assert!(
            with_field(&a, Field::To, "0")
                .unwrap_err()
                .contains("equal")
        );
        assert!(
            with_scale(&a, Scale::Log10)
                .unwrap_err()
                .contains("above 0")
        );
        assert!(
            with_field(&a, Field::To, "1,5")
                .unwrap_err()
                .contains("point")
        );
        assert!(with_field(&a, Field::From, "abc").is_err());
        assert!(with_field(&a, Field::MajorStep, "-1").is_err());
        assert!(with_field(&a, Field::MinorTicks, "2.5").is_err());
        let log = Axis {
            scale: Scale::Log10,
            ..axis(1.0, 100.0)
        };
        assert!(with_field(&log, Field::From, "0").is_err());
        assert_eq!(with_field(&log, Field::From, "0.1").unwrap().from, 0.1);
        assert_eq!(
            with_field(&a, Field::MajorStep, " auto ")
                .unwrap()
                .major_step,
            None
        );
        assert_eq!(with_field(&a, Field::From, "\u{2212}2").unwrap().from, -2.0);
        // Nothing is clamped: the value either goes in as typed or not at all.
        assert_eq!(with_field(&a, Field::To, "1e6").unwrap().to, 1e6);
    }

    #[test]
    fn a_linked_range_moves_every_linked_x_in_one_command() {
        let mut s = store();
        let mut h = History::default();
        let linked = BTreeSet::from([1, 2]);
        let after = with_field(&s.0[&x(1)], Field::To, "4").unwrap();
        let cmd = command(&s, x(1), after, &linked, &name, "X range").unwrap();
        // Graph 1, and both layers of graph 2; not its Y, not unlinked graph 3.
        assert_eq!(cmd.changes.len(), 3);
        assert_eq!(cmd.graphs(), vec![1, 2]);
        assert_eq!(cmd.label, "X range of 2 linked graphs");
        h.run(&mut s, cmd);
        assert_eq!(s.0[&x(2)].to, 4.0);
        assert_eq!(s.0[&AxisId { layer: 1, ..x(2) }].to, 4.0);
        assert_eq!(
            s.0[&AxisId {
                kind: AxisKind::Y,
                ..x(2)
            }]
                .to,
            1.0
        );
        assert_eq!(s.0[&x(3)].to, 1000.0);
        h.undo(&mut s);
        assert_eq!(s.0[&x(2)].to, 12.0);
        assert_eq!(s.0[&AxisId { layer: 1, ..x(2) }].to, 5.0);
        // A title is not a range: it stays with its graph.
        let after = with_field(&s.0[&x(1)], Field::Title, "t").unwrap();
        let cmd = command(&s, x(1), after, &linked, &name, "X title").unwrap();
        assert_eq!(cmd.changes.len(), 1);
    }

    #[test]
    fn a_linked_graph_that_cannot_take_the_range_stops_the_command() {
        let mut s = store();
        s.0.get_mut(&x(3)).unwrap().scale = Scale::Log10;
        let linked = BTreeSet::from([1, 3]);
        let after = with_field(&s.0[&x(1)], Field::From, "-1").unwrap();
        let err = command(&s, x(1), after, &linked, &name, "X range").unwrap_err();
        assert!(err.starts_with("Linked Graph3"), "{err}");
    }

    #[test]
    fn a_zoom_rectangle_sets_both_ranges_in_one_command() {
        let mut s = store();
        let y2 = AxisId {
            kind: AxisKind::Y,
            ..x(2)
        };
        // Graph 2's X from 3 to 6 of its 0..12, its Y from 0.25 to 0.5 (a band drawn from the
        // top down gives the fractions in the other order).
        let (xf, xt) = zoom_range(&s.0[&x(2)], 0.25, 0.5).unwrap();
        let (yf, yt) = zoom_range(&s.0[&y2], 0.5, 0.25).unwrap();
        assert_eq!((xf, xt, yf, yt), (3.0, 6.0, 0.25, 0.5));
        let ax = Axis {
            from: xf,
            to: xt,
            ..s.0[&x(2)].clone()
        };
        let ay = Axis {
            from: yf,
            to: yt,
            ..s.0[&y2].clone()
        };
        let linked = BTreeSet::from([1, 2]);
        let cmd = command_xy(&s, (x(2), ax), (y2, ay), &linked, &name, "X and Y range").unwrap();
        assert_eq!(cmd.label, "X and Y range of 2 linked graphs");
        let mut h = History::default();
        h.run(&mut s, cmd);
        assert_eq!(h.undo_label(), Some("X and Y range of 2 linked graphs"));
        assert_eq!((s.0[&x(1)].from, s.0[&x(1)].to), (3.0, 6.0));
        assert_eq!(s.0[&y2].to, 0.5);
        h.undo(&mut s);
        assert_eq!(s.0[&x(1)], axis(0.0, 10.0));
        assert_eq!(s.0[&y2], axis(0.0, 1.0));
        assert_eq!(h.redo_label(), Some("X and Y range of 2 linked graphs"));
    }

    #[test]
    fn a_zoom_keeps_direction_and_scale() {
        // A reversed axis stays reversed.
        assert_eq!(zoom_range(&axis(10.0, 0.0), 0.0, 0.5).unwrap(), (10.0, 5.0));
        // Log: the middle of 1..100 is 10.
        let log = Axis {
            scale: Scale::Log10,
            ..axis(1.0, 100.0)
        };
        assert_eq!(zoom_range(&log, 0.0, 0.5).unwrap(), (1.0, 10.0));
        let (a, b) = zoom_range(&axis(0.0, 600.0), 0.1234567, 0.4567891).unwrap();
        assert_eq!((a, b), (74.0, 274.0));
        let prob = Axis {
            scale: Scale::Probability,
            ..axis(1.0, 99.0)
        };
        assert_eq!(zoom_range(&prob, 0.2, 0.4), None);
        assert_eq!(zoom_range(&axis(0.0, 1.0), f64::NAN, 0.4), None);
    }

    #[test]
    fn dragging_an_end_keeps_the_other_and_tidies() {
        let a = axis(0.0, 600.0);
        // The 600 end pulled to the middle: 600 now sits half way, so the axis ends at 1200.
        assert_eq!(drag_range(&a, End::To, 0.5), Some((0.0, 1200.0)));
        assert_eq!(drag_range(&a, End::To, 1.5), Some((0.0, 400.0)));
        let (from, to) = drag_range(&a, End::From, 0.25).unwrap();
        assert_eq!(to, 600.0);
        assert_eq!(from, -200.0);
        // Rounded to three digits of the span.
        let (_, to) = drag_range(&a, End::To, 0.7).unwrap();
        assert_eq!(to, 857.0);
        // Log: the drag works in decades.
        let log = Axis {
            scale: Scale::Log10,
            ..axis(1.0, 100.0)
        };
        let (_, to) = drag_range(&log, End::To, 0.5).unwrap();
        assert_eq!(to, 10000.0);
        // The pointer on the fixed end does not divide by zero.
        assert!(drag_range(&a, End::To, 0.0).unwrap().1.is_finite());
        let prob = Axis {
            scale: Scale::Probability,
            ..axis(1.0, 99.0)
        };
        assert_eq!(drag_range(&prob, End::To, 0.5), None);
    }

    #[test]
    fn a_date_axis_takes_dates_in_from_and_to() {
        let mut axis = Axis {
            from: 2_460_152.0,
            to: 2_460_155.5,
            ..Axis::default()
        };
        axis.format.notation = exodus_model::Notation::DateYearMonthDay;
        assert_eq!(field_text(&axis, Field::From), "2023/7/27");
        assert_eq!(field_text(&axis, Field::To), "2023/7/30 12:00");
        let a = with_field(&axis, Field::To, "2023/8/1 06:00").unwrap();
        assert_eq!(a.to, 2_460_157.25);
        // A number still goes in; text that is neither says how a date is typed.
        assert_eq!(
            with_field(&axis, Field::From, "2460150").unwrap().from,
            2_460_150.0
        );
        let e = with_field(&axis, Field::From, "July").unwrap_err();
        assert!(e.contains("2023/9/1"), "{e}");
        // On a plain axis a date is not a number.
        axis.format.notation = exodus_model::Notation::Auto;
        assert!(with_field(&axis, Field::From, "2023/7/27").is_err());
    }
}
