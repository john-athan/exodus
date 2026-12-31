//! Changes of the project's structure from the window: rename in place, move, new, duplicate
//! and delete, the text of a note, and the window's properties. Each change is written into the
//! file's bytes at once (`exodus_opj::apply_tree_edit`, read back and verified there), the view
//! is read again from them, and Undo puts the bytes back. Save writes them to disk.

use std::collections::BTreeMap;
use std::rc::Rc;

use exodus_model::{Folder, Window, WindowId};
use exodus_opj::{TreeEdit, WindowProperties};
use exodus_scene::{HAlign, Point, Rect, TextMetrics};
use exodus_shell::{Cursor, Modifiers};

use crate::ctxmenu::{Items, MenuCmd, MenuItem};
use crate::layout;
use crate::paint::Painter;
use crate::rows::{self, Kind};
use crate::saveview::SaveSheet;
use crate::selection::Selection;
use crate::session::{self, Session};
use crate::studio::rect;
use crate::textedit::{Outcome, TextEdit};
use crate::treejob::{Ctx, Loaded, Made};
use crate::view::Viewer;

const KEY_RETURN: u16 = 36;
const KEY_ENTER: u16 = 76;
const KEY_BACKSPACE: u16 = 51;
const KEY_DELETE: u16 = 117;
const KEY_UP: u16 = 126;
const KEY_DOWN: u16 = 125;

/// How the tree lists the windows of a folder. A view setting: the file keeps its order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    File,
    Name,
    Kind,
    Date,
}

/// An item of the tree's and the sheets' menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeCmd {
    Rename(usize),
    ShortName(usize),
    Duplicate(usize),
    Delete(usize),
    /// A window or an empty folder into the folder at the second row.
    MoveTo(usize, usize),
    NewFolder(usize),
    NewBook(usize),
    NewNote(usize),
    EditNote(usize),
    RenameSheet(usize, usize),
    DuplicateSheet(usize, usize),
    DeleteSheet(usize, usize),
    InsertSheet(usize),
    Sort(Sort),
}

/// What a name being typed will name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Naming {
    Long(usize),
    Short(usize),
    Folder(usize),
    Sheet(usize, usize),
}

impl Naming {
    fn row(self) -> usize {
        match self {
            Naming::Long(r) | Naming::Short(r) | Naming::Folder(r) | Naming::Sheet(r, _) => r,
        }
    }
}

pub struct NameField {
    pub target: Naming,
    pub edit: TextEdit,
}

pub struct NoteField {
    pub row: usize,
    pub edit: TextEdit,
}

/// The file's bytes before and after a change, and the windows whose id changed with it.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeChange {
    pub before: Rc<Vec<u8>>,
    pub after: Rc<Vec<u8>>,
    /// Ids of the window as it was to those of `after`.
    pub ids: BTreeMap<WindowId, Option<WindowId>>,
    /// The other way, to those of `before`.
    pub back: BTreeMap<WindowId, Option<WindowId>>,
    /// The edit as the crash journal keeps it, its windows named before it ran.
    pub record: Result<Vec<u8>, String>,
    /// What the files do not hold, and the names of the graphs made here, before and after.
    pub session: [Session; 2],
    pub created: [Vec<String>; 2],
}

/// A change that was carried out on the bytes and is not yet in the window.
pub struct Prepared {
    label: String,
    flash: String,
    change: TreeChange,
    loaded: Loaded,
}

/// Window properties by the bytes they were read from (address, length, edit count).
type PropsCache = ((usize, usize, u64), BTreeMap<WindowId, WindowProperties>);

#[derive(Default)]
pub struct TreeState {
    pub rename: Option<NameField>,
    pub note: Option<NoteField>,
    /// The last press was on a row of the tree: Return renames it, Backspace deletes it.
    pub focus: Option<usize>,
    pub sort: Sort,
    /// The properties of the file's windows, for the history revision they were read at.
    props: Option<PropsCache>,
    /// The delete the sheet on screen asks about.
    ask: Option<Box<Prepared>>,
    /// The step under way beside the window.
    running: Option<Running>,
    /// The bytes and the window state on the other side of the last step: one parsed copy
    /// beside the one on screen.
    other: Option<(Rc<Vec<u8>>, Loaded)>,
}

/// From this size on a step runs on a thread: below, it is done within a frame or two.
const LARGE: usize = 1 << 20;

struct Running {
    label: String,
    /// Hands the result to the window once it is there.
    poll: Box<dyn FnMut(&mut Viewer) -> bool>,
}

/// A step as the window takes it.
fn prepared(label: &str, made: Made) -> Prepared {
    Prepared {
        label: label.to_string(),
        flash: label.to_string(),
        change: TreeChange {
            before: Rc::new(made.before),
            after: Rc::new(made.after),
            ids: made.ids,
            back: made.back,
            record: made.record,
            session: made.session,
            created: made.created,
        },
        loaded: made.loaded,
    }
}

/// The lines of `text` as the note editor wraps them: character ranges that together hold every
/// character but the line breaks.
fn wrap(text: &str, width: f64, measure: &dyn Fn(&str) -> f64) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut space = None;
    let mut line = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            out.push((start, i));
            start = i + 1;
            line.clear();
            space = None;
            i += 1;
            continue;
        }
        line.push(c);
        if i > start && measure(&line) > width {
            let cut = space.map_or(i, |s| s + 1);
            out.push((start, cut));
            start = cut;
            line = chars[start..=i].iter().collect();
            space = None;
        }
        if c == ' ' {
            space = Some(i);
        }
        i += 1;
    }
    out.push((start, chars.len()));
    out
}

const NOTE_LEFT: f64 = 24.0;
const NOTE_TOP: f64 = 28.0;
const NOTE_LINE: f64 = 19.0;

pub(crate) fn plain_error(e: &exodus_opj::Error) -> String {
    let e = e.to_string();
    e.rsplit("edit refused: ").next().unwrap_or(&e).to_string()
}

fn list_names(graphs: &[(WindowId, String)]) -> String {
    let n: Vec<&str> = graphs.iter().map(|g| g.1.as_str()).collect();
    match n.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

fn julian_date(jd: f64) -> String {
    // Julian day to calendar date (Fliegel and Van Flandern).
    let t = (jd + 0.5).floor() as i64;
    let mins = (((jd + 0.5) - (jd + 0.5).floor()) * 1440.0) as i64;
    let mut l = t + 68569;
    let n = 4 * l / 146097;
    l -= (146097 * n + 3) / 4;
    let i = 4000 * (l + 1) / 1461001;
    l = l - 1461 * i / 4 + 31;
    let j = 80 * l / 2447;
    let d = l - 2447 * j / 80;
    l = j / 11;
    let m = j + 2 - 12 * l;
    let y = 100 * (n - 49) + i + l;
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", mins / 60, mins % 60)
}

impl Viewer {
    /// The bytes the project on show was read from: the file, with the structural changes not
    /// yet saved.
    pub fn file_bytes(&self) -> Option<&[u8]> {
        match &self.save.staged {
            Some(b) => Some(b),
            None => self.save.doc.as_ref().map(|d| d.bytes.as_slice()),
        }
    }

    /// Why the structure cannot be changed now.
    fn structure_refusal(&self) -> Option<String> {
        if self.save.doc.is_none() {
            return Some(
                "This project has no file behind it, so its structure cannot change".into(),
            );
        }
        self.saving().then(|| "The file is being saved".into())
    }

    fn refused(&mut self, why: impl Into<String>) {
        self.sheet_warning = Some(why.into());
        self.flash = None;
    }

    /// Carries out one structural change as one undo step, before returning (the crash journal's
    /// replay, tests). `false` when it was refused.
    pub fn restructure(&mut self, op: TreeEdit, label: &str) -> bool {
        match self
            .step_input()
            .and_then(|ctx| ctx.prepare(op))
            .map(|made| prepared(label, made))
        {
            Ok(p) => self.commit(p),
            Err(why) => {
                self.refused(format!("{label} refused: {why}"));
                false
            }
        }
    }

    /// The same for a step a person takes: in a large file it runs beside the window, and
    /// `then` is told when it is done.
    pub fn restructure_then(
        &mut self,
        op: TreeEdit,
        label: &str,
        then: impl FnOnce(&mut Viewer, bool) + 'static,
    ) {
        let label = label.to_string();
        self.prepare_then(op, &label.clone(), move |v, made| {
            let done = match made {
                Ok(p) => v.commit(p),
                Err(why) => {
                    v.refused(format!("{label} refused: {why}"));
                    false
                }
            };
            then(v, done);
        });
    }

    fn prepare_then(
        &mut self,
        op: TreeEdit,
        label: &str,
        then: impl FnOnce(&mut Viewer, Result<Prepared, String>) + 'static,
    ) {
        let ctx = match self.step_input() {
            Ok(c) => c,
            Err(why) => return then(self, Err(why)),
        };
        let name = label.to_string();
        let large = ctx.base.len() >= LARGE;
        self.run(
            label,
            large,
            move || ctx.prepare(op),
            move |v, made| then(v, made.map(|m| prepared(&name, m))),
        );
    }

    /// Copies of what a step reads of the window.
    fn step_input(&mut self) -> Result<Ctx, String> {
        if let Some(why) = self.structure_refusal() {
            return Err(why);
        }
        Ok(Ctx {
            name: self.file.clone(),
            base: self.file_bytes().expect("checked").to_vec(),
            project: self.project.clone(),
            fits: self.fits.clone(),
            computed: self.computed.clone(),
            created: self.newgraph.created.clone(),
            import_unsaved: !self.import.unsaved(&self.project).is_empty(),
            imported: self.import.columns(),
        })
    }

    /// Runs `work` and hands its result to `done`: here, or for a `large` file on a thread
    /// the frame clock looks after. The window shows `label` meanwhile and takes no input
    /// that could change what the step was made from.
    fn run<T: Send + 'static>(
        &mut self,
        label: &str,
        large: bool,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Viewer, T) + 'static,
    ) {
        // Unit tests run everything where it is asked for; the scripts go the thread.
        if cfg!(test) || !large || exodus_model::host::threads() < 2 {
            let out = work();
            return done(self, out);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // The window may be gone by now; then nobody wants the result.
            let _ = tx.send(work());
        });
        let mut done = Some(done);
        self.tree.running = Some(Running {
            label: label.to_string(),
            poll: Box::new(move |v| match rx.try_recv() {
                Ok(out) => {
                    if let Some(f) = done.take() {
                        f(v, out);
                    }
                    true
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => false,
                // The thread died (its panic is on stderr): nothing was changed.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    v.refused("The step failed; nothing was changed");
                    true
                }
            }),
        });
    }

    /// What is being worked on beside the window.
    pub fn tree_running(&self) -> Option<&str> {
        self.tree.running.as_ref().map(|r| r.label.as_str())
    }

    /// Takes a finished step. Returns whether the window has to redraw.
    pub fn tree_poll(&mut self) -> bool {
        let Some(mut r) = self.tree.running.take() else {
            return false;
        };
        if (r.poll)(self) {
            true
        } else {
            self.tree.running = Some(r);
            false
        }
    }

    /// Waits for the step under way (scripts).
    pub fn tree_wait(&mut self) {
        while self.tree.running.is_some() {
            if !self.tree_poll() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// Puts a prepared change into the window and onto the undo stack.
    fn commit(&mut self, p: Prepared) -> bool {
        let Prepared {
            label,
            flash,
            mut change,
            loaded,
        } = p;
        // Where this step starts from the bytes the last one made, the two share them: one
        // copy of the file per step on the undo stack, not two.
        if let Some(staged) = self.save.staged.as_ref().filter(|b| **b == change.before) {
            change.before = staged.clone();
        }
        self.apply_change(&change, true, loaded);
        self.history.record(crate::edit::Command {
            label,
            changes: Vec::new(),
            fit: None,
            sheet: None,
            graph: None,
            style: None,
            tree: Some(Box::new(change)),
        });
        self.flash = Some(flash);
        true
    }

    /// The window state kept from the other side of the last step, if it is this one.
    fn kept(&mut self, bytes: &Rc<Vec<u8>>) -> Option<Loaded> {
        match self.tree.other.take() {
            Some((b, l)) if Rc::ptr_eq(&b, bytes) => Some(l),
            other => {
                self.tree.other = other;
                None
            }
        }
    }

    fn apply_change(&mut self, change: &TreeChange, redo: bool, loaded: Loaded) {
        let k = usize::from(redo);
        let (bytes, ids) = if redo {
            (change.after.clone(), &change.ids)
        } else {
            (change.before.clone(), &change.back)
        };
        // What the window holds now is exactly what Undo (or Redo) comes back to, as long as
        // nothing beside the file went into it: keep that one state, not read it again.
        let left = self.reload(bytes, ids, &change.session[k], loaded);
        self.tree.other = (change.session.iter().all(Session::is_empty)).then(|| {
            (
                if redo { &change.before } else { &change.after }.clone(),
                left,
            )
        });
        self.newgraph.created.clone_from(&change.created[k]);
        self.persist_graphs();
    }

    /// Puts the file back to before (or again after) a structural step.
    pub fn tree_undone(&mut self, change: &TreeChange, redo: bool) {
        let change = change.clone();
        let bytes = if redo { &change.after } else { &change.before };
        if let Some(l) = self.kept(bytes) {
            let flash = self.flash.take();
            self.apply_change(&change, redo, l);
            self.flash = flash;
            return;
        }
        let large = bytes.len() >= LARGE;
        let (name, bytes) = (self.file.clone(), bytes.to_vec());
        let label = if redo { "Redo" } else { "Undo" };
        self.run(
            label,
            large,
            move || Loaded::read(&name, &bytes),
            move |v, loaded| match loaded {
                Ok(l) => {
                    let flash = v.flash.take();
                    v.apply_change(&change, redo, l);
                    v.flash = flash;
                }
                Err(e) => v.refused(e),
            },
        );
    }

    fn sheet_name_of(&self, book: WindowId, sheet: usize) -> String {
        match self.project.root.window(book) {
            Some(Window::Workbook(b)) => b
                .sheets
                .get(sheet)
                .map_or_else(String::new, |s| s.name.clone()),
            _ => String::new(),
        }
    }

    /// The graphs that plot `book` (its sheet `sheet`), the fits' own windows aside.
    fn plotting(&self, book: WindowId, sheet: Option<&str>) -> Vec<(WindowId, String)> {
        self.project
            .root
            .all_windows()
            .into_iter()
            .filter_map(|w| match w {
                Window::Graph(g) => Some(g),
                _ => None,
            })
            .filter(|g| {
                let mut hit = false;
                (*g).clone().refs_mut(&mut |r| {
                    hit |= r.book_id == book && sheet.is_none_or(|s| r.sheet == s);
                });
                hit && !(0..self.rows.len()).any(|i| {
                    self.window_id(i) == g.id
                        && self.fits.folder.is_some_and(|fi| {
                            !self.fits.records.is_empty() && self.rows[i].path.first() == Some(&fi)
                        })
                })
            })
            .map(|g| (g.id, g.name.clone()))
            .collect()
    }

    /// Deletes a window or a sheet. What graphs plot is not taken from under them: the
    /// person is asked to take the graphs along, where each can be deleted.
    fn delete(&mut self, book: WindowId, sheet: Option<usize>, what: &str, op: TreeEdit) {
        let label = format!("Delete {what}");
        let sheet = sheet.map(|k| self.sheet_name_of(book, k));
        let graphs = self.plotting(book, sheet.as_deref());
        if graphs.is_empty() {
            // A graph's fit workbooks stay in the file.
            let kept = self.fit_books_of(&[book]);
            let said = match kept {
                Some(k) => format!("Deleted {what}. {k} Cmd-Z brings it back"),
                None => format!("Deleted {what}. Cmd-Z brings it back"),
            };
            self.restructure_then(op, &label, move |v, done| {
                if done {
                    v.flash = Some(said);
                }
            });
            return;
        }
        let named = list_names(&graphs);
        let n = graphs.len();
        let all = TreeEdit::DeleteWithGraphs {
            graphs: graphs.iter().map(|g| g.0).collect(),
            target: Box::new(op),
        };
        let with = crate::draw::plural(n, "graph", "graphs");
        let kept = self.fit_books_of(&graphs.iter().map(|g| g.0).collect::<Vec<_>>());
        let what = what.to_string();
        let whole = format!("{label} with {with}");
        self.prepare_then(all, &whole, move |v, made| match made {
            Ok(mut p) => {
                p.flash = format!("Deleted {what} and {with}. Cmd-Z brings them back");
                v.tree.ask = Some(Box::new(p));
                v.save.sheet = Some(SaveSheet::DeleteGraphs {
                    what,
                    graphs: named,
                    count: n,
                    kept,
                });
            }
            Err(why) => v.refused(format!(
                "{label} refused: {named} {} it, and they cannot all be deleted with it: {why}",
                if n == 1 { "plots" } else { "plot" }
            )),
        });
    }

    /// What becomes of the fit workbooks of the graphs among `ids`, in a sentence.
    fn fit_books_of(&self, ids: &[WindowId]) -> Option<String> {
        let books: Vec<&str> = self
            .fits
            .records
            .iter()
            .filter(|r| ids.contains(&r.target.graph_id))
            .map(|r| r.curve_book.as_str())
            .collect();
        let (noun, verb, its) = match books.len() {
            0 => return None,
            1 => ("The workbook", "stays", "its fit is"),
            _ => ("The workbooks", "stay", "their fits are"),
        };
        Some(format!(
            "{noun} {} {verb} in the file with the saved numbers, but {its} no longer live.",
            books.join(", ")
        ))
    }

    /// The answer to the delete question.
    pub fn answer_delete(&mut self, delete: bool) {
        if let Some(p) = self.tree.ask.take()
            && delete
        {
            self.commit(*p);
        }
    }

    /// Reads the project again from `bytes` and keeps what is on screen.
    fn reload(
        &mut self,
        bytes: Rc<Vec<u8>>,
        ids: &BTreeMap<WindowId, Option<WindowId>>,
        session: &Session,
        mut fresh: Loaded,
    ) -> Loaded {
        // Folders by their names from the root, windows by id.
        let names = |rows: &[rows::Row], r: usize| -> Vec<String> {
            let path = &rows[r].path;
            (0..=path.len())
                .filter_map(|n| {
                    rows.iter()
                        .find(|x| !x.is_window && x.path == path[..n])
                        .map(|x| x.text.clone())
                })
                .collect()
        };
        let old_ids: Vec<WindowId> = (0..self.rows.len()).map(|r| self.window_id(r)).collect();
        let old_rows = std::mem::take(&mut self.rows);
        let old_folder = std::mem::take(&mut self.folder);
        // The fits are those the file gives back, or the ones put aside.
        let written = self.fits.written;
        let old_fits = std::mem::replace(&mut self.fits, std::mem::take(&mut fresh.fits));
        self.fits.written = written;
        self.fits.linked.clone_from(&old_fits.linked);
        self.fits.next_id = self.fits.next_id.max(written);
        if !fresh.whole {
            session::attach(&mut fresh.project, &mut self.fits, session);
        }
        let old_project = std::mem::replace(&mut self.project, fresh.project);
        self.note_fit_books();
        self.rows = rows::flatten(&self.project);
        let map: Vec<Option<usize>> = (0..old_rows.len())
            .map(|r| {
                if old_rows[r].is_window {
                    let id = *ids.get(&old_ids[r]).unwrap_or(&Some(old_ids[r]));
                    return self.row_of(id?);
                }
                let want = names(&old_rows, r);
                let folders = (0..self.rows.len()).filter(|&i| !self.rows[i].is_window);
                folders
                    .clone()
                    .find(|&i| names(&self.rows, i) == want)
                    .or_else(|| {
                        folders
                            .clone()
                            .find(|&i| self.rows[i].path == old_rows[r].path)
                    })
            })
            .collect();
        use std::mem::replace;
        let left = Loaded {
            project: old_project,
            fits: old_fits,
            reader_warnings: replace(&mut self.reader_warnings, fresh.reader_warnings),
            reader_notes: replace(&mut self.reader_notes, fresh.reader_notes),
            placements: replace(&mut self.placements, fresh.placements),
            hidden0: replace(&mut self.hidden0, fresh.hidden0),
            file_ranges: replace(&mut self.file_ranges, fresh.file_ranges),
            origin: replace(&mut self.origin, fresh.origin),
            computed: replace(&mut self.computed, fresh.computed),
            reports: replace(&mut self.reports, fresh.reports),
            date_cols: replace(&mut self.date_cols, fresh.date_cols),
            whole: true,
        };
        let look = |r: usize| map.get(r).copied().flatten();
        // Folders keep their workspaces under their new paths.
        let folder_map: BTreeMap<Vec<usize>, Vec<usize>> = old_rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.is_window)
            .filter_map(|(i, r)| Some((r.path.clone(), self.rows[look(i)?].path.clone())))
            .collect();
        self.renumber_rows(&look);
        self.shelved = std::mem::take(&mut self.shelved)
            .into_iter()
            .filter_map(|(f, s)| Some((folder_map.get(&f)?.clone(), s)))
            .collect();
        self.other_view = std::mem::take(&mut self.other_view)
            .into_iter()
            .filter_map(|(f, s)| Some((folder_map.get(&f)?.clone(), s)))
            .collect();
        self.folder = folder_map.get(&old_folder).cloned().unwrap_or_default();
        self.history
            .set_file_sheets(crate::save::sheet_names(&self.project));
        self.graphs.clear();
        self.placed.clear();
        self.strip_cache.clear();
        self.strip_shown = None;
        self.sel = Selection::None;
        self.anchor = None;
        self.hover = crate::view::Hover::None;
        self.one_year.borrow_mut().clear();
        self.has_time.borrow_mut().clear();
        self.date_chars.borrow_mut().clear();
        self.data_rev += 1;
        self.save.staged = Some(bytes);
        self.save.axis_pe = None;
        self.save.axis_support.clear();
        self.save.new_numeric = None;
        self.tree.rename = None;
        self.tree.note = None;
        self.tree.focus = None;
        left
    }

    // -- what the tree can name -----------------------------------------------------------------

    fn folder_path(&self, row: usize) -> Option<Vec<usize>> {
        let r = self.rows.get(row)?;
        let mut p = r.path.clone();
        if r.is_window {
            p.pop();
        }
        Some(p)
    }

    fn folder_at(&self, path: &[usize]) -> Option<&Folder> {
        path.iter()
            .try_fold(&self.project.root, |f, &i| f.folders.get(i))
    }

    /// A name of the form `Stem1` that no window (or folder of `parent`) has.
    fn free_name(&self, stem: &str, parent: Option<&[usize]>) -> String {
        let taken: Vec<String> = match parent.and_then(|p| self.folder_at(p)) {
            Some(f) => f.folders.iter().map(|f| f.name.to_lowercase()).collect(),
            None => self
                .project
                .root
                .all_windows()
                .iter()
                .map(|w| w.name().to_lowercase())
                .collect(),
        };
        (1..)
            .map(|n| format!("{stem}{n}"))
            .find(|n| !taken.contains(&n.to_lowercase()))
            .expect("a free name")
    }

    /// Opens the field that names `target`.
    pub fn begin_naming(&mut self, target: Naming) {
        if let Some(why) = self.structure_refusal() {
            self.refused(why);
            return;
        }
        let row = target.row();
        let text = match (target, self.window(row)) {
            (Naming::Long(_), Some(Window::Workbook(b))) => b.label.clone(),
            (Naming::Long(_), Some(Window::Matrix(m))) => m.label.clone(),
            (Naming::Long(_), Some(Window::Graph(g))) => g.label.clone(),
            (Naming::Long(_) | Naming::Short(_), Some(w)) => w.name().to_string(),
            (Naming::Sheet(_, k), Some(Window::Workbook(b))) => {
                let Some(s) = b.sheets.get(k) else { return };
                s.name.clone()
            }
            (Naming::Folder(_), None) if row > 0 => self.rows[row].text.clone(),
            _ => {
                self.refused("That cannot be renamed");
                return;
            }
        };
        // The comments under a long name are not part of it.
        let text = text.split(['\r', '\n']).next().unwrap_or_default();
        self.context_menu = None;
        self.tree.rename = Some(NameField {
            target,
            edit: TextEdit::new(text),
        });
        self.studio.reveal = false;
    }

    /// Writes the typed name. A refused one stays in its field.
    pub fn commit_name(&mut self) -> bool {
        let Some(f) = self.tree.rename.take() else {
            return true;
        };
        let text = f.edit.text.trim().to_string();
        if text == f.edit.original.trim() {
            return true;
        }
        let row = f.target.row();
        let id = self.window_id(row);
        let note = matches!(self.window(row), Some(Window::Note(_)));
        let (op, label) = match f.target {
            Naming::Long(_) if note => (TreeEdit::ShortName { id, name: text }, "Rename note"),
            Naming::Long(_) => (TreeEdit::LongName { id, long: text }, "Rename window"),
            Naming::Short(_) => (TreeEdit::ShortName { id, name: text }, "Change short name"),
            Naming::Folder(_) => {
                let path = self.rows[row].path.clone();
                (TreeEdit::FolderName { path, name: text }, "Rename folder")
            }
            Naming::Sheet(_, sheet) => (
                TreeEdit::SheetName {
                    book: id,
                    sheet,
                    name: text,
                },
                "Rename sheet",
            ),
        };
        // A refused name stays in its field; the answer may come later.
        let refused = std::rc::Rc::new(std::cell::Cell::new(false));
        let told = refused.clone();
        self.restructure_then(op, label, move |v, done| {
            if !done {
                v.tree.rename = Some(f);
                told.set(true);
            }
        });
        !refused.get()
    }

    // -- notes ------------------------------------------------------------------------------------

    pub fn begin_note(&mut self, row: usize) {
        if let Some(why) = self.structure_refusal() {
            self.refused(why);
            return;
        }
        let Some(Window::Note(n)) = self.window(row) else {
            return;
        };
        let text = n.text.replace("\r\n", "\n");
        let mut edit = TextEdit::new(&text);
        edit.multi = true;
        edit.anchor = None;
        self.open_row(row, false);
        self.focus_page();
        self.tree.focus = None;
        self.tree.note = Some(NoteField { row, edit });
        self.flash = Some("Editing the note: Cmd-Return keeps it, Esc drops it".into());
    }

    pub fn commit_note(&mut self) {
        let Some(f) = self.tree.note.take() else {
            return;
        };
        if f.edit.text == f.edit.original {
            return;
        }
        let id = self.window_id(f.row);
        let text = f.edit.text.clone();
        self.restructure_then(
            TreeEdit::NoteText { id, text },
            "Edit note",
            move |v, done| {
                if !done {
                    v.tree.note = Some(f);
                }
            },
        );
    }

    /// The pane that shows the note being edited, and its body.
    fn note_body(&mut self) -> Option<(crate::split::PaneId, Rect)> {
        let row = self.tree.note.as_ref()?.row;
        self.pane_views()
            .into_iter()
            .find(|v| v.tab == Some(row))
            .map(|v| (v.id, v.parts.body))
    }

    fn edit_lines(&self, body: Rect, text: &str) -> Vec<(usize, usize)> {
        let ui = self.ui;
        wrap(text, (body.width - 2.0 * NOTE_LEFT).max(40.0), &|t| {
            ui.width(&crate::paint::sans(
                t,
                13.0,
                false,
                exodus_scene::Color::BLACK,
            ))
        })
    }

    fn text_width(&self, t: &str) -> f64 {
        self.ui.width(&crate::paint::sans(
            t,
            13.0,
            false,
            exodus_scene::Color::BLACK,
        ))
    }

    /// The character of the edited note nearest to `p`.
    fn note_char(&mut self, p: Point) -> Option<usize> {
        let (pane, body) = self.note_body()?;
        let f = self.tree.note.as_ref()?;
        let lines = self.edit_lines(body, &f.edit.text);
        let s = self.report_scroll.get(&pane).copied().unwrap_or(0.0);
        let k = ((p.y - body.y - NOTE_TOP + s) / NOTE_LINE)
            .round()
            .clamp(0.0, (lines.len() - 1) as f64) as usize;
        let (a, b) = lines[k];
        let line: String = f.edit.text.chars().skip(a).take(b - a).collect();
        let x = p.x - body.x - NOTE_LEFT;
        let mut best = (a, f64::MAX);
        for n in 0..=b - a {
            let d = (self.text_width(&line.chars().take(n).collect::<String>()) - x).abs();
            if d < best.1 {
                best = (a + n, d);
            }
        }
        Some(best.0)
    }

    /// Up and down by one wrapped line.
    fn note_move(&mut self, down: bool, shift: bool) {
        let Some((pane, body)) = self.note_body() else {
            return;
        };
        let Some(f) = self.tree.note.as_ref() else {
            return;
        };
        let lines = self.edit_lines(body, &f.edit.text);
        let at = lines
            .iter()
            .rposition(|&(a, _)| a <= f.edit.caret)
            .unwrap_or(0);
        let col = f.edit.caret - lines[at].0;
        let to = if down {
            (at + 1).min(lines.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        let caret = (lines[to].0 + col).min(lines[to].1);
        let e = &mut self.tree.note.as_mut().expect("open").edit;
        if shift {
            e.anchor.get_or_insert(e.caret);
        } else {
            e.anchor = None;
        }
        e.caret = caret;
        // The caret stays in view.
        let y = NOTE_TOP + to as f64 * NOTE_LINE;
        let s = self.report_scroll.entry(pane).or_insert(0.0);
        *s = s.clamp(
            (y + NOTE_LINE - body.height).max(0.0),
            (y - NOTE_TOP).max(0.0),
        );
    }

    // -- keys and clicks ------------------------------------------------------------------------

    pub fn tree_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if let Some(f) = self.tree.rename.as_mut() {
            if mods.cmd && key == crate::view::KEY_Z {
                f.edit.revert();
                return true;
            }
            return match f.edit.key(text, key, mods.shift, mods.cmd) {
                Outcome::Edited => true,
                Outcome::Ignored => false,
                Outcome::Commit | Outcome::Next { .. } => {
                    self.commit_name();
                    true
                }
                Outcome::Cancel => {
                    self.tree.rename = None;
                    true
                }
            };
        }
        if let Some(f) = self.tree.note.as_mut() {
            if mods.cmd && key == crate::view::KEY_Z {
                f.edit.revert();
                return true;
            }
            if (key == KEY_RETURN || key == KEY_ENTER) && !mods.cmd {
                f.edit.insert("\n");
                return true;
            }
            if key == KEY_UP || key == KEY_DOWN {
                self.note_move(key == KEY_DOWN, mods.shift);
                return true;
            }
            return match f.edit.key(text, key, mods.shift, mods.cmd) {
                Outcome::Edited => true,
                Outcome::Ignored => false,
                Outcome::Commit => {
                    self.commit_note();
                    true
                }
                Outcome::Next { .. } => true,
                Outcome::Cancel => {
                    self.tree.note = None;
                    self.flash = Some("Note left as it was".into());
                    true
                }
            };
        }
        let Some(row) = self.tree.focus else {
            return false;
        };
        if mods.cmd || mods.ctrl || self.search.focused {
            return false;
        }
        match key {
            KEY_RETURN | KEY_ENTER => {
                self.tree_command(TreeCmd::Rename(row));
                true
            }
            KEY_BACKSPACE | KEY_DELETE => {
                self.tree_command(TreeCmd::Delete(row));
                true
            }
            _ => false,
        }
    }

    /// A press while a field is open, or one the tree takes for itself (a double click that
    /// renames). `true` when it is used up.
    pub fn tree_press(&mut self, pos: Point, clicks: u32) -> bool {
        if let Some(target) = self.tree.rename.as_ref().map(|f| f.target) {
            if let Some(r) = self.name_field_rect(target)
                && layout::contains(r, pos)
            {
                let ui = self.ui;
                let f = self.tree.rename.as_mut().expect("open");
                f.edit.place(pos.x - r.x - 6.0, &|t| {
                    ui.width(&crate::paint::sans(
                        t,
                        13.0,
                        false,
                        exodus_scene::Color::BLACK,
                    ))
                });
                return true;
            }
            // A click elsewhere keeps what was typed; refused, the field closes.
            if !self.commit_name() {
                self.tree.rename = None;
                return true;
            }
            // The press would act on what the step is about to replace.
            if self.tree_running().is_some() {
                return true;
            }
        }
        if self.tree.note.is_some() {
            if let Some((_, body)) = self.note_body()
                && layout::contains(body, pos)
            {
                if let Some(at) = self.note_char(pos) {
                    let e = &mut self.tree.note.as_mut().expect("open").edit;
                    e.caret = at;
                    e.anchor = None;
                }
                return true;
            }
            self.commit_note();
            if self.tree.note.take().is_some() || self.tree_running().is_some() {
                return true;
            }
        }
        self.tree.focus = None;
        let ch = self.chrome();
        if layout::contains(ch.tree, pos) {
            let Some(row) = self.navigator(ch.tree).hit(pos) else {
                return false;
            };
            self.tree.focus = Some(row);
            if clicks == 2 && !self.ws.desk_on() {
                if self.rows[row].kind == Kind::Folder {
                    if row > 0 {
                        self.begin_naming(Naming::Folder(row));
                        return true;
                    }
                } else if self.ws.focused().current() == Some(row) {
                    self.begin_naming(Naming::Long(row));
                    return true;
                }
            }
        } else if clicks == 2 {
            // A double click in a note types into it.
            let note = self.pane_views().into_iter().find_map(|v| {
                let row = v.tab?;
                (layout::contains(v.parts.body, pos)
                    && matches!(self.window(row), Some(Window::Note(_)))
                    && self.report_of(row).is_none())
                .then_some(row)
            });
            if let Some(row) = note {
                self.begin_note(row);
                if let Some(at) = self.note_char(pos) {
                    let e = &mut self.tree.note.as_mut().expect("open").edit;
                    e.caret = at;
                }
                return true;
            }
        }
        false
    }

    /// A window dragged onto a folder of the tree moves into it. `true` when it was that.
    pub fn tree_drop(&mut self, row: usize, pos: Point) -> bool {
        let tree = self.chrome().tree;
        if !layout::contains(tree, pos) {
            return false;
        }
        match self.navigator(tree).hit(pos) {
            Some(to) if self.rows[to].kind == Kind::Folder => {
                if self.folder_path(to) != self.folder_path(row) {
                    self.tree_command(TreeCmd::MoveTo(row, to));
                }
                true
            }
            _ => true,
        }
    }

    /// The row the menu bar's Rename, Duplicate and Delete act on: the tree row last clicked,
    /// else the focused window.
    pub fn tree_subject(&self) -> Option<usize> {
        self.tree
            .focus
            .or_else(|| self.ws.focused().current())
            .filter(|&r| r < self.rows.len())
    }

    /// The folder row new things go into: the folder clicked in the tree, else the one on show.
    pub fn new_in(&self) -> usize {
        match self.tree.focus.filter(|&r| r < self.rows.len()) {
            Some(r) if self.rows[r].kind == Kind::Folder => r,
            _ => self.folder_row(&self.folder).unwrap_or(0),
        }
    }

    // -- the commands ---------------------------------------------------------------------------

    pub fn tree_command(&mut self, c: TreeCmd) {
        match c {
            TreeCmd::Rename(row) => match self.rows.get(row).map(|r| r.kind) {
                Some(Kind::Folder) => self.begin_naming(Naming::Folder(row)),
                Some(_) => self.begin_naming(Naming::Long(row)),
                None => {}
            },
            TreeCmd::ShortName(row) => self.begin_naming(Naming::Short(row)),
            TreeCmd::EditNote(row) => self.begin_note(row),
            TreeCmd::RenameSheet(row, k) => {
                self.begin_naming(Naming::Sheet(row, k));
            }
            TreeCmd::Duplicate(row) => match self.window(row) {
                Some(Window::Workbook(b)) => {
                    let id = b.id;
                    self.add_and_open(TreeEdit::DuplicateBook { id }, "Duplicate workbook");
                }
                Some(Window::Graph(g)) => {
                    let id = g.id;
                    self.add_and_open(TreeEdit::DuplicateGraph { id }, "Duplicate graph");
                }
                _ => self.refused("Only workbooks and sheets can be duplicated"),
            },
            TreeCmd::InsertSheet(row) => self.insert_sheet(row),
            TreeCmd::DuplicateSheet(row, sheet) => {
                let book = self.window_id(row);
                let op = TreeEdit::DuplicateSheet { book, sheet };
                self.restructure_then(op, "Duplicate sheet", move |v, done| {
                    if done && let Some(row) = v.row_of(book) {
                        let n = crate::sheettabs::sheet_names(v.window(row)).len();
                        v.show_sheet(row, n.saturating_sub(1));
                    }
                });
            }
            TreeCmd::Delete(row) => {
                if row == 0 {
                    self.refused("The project's top folder stays");
                } else if self.rows.get(row).is_some_and(|r| r.kind == Kind::Folder) {
                    let path = self.rows[row].path.clone();
                    let name = self.rows[row].text.clone();
                    self.restructure_then(
                        TreeEdit::DeleteFolder { path },
                        &format!("Delete folder {name}"),
                        |_, _| {},
                    );
                } else if let Some(name) = self.window_name(row) {
                    let id = self.window_id(row);
                    self.delete(id, None, &name, TreeEdit::DeleteWindow { id });
                }
            }
            TreeCmd::DeleteSheet(row, sheet) => {
                let book = self.window_id(row);
                let name = self.sheet_name_of(book, sheet);
                self.delete(
                    book,
                    Some(sheet),
                    &format!("sheet {name}"),
                    TreeEdit::DeleteSheet { book, sheet },
                );
            }
            TreeCmd::MoveTo(row, to) => {
                let (Some(dest), Some(r)) = (self.folder_path(to), self.rows.get(row)) else {
                    return;
                };
                if r.kind == Kind::Folder {
                    let path = r.path.clone();
                    let op = TreeEdit::MoveFolder { path, to: dest };
                    self.restructure_then(op, "Move folder", |_, _| {});
                } else {
                    let id = self.window_id(row);
                    let name = self.window_name(row).unwrap_or_default();
                    self.restructure_then(
                        TreeEdit::MoveWindow { id, to: dest },
                        &format!("Move {name}"),
                        |_, _| {},
                    );
                }
            }
            TreeCmd::NewFolder(row) => {
                let Some(parent) = self.folder_path(row) else {
                    return;
                };
                let name = self.free_name("Folder", Some(&parent));
                let op = TreeEdit::NewFolder {
                    parent: parent.clone(),
                    name,
                };
                self.restructure_then(op, "New folder", move |v, done| {
                    if !done {
                        return;
                    }
                    let mut path = parent;
                    let n = v.folder_at(&path).map_or(0, |f| f.folders.len());
                    path.push(n.saturating_sub(1));
                    if let Some(row) = v.folder_row(&path) {
                        v.reveal_project_row(row);
                        v.begin_naming(Naming::Folder(row));
                    }
                });
            }
            TreeCmd::NewBook(row) => {
                let Some(folder) = self.folder_path(row) else {
                    return;
                };
                self.add_and_open(TreeEdit::NewBook { folder }, "New workbook");
            }
            TreeCmd::NewNote(row) => {
                let Some(folder) = self.folder_path(row) else {
                    return;
                };
                let name = self.free_name("Notes", None);
                let op = TreeEdit::NewNote {
                    folder,
                    name: name.clone(),
                    text: String::new(),
                };
                self.restructure_then(op, "New note", move |v, done| {
                    let row = (0..v.rows.len())
                        .find(|&r| v.window_name(r).as_deref() == Some(name.as_str()));
                    if done && let Some(row) = row {
                        v.begin_note(row);
                    }
                });
            }
            TreeCmd::Sort(s) => {
                self.tree.sort = s;
                self.studio.reveal = true;
            }
        }
    }

    fn window_names(&self) -> Vec<String> {
        self.project
            .root
            .all_windows()
            .iter()
            .map(|w| w.name().to_string())
            .collect()
    }

    /// Makes a change that adds a window, and opens that window.
    fn add_and_open(&mut self, op: TreeEdit, label: &str) {
        let before = self.window_names();
        self.restructure_then(op, label, move |v, done| {
            let new =
                (0..v.rows.len()).find(|&r| v.window_name(r).is_some_and(|n| !before.contains(&n)));
            if done && let Some(row) = new {
                v.open_row(row, false);
                v.focus_page();
            }
        });
    }

    // -- menus ------------------------------------------------------------------------------------

    /// The folders a row can move to, for the "Move to" submenu.
    fn move_targets(&self, row: usize) -> Vec<Option<MenuItem>> {
        let here = self.folder_path(row);
        let own = &self.rows[row].path;
        let folder = self.rows[row].kind == Kind::Folder;
        let parent = if folder {
            own.split_last().map(|x| x.1.to_vec())
        } else {
            here
        };
        (0..self.rows.len())
            .filter(|&i| self.rows[i].kind == Kind::Folder)
            .filter(|&i| !folder || !self.rows[i].path.starts_with(own))
            .map(|i| {
                // The folder by its names from below the top.
                let path = &self.rows[i].path;
                let title = (1..=path.len())
                    .filter_map(|n| {
                        self.rows
                            .iter()
                            .find(|r| !r.is_window && r.path == path[..n])
                            .map(|r| r.text.as_str())
                    })
                    .collect::<Vec<_>>()
                    .join(" / ");
                let title = if title.is_empty() {
                    self.rows[i].text.clone()
                } else {
                    title
                };
                Some(
                    MenuItem::new(title, MenuCmd::Tree(TreeCmd::MoveTo(row, i)))
                        .when(Some(&self.rows[i].path) != parent.as_ref()),
                )
            })
            .collect()
    }

    /// The structure items of a window's or folder's menu in the tree.
    pub fn tree_items(&self, it: &mut Items, row: usize) {
        let item = |title: &str, c: TreeCmd| MenuItem::new(title, MenuCmd::Tree(c));
        let folder = self.rows[row].kind == Kind::Folder;
        it.sep();
        if folder {
            it.add(item("New Folder", TreeCmd::NewFolder(row)));
            it.add(item("New Workbook", TreeCmd::NewBook(row)));
            it.add(item("New Note", TreeCmd::NewNote(row)));
            it.sep();
        }
        if !folder || row > 0 {
            it.add(item("Rename", TreeCmd::Rename(row)));
            if !folder && self.rows[row].kind != Kind::Note {
                it.add(item("Change Short Name", TreeCmd::ShortName(row)));
            }
            if self.rows[row].kind == Kind::Note && self.report_of(row).is_none() {
                it.add(item("Edit Text", TreeCmd::EditNote(row)));
            }
            if matches!(self.rows[row].kind, Kind::Workbook | Kind::Graph) {
                it.add(item("Duplicate", TreeCmd::Duplicate(row)));
            }
            let targets = self.move_targets(row);
            if targets.len() > 1 {
                it.add(MenuItem::submenu("Move to", targets));
            }
            it.add(item("Delete", TreeCmd::Delete(row)));
        }
        let sort =
            |title: &str, s: Sort| item(title, TreeCmd::Sort(s)).checked(self.tree.sort == s);
        it.sep();
        it.add(MenuItem::submenu(
            "Sort Tree by",
            vec![
                Some(sort("File Order", Sort::File)),
                Some(sort("Name", Sort::Name)),
                Some(sort("Kind", Sort::Kind)),
                Some(sort("Date Modified", Sort::Date)),
            ],
        ));
    }

    /// The structure items of a sheet tab's menu.
    pub fn sheet_items(&self, it: &mut Items, row: usize, k: usize) {
        let item = |title: &str, c: TreeCmd| MenuItem::new(title, MenuCmd::Tree(c));
        let many = crate::sheettabs::sheet_names(self.window(row)).len() > 1;
        it.sep();
        if matches!(self.window(row), Some(Window::Workbook(_))) {
            it.add(item("Insert Sheet", TreeCmd::InsertSheet(row)));
        }
        it.add(item("Rename Sheet", TreeCmd::RenameSheet(row, k)));
        it.add(item("Duplicate Sheet", TreeCmd::DuplicateSheet(row, k)));
        // The only sheet of a book goes with the book.
        if many {
            it.add(item("Delete Sheet", TreeCmd::DeleteSheet(row, k)));
        }
    }

    // -- properties and order -------------------------------------------------------------------

    fn properties_of(&mut self, id: WindowId) -> Option<WindowProperties> {
        let rev = self.history.revision();
        if self.tree.props.as_ref().is_none_or(|p| p.0 != rev) {
            let all = self
                .file_bytes()
                .and_then(|b| exodus_opj::window_properties(b).ok())
                .unwrap_or_default();
            self.tree.props = Some((rev, all));
        }
        self.tree.props.as_ref()?.1.get(&id).cloned()
    }

    /// The label and value lines the inspector lists for the window at `row`.
    pub fn property_lines(&mut self, row: usize) -> Vec<(&'static str, String)> {
        let id = self.window_id(row);
        let Some(p) = self.properties_of(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(d) = p.created.filter(|d| *d > 2_400_000.0) {
            out.push(("Created", julian_date(d)));
        }
        if let Some(d) = p.modified.filter(|d| *d > 2_400_000.0) {
            out.push(("Modified", julian_date(d)));
        }
        out.push(("Size", crate::draw::plural(p.size / 1024 + 1, "KB", "KB")));
        if !p.comments.trim().is_empty() {
            out.push(("Comments", p.comments.replace(['\r', '\n'], " ")));
        }
        out
    }

    /// Orders the windows of each folder for the tree. A view setting only.
    pub fn sort_rows(&self, rows: &mut [usize]) {
        let sort = self.tree.sort;
        if sort == Sort::File {
            return;
        }
        let props = self.tree.props.as_ref().map(|p| &p.1);
        for windows in rows.split_mut(|&i| !self.rows[i].is_window) {
            match sort {
                Sort::File => {}
                Sort::Name => {
                    windows.sort_by_key(|&i| self.window_name(i).map(|n| n.to_lowercase()))
                }
                Sort::Kind => windows.sort_by_key(|&i| match self.rows[i].kind {
                    Kind::Folder => 0,
                    Kind::Workbook => 1,
                    Kind::Matrix => 2,
                    Kind::Graph => 3,
                    Kind::Note => 4,
                }),
                // Newest first.
                Sort::Date => windows.sort_by_key(|&i| {
                    let d = props
                        .and_then(|p| p.get(&self.window_id(i)))
                        .and_then(|p| p.modified)
                        .unwrap_or(0.0);
                    std::cmp::Reverse(d.to_bits())
                }),
            }
        }
    }

    // -- drawing ----------------------------------------------------------------------------------

    fn name_field_rect(&mut self, target: Naming) -> Option<Rect> {
        let ch = self.chrome();
        if let Naming::Sheet(row, k) = target {
            return self.pane_views().into_iter().find_map(|v| {
                let (key, shown, g) = v.grid?;
                if key.book != row {
                    return None;
                }
                let tabs = self.sheet_tabs(row, shown, g.sheet_bar?);
                let r = tabs.tabs.iter().find(|t| t.0 == k)?.1;
                Some(rect(r.x, r.y, r.width.max(140.0), r.height))
            });
        }
        let nav = self.navigator(ch.tree);
        let r = nav.items.iter().find(|x| x.0 == target.row())?.1;
        let row = &self.rows[target.row()];
        let base = if row.kind == Kind::Folder { 44.0 } else { 60.0 };
        let left = base + layout::TREE_INDENT * row.depth.saturating_sub(2).min(5) as f64;
        // A window's row shows two lines; the field covers both.
        let height = (r.height - 8.0).max(24.0);
        Some(rect(
            r.x + left,
            r.y + (r.height - height) / 2.0,
            (r.width - left - 4.0).max(80.0),
            height,
        ))
    }

    /// The open name field and the note being typed, over what is on screen.
    pub fn paint_tree_edit(&mut self, p: &mut Painter<'_>) {
        let th = p.th;
        if let Some(label) = self.tree_running() {
            let text = format!("{label}\u{2026}");
            let w = self
                .ui
                .width(&crate::paint::sans(&text, 13.0, false, th.text))
                + 32.0;
            let size = self.size;
            let r = rect((size.width - w) / 2.0, 56.0, w, 30.0);
            p.round(r, 15.0, Some(th.panel), Some(th.accent));
            p.text(
                r.x + 16.0,
                r.y + 15.0,
                &text,
                13.0,
                false,
                th.text,
                HAlign::Left,
            );
        }
        let ui = self.ui;
        let measure = move |t: &str| {
            ui.width(&crate::paint::sans(
                t,
                13.0,
                false,
                exodus_scene::Color::BLACK,
            ))
        };
        if let Some((pane, body)) = self.note_body() {
            let f = self.tree.note.as_ref().expect("note_body");
            let (text, caret, marked) = f.edit.shown();
            let selection = f.edit.selection();
            let lines = self.edit_lines(body, &text);
            let max = (NOTE_TOP + lines.len() as f64 * NOTE_LINE - body.height).max(0.0);
            self.note_max.insert(pane, max);
            let s = self
                .report_scroll
                .get(&pane)
                .copied()
                .unwrap_or(0.0)
                .min(max);
            p.fill(body, th.panel);
            p.clip(body);
            let caret_line = lines.iter().rposition(|&(a, _)| a <= caret).unwrap_or(0);
            for (i, &(a, b)) in lines.iter().enumerate() {
                let y = body.y + NOTE_TOP + i as f64 * NOTE_LINE - s;
                if y < body.y - NOTE_LINE || y > body.y + body.height + NOTE_LINE {
                    continue;
                }
                let line: String = text.chars().skip(a).take(b - a).collect();
                let x = body.x + NOTE_LEFT;
                let width = |n: usize| measure(&line.chars().take(n).collect::<String>());
                for range in [selection, marked.as_ref().map(|m| (m.start, m.end))]
                    .into_iter()
                    .flatten()
                {
                    let (from, to) = (range.0.clamp(a, b), range.1.clamp(a, b));
                    if from < to {
                        let (x0, x1) = (width(from - a), width(to - a));
                        p.fill(rect(x + x0, y - 9.0, x1 - x0, 18.0), th.selected);
                    }
                }
                p.text(x, y, &line, 13.0, false, th.text, HAlign::Left);
                if i == caret_line {
                    let cx = (x + width(caret - a)).round();
                    p.fill(rect(cx, y - 8.0, 1.5, 16.0), th.accent);
                }
            }
            p.unclip();
            p.round(crate::paint::inset(body, 2.0), 6.0, None, Some(th.accent));
        }
        let Some(target) = self.tree.rename.as_ref().map(|f| f.target) else {
            return;
        };
        let Some(r) = self.name_field_rect(target) else {
            return;
        };
        let f = self.tree.rename.as_ref().expect("open");
        let (text, caret, _) = f.edit.shown();
        let selection = f.edit.selection();
        p.round(r, 6.0, Some(th.panel), Some(th.accent));
        p.clip(r);
        let width = |n: usize| measure(&text.chars().take(n).collect::<String>());
        let room = r.width - 12.0;
        let x = r.x + 6.0 - (width(caret) - room).max(0.0);
        let cy = r.y + r.height / 2.0;
        if let Some((a, b)) = selection {
            let (x0, x1) = (width(a), width(b));
            p.fill(rect(x + x0, cy - 9.0, x1 - x0, 18.0), th.selected);
        }
        let cx = (x + width(caret)).round();
        p.text(x, cy, &text, 13.0, false, th.text, HAlign::Left);
        p.fill(rect(cx, cy - 8.0, 1.5, 16.0), th.accent);
        p.unclip();
    }

    /// The pointer over an open field is a text caret.
    pub fn tree_cursor(&mut self, pos: Point) -> Option<Cursor> {
        let target = self.tree.rename.as_ref().map(|f| f.target);
        let over = target
            .and_then(|t| self.name_field_rect(t))
            .or_else(|| self.note_body().map(|x| x.1))?;
        layout::contains(over, pos).then_some(Cursor::IBeam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_every_character() {
        let w = |t: &str| t.chars().count() as f64;
        assert_eq!(
            wrap("one two\n\nthree", 5.0, &w),
            [(0, 4), (4, 7), (8, 8), (9, 14)]
        );
        assert_eq!(wrap("", 5.0, &w), [(0, 0)]);
    }

    /// What keeps a step quick in a large file, counted rather than timed: with nothing
    /// unsaved a rename builds no file and reads the window once, and Undo and Redo of the
    /// last step read nothing at all.
    #[test]
    fn a_rename_costs_one_read_and_its_undo_none() {
        use exodus_shell::App;
        let bytes = include_bytes!("../../../web/example.opju").to_vec();
        let mut v = Viewer::example("example.opju", bytes).expect("opens");
        let row = (0..v.rows.len())
            .find(|&r| matches!(v.window(r), Some(Window::Workbook(_))))
            .expect("a workbook");
        let id = v.window_id(row);
        let count = || (crate::save::BUILDS.get(), crate::treejob::READS.get());
        let step = |v: &mut Viewer, f: &mut dyn FnMut(&mut Viewer)| {
            let before = count();
            f(v);
            let after = count();
            (after.0 - before.0, after.1 - before.1)
        };
        let rename = |v: &mut Viewer, long: &str| {
            let op = TreeEdit::LongName {
                id,
                long: long.into(),
            };
            assert!(v.restructure(op, "Rename"), "{:?}", v.sheet_warning);
        };
        let long = |v: &Viewer| match v.project.root.window(id) {
            Some(Window::Workbook(b)) => b.label.clone(),
            _ => String::new(),
        };
        let undo = |v: &mut Viewer| {
            v.perform(exodus_shell::Action::Undo, None);
        };
        let redo = |v: &mut Viewer| {
            v.perform(exodus_shell::Action::Redo, None);
        };
        let old = long(&v);

        assert_eq!(step(&mut v, &mut |v| rename(v, "first")), (0, 1));
        assert_eq!(step(&mut v, &mut |v| rename(v, "second")), (0, 1));
        assert_eq!(step(&mut v, &mut |v| undo(v)), (0, 0));
        assert_eq!(long(&v), "first");
        assert_eq!(step(&mut v, &mut |v| redo(v)), (0, 0));
        assert_eq!(long(&v), "second");
        assert_eq!(step(&mut v, &mut |v| undo(v)), (0, 0));
        // One step further back only the bytes are kept: they are read.
        assert_eq!(step(&mut v, &mut |v| undo(v)), (0, 1));
        assert_eq!(long(&v), old);
        assert_eq!(step(&mut v, &mut |v| redo(v)), (0, 0));
        assert_eq!(long(&v), "first");
    }

    #[test]
    fn a_julian_day_reads_as_a_date() {
        assert_eq!(julian_date(2_460_000.5), "2023-02-25 00:00");
    }

    /// Over a sample of the corpus: a line fitted and written, then the source workbook, its
    /// sheet and the graph renamed. Every rename that is carried out keeps the fit live in the
    /// file it gives. Skips without `EXODUS_CORPUS`.
    #[test]
    fn saved_fits_stay_live_through_renames_over_the_corpus() {
        use crate::fitting::{self, FitBook, Spec, Target, Weights};
        let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .expect("corpus")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                }) && p.metadata().is_ok_and(|m| m.len() <= 4_000_000)
            })
            .collect();
        files.sort();
        let computed = crate::links::Computed::default();
        // Per operation: carried out with the fit live, refused; the reasons; wrong.
        let mut count = BTreeMap::<&str, (usize, usize)>::new();
        let (mut wrong, mut live, mut saved) = (Vec::new(), Vec::new(), 0);
        for f in &files {
            if saved == 40 {
                break;
            }
            let Ok(bytes) = std::fs::read(f) else {
                continue;
            };
            let Ok(read) = exodus_opj::read_project(&bytes) else {
                continue;
            };
            let base = read.project;
            let Some(g) = base.root.all_windows().into_iter().find_map(|w| match w {
                Window::Graph(g) => Some(g.clone()),
                _ => None,
            }) else {
                continue;
            };
            let target = Target {
                graph: g.name.clone(),
                graph_id: g.id,
                layer: 0,
                plot: 0,
            };
            let mut project = base.clone();
            let mut book = FitBook::default();
            let spec = Spec::new(crate::fitmodel::ModelKind::Linear, Weights::None, None);
            let Some(plot) = fitting::target_plot(&project, &target) else {
                continue;
            };
            if plot.function.is_some()
                || fitting::apply(&mut project, &mut book, &target, spec).is_err()
                || book.records[0].outcome().is_none_or(|o| !o.status.usable())
            {
                continue;
            }
            let Ok(built) = crate::save::build(bytes, &project, &computed) else {
                continue;
            };
            if !built.refused.is_empty() {
                continue;
            }
            let file = f.file_name().unwrap().to_string_lossy().into_owned();
            let open = || {
                Viewer::load_bytes(&file, built.bytes.clone()).map(|(mut v, b)| {
                    v.finish_open(std::env::temp_dir().join(&file), b);
                    v
                })
            };
            let Ok(v) = open() else { continue };
            if v.fits.records.len() != 1 {
                continue;
            }
            saved += 1;
            let source = v.fits.records[0].source.clone();
            let graph = v.fits.records[0].target.graph_id;
            let sheet = match v.project.root.window(source.book_id) {
                Some(Window::Workbook(b)) => b.sheets.iter().position(|s| s.name == source.sheet),
                _ => None,
            };
            let Some(sheet) = sheet else { continue };
            let ops = [
                (
                    "rename source workbook",
                    TreeEdit::ShortName {
                        id: source.book_id,
                        name: "Zzsource".into(),
                    },
                ),
                (
                    "rename source sheet",
                    TreeEdit::SheetName {
                        book: source.book_id,
                        sheet,
                        name: "Zzsheet".into(),
                    },
                ),
                (
                    "rename fit graph",
                    TreeEdit::ShortName {
                        id: graph,
                        name: "Zzgraph".into(),
                    },
                ),
            ];
            for (what, op) in ops {
                let mut v = open().expect("opened before");
                let c = count.entry(what).or_default();
                if !v.restructure(op, "Rename") {
                    c.1 += 1;
                    continue;
                }
                let after = v.save.staged.clone().expect("staged");
                let (back, _) = Viewer::load_bytes(&file, (*after).clone()).expect("reopens");
                match back.fits.records.as_slice() {
                    [r] if r.note.is_none() => {
                        c.0 += 1;
                        live.push(format!("{file}: {what}"));
                    }
                    other => wrong.push(format!("{file}: {what}: {} fits", other.len())),
                }
            }
        }
        eprintln!("files with a saved fit: {saved}");
        for (what, (ok, refused)) in &count {
            eprintln!("{what}: {ok} live, {refused} refused");
        }
        eprintln!("live in: {:?}", &live[..live.len().min(12)]);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
