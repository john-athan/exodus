//! Re-import: an imported book, sheet or run of appended columns remembers its source file and
//! the settings it was read with. When the file changes on disk the book offers a one-click
//! refresh (a quiet bar over its pane, and an item in its menus); nothing is read again by
//! itself. The refresh is the import's own code with the remembered settings, and it writes
//! only the data of the columns the import made, as one undoable step, so every graph and fit
//! that reads those columns follows. See `docs/parity.md` ("Import that watches instead of
//! Data Connectors").
//!
//! What is remembered is [`Source`] (`layoutfile.rs`, in the project's companion layout file;
//! an unsaved project keeps it in memory). Changes are found by comparing each file's size and
//! modification time with what was read: on a slow clock while any source is remembered, and
//! after events. No thread and no platform watcher. On the web there are no paths: no source
//! is ever remembered there.

use crate::draw::plural;
use crate::importview::{Dest, file_name};
use crate::layoutfile::{Named, Source};
use crate::paint::{Painter, sans};
use crate::rows::Kind;
use crate::sheetedit;
use crate::split::PaneId;
use crate::view::Viewer;
use exodus_import::{Limit, Settings, Table};
use exodus_model::{Column, Designation, Window, WindowId};
use exodus_scene::{HAlign, Point, Rect};
use std::path::{Path, PathBuf};

/// The most often an event causes a look.
pub const EVENT_EVERY: f64 = 0.5;
/// Height of the bar over a book's pane.
pub const BAR_H: f64 = 30.0;

/// What a file looked like: its size and modification time (nanoseconds since 1970).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub mtime: u128,
}

/// The stamp of the file at `path`; `None` when it cannot be read (and always on the web).
pub fn stamp_of(path: &Path) -> Option<Stamp> {
    if crate::platform::WEB {
        return None;
    }
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(Stamp {
        size: m.len(),
        mtime: t.as_nanos(),
    })
}

/// How the file stands against what the sheet read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Fresh,
    /// The file is not what was read; this is how it looks now.
    Changed(Stamp),
    Missing,
}

/// A stamp and the columns the link had at that point.
#[derive(Clone, Debug, PartialEq)]
struct Snap {
    size: u64,
    mtime: u128,
    columns: Vec<String>,
}

/// One refresh in the undo history: which step it is (the number of steps done after it), its
/// label there, and the link before and after. Undo and Redo move the link with it.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    at: usize,
    label: String,
    before: Snap,
    after: Snap,
}

const MAX_STEPS: usize = 64;

/// A remembered source and what is known of its file now.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub src: Source,
    pub status: Status,
    /// The state the bar was dismissed in: it stays away until the file changes again.
    pub dismissed: Option<Status>,
    base: Snap,
    steps: Vec<Step>,
}

impl Link {
    pub fn new(src: Source) -> Link {
        let base = Snap {
            size: src.size,
            mtime: src.mtime,
            columns: src.columns.clone(),
        };
        Link {
            src,
            status: Status::Fresh,
            dismissed: None,
            base,
            steps: Vec::new(),
        }
    }

    /// Whether the bar offers this one: the file changed or is gone, and not dismissed so.
    pub fn pending(&self) -> bool {
        self.status != Status::Fresh && self.dismissed != Some(self.status)
    }

    fn snap(&self) -> Snap {
        Snap {
            size: self.src.size,
            mtime: self.src.mtime,
            columns: self.src.columns.clone(),
        }
    }

    fn set_snap(&mut self, s: &Snap) {
        self.src.size = s.size;
        self.src.mtime = s.mtime;
        self.src.columns = s.columns.clone();
    }
}

/// What an import was read with, for the sources it makes.
pub struct Ctx<'a> {
    pub settings: &'a Settings,
    /// Each file's stamp from before it was read.
    pub stamps: &'a [(PathBuf, Option<Stamp>)],
}

impl Ctx<'_> {
    pub fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.stamps.iter().find(|(p, _)| p == path)?.1
    }
}

/// Where the columns of one import came from.
pub struct Origin<'a> {
    pub book: WindowId,
    pub sheet: &'a str,
    pub dest: Dest,
    pub file: &'a Path,
    /// The table of the file (the sheet of a workbook) by number and name.
    pub table: usize,
    pub table_name: &'a str,
    pub columns: Vec<String>,
}

/// What the person sees of one book's pending sources.
#[derive(Clone, Debug, PartialEq)]
pub struct BarText {
    pub text: String,
    /// There is a file to read again (not only a missing one).
    pub can_reimport: bool,
}

/// Where the parts of a bar are.
pub struct BarParts {
    pub reimport: Option<Rect>,
    pub dismiss: Rect,
    pub text_room: f64,
}

pub fn bar_parts(bar: Rect, can_reimport: bool, dismiss_w: f64, reimport_w: f64) -> BarParts {
    let h = 22.0;
    let y = bar.y + (bar.height - h) / 2.0;
    let mut right = bar.x + bar.width - 10.0;
    let reimport = can_reimport.then(|| {
        let r = Rect {
            x: right - reimport_w,
            y,
            width: reimport_w,
            height: h,
        };
        right = r.x - 6.0;
        r
    });
    let dismiss = Rect {
        x: right - dismiss_w,
        y,
        width: dismiss_w,
        height: h,
    };
    BarParts {
        reimport,
        dismiss,
        text_room: (dismiss.x - bar.x - 30.0).max(0.0),
    }
}

/// A click on a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarHit {
    Reimport(WindowId),
    Dismiss(WindowId),
}

impl Viewer {
    /// Whether any source is remembered, so events and activation look at the files.
    pub fn watching(&self) -> bool {
        !crate::platform::WEB && !self.import.links.is_empty()
    }

    /// Looks at every remembered file; true when what is offered changed.
    pub fn check_sources(&mut self) -> bool {
        let mut changed = false;
        for l in &mut self.import.links {
            let status = match stamp_of(&l.src.path) {
                None => Status::Missing,
                Some(s) if s.size == l.src.size && s.mtime == l.src.mtime => Status::Fresh,
                Some(s) => Status::Changed(s),
            };
            let before = l.pending();
            if status != l.status {
                l.status = status;
            }
            if status == Status::Fresh {
                l.dismissed = None;
            }
            changed |= l.pending() != before;
        }
        changed
    }

    /// [`Viewer::check_sources`] at most once in `every` seconds of the clock, with the bar
    /// fading in or out as any overlay does. True when something is to be drawn anew.
    pub fn watch_tick(&mut self, now: f64, every: f64) -> bool {
        if !self.watching() {
            return false;
        }
        if self
            .import
            .checked
            .is_some_and(|t| now >= t && now - t < every)
        {
            return false;
        }
        self.import.checked = Some(now);
        let before = self.motion_before_action();
        let changed = self.check_sources();
        if changed {
            self.motion_after(before);
        }
        changed
    }

    /// The look a script asks for: every file now, whatever the clock says.
    pub fn check_sources_now(&mut self) -> bool {
        self.import.checked = None;
        let now = self.now();
        self.watch_tick(now, 0.0)
    }

    /// The links of a book that the bar offers.
    fn pending_of(&self, id: WindowId) -> Vec<usize> {
        self.import
            .links
            .iter()
            .enumerate()
            .filter(|(_, l)| l.src.window.id == id.0 && l.pending())
            .map(|(i, _)| i)
            .collect()
    }

    fn links_of(&self, id: WindowId) -> Vec<usize> {
        self.import
            .links
            .iter()
            .enumerate()
            .filter(|(_, l)| l.src.window.id == id.0)
            .map(|(i, _)| i)
            .collect()
    }

    /// The bar over the pane of the book at tree row `row`, if it has anything pending.
    pub fn source_bar_text(&self, row: usize) -> Option<BarText> {
        if self.rows.get(row)?.kind != Kind::Workbook {
            return None;
        }
        let pending = self.pending_of(self.window_id(row));
        pending.first()?;
        let name = |i: usize| file_name(&self.import.links[i].src.path);
        let changed: Vec<usize> = pending
            .iter()
            .copied()
            .filter(|&i| matches!(self.import.links[i].status, Status::Changed(_)))
            .collect();
        let mut files: Vec<String> = pending.iter().map(|&i| name(i)).collect();
        files.sort();
        files.dedup();
        let what = if files.len() == 1 {
            files.remove(0)
        } else {
            plural(files.len(), "file", "files")
        };
        let text = if changed.is_empty() {
            format!(
                "{what} {}",
                if files.is_empty() {
                    "is missing"
                } else {
                    "are missing"
                }
            )
        } else {
            format!("{what} changed on disk")
        };
        Some(BarText {
            text,
            can_reimport: !changed.is_empty(),
        })
    }

    /// Whether any pane shows a book with something pending: what the bar's fade follows.
    pub fn source_bar_open(&self) -> bool {
        self.watching()
            && self.ws.panes.values().any(|p| {
                p.current()
                    .is_some_and(|t| self.source_bar_text(t).is_some())
            })
    }

    /// Height the pane showing the window at tree row `tab` gives to its bar.
    pub fn source_bar_height(&self, tab: Option<usize>) -> f64 {
        match tab {
            Some(t) if self.watching() && self.source_bar_text(t).is_some() => BAR_H,
            _ => 0.0,
        }
    }

    fn bars(&mut self) -> Vec<(PaneId, Rect, WindowId, BarText)> {
        if !self.source_bar_open() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for v in self.pane_views_at(true) {
            let Some(t) = v.tab else { continue };
            let Some(text) = self.source_bar_text(t) else {
                continue;
            };
            let body = v.parts.body;
            let bar = Rect {
                y: body.y - BAR_H,
                height: BAR_H,
                ..body
            };
            out.push((v.id, bar, self.window_id(t), text));
        }
        out
    }

    /// Draws every bar: quiet, one line, the file's name and what happened to it. On a desk
    /// each belongs to its window, which another may cover (`only`).
    pub fn draw_source_bars(&mut self, p: &mut Painter<'_>, only: Option<PaneId>) {
        let th = p.th;
        let (dismiss_w, reimport_w) = self.bar_widths();
        for (pane, bar, _, b) in self.bars() {
            if only.is_some_and(|id| id != pane) {
                continue;
            }
            p.fill(bar, th.side);
            p.hline(bar.x, bar.x + bar.width, bar.y + bar.height - 0.5, th.line);
            let cy = bar.y + bar.height / 2.0;
            let dot = if b.can_reimport { th.accent } else { th.warn };
            p.circle(
                Point {
                    x: bar.x + 14.0,
                    y: cy,
                },
                3.0,
                Some(dot),
                None,
            );
            let parts = bar_parts(bar, b.can_reimport, dismiss_w, reimport_w);
            let run = p.fit_run(sans(&b.text, 12.0, false, th.text), parts.text_room);
            p.runs(bar.x + 26.0, cy, vec![run], HAlign::Left);
            p.text(
                parts.dismiss.x + parts.dismiss.width / 2.0,
                cy,
                "Dismiss",
                12.0,
                false,
                th.muted,
                HAlign::Center,
            );
            if let Some(r) = parts.reimport {
                p.round(r, 6.0, Some(th.accent), None);
                p.text(
                    r.x + r.width / 2.0,
                    cy,
                    "Re-import",
                    12.0,
                    true,
                    th.on_accent,
                    HAlign::Center,
                );
            }
        }
    }

    /// The middle of a button of the first bar (Re-import, or else Dismiss), for scripts.
    pub fn source_bar_button(&mut self, reimport: bool) -> Option<Point> {
        let (dismiss_w, reimport_w) = self.bar_widths();
        let (_, bar, _, b) = self.bars().into_iter().next()?;
        let parts = bar_parts(bar, b.can_reimport, dismiss_w, reimport_w);
        let r = if reimport {
            parts.reimport?
        } else {
            parts.dismiss
        };
        Some(Point {
            x: r.x + r.width / 2.0,
            y: r.y + r.height / 2.0,
        })
    }

    fn bar_widths(&self) -> (f64, f64) {
        let m = self.ui;
        let p = Painter::new(self.theme(), &m);
        (
            p.text_width("Dismiss", 12.0, false) + 16.0,
            p.text_width("Re-import", 12.0, true) + 20.0,
        )
    }

    /// The bar button under `pos`, if any.
    pub fn source_bar_hit(&mut self, pos: Point) -> Option<BarHit> {
        let (dismiss_w, reimport_w) = self.bar_widths();
        let top = self.pane_at(pos).map(|v| v.id);
        for (pane, bar, id, b) in self.bars() {
            if !crate::layout::contains(bar, pos) || top != Some(pane) {
                continue;
            }
            let parts = bar_parts(bar, b.can_reimport, dismiss_w, reimport_w);
            if parts
                .reimport
                .is_some_and(|r| crate::layout::contains(r, pos))
            {
                return Some(BarHit::Reimport(id));
            }
            if crate::layout::contains(parts.dismiss, pos) {
                return Some(BarHit::Dismiss(id));
            }
            // The rest of the bar takes the click so it does not reach the sheet under it.
            return Some(BarHit::Dismiss(WindowId::NONE));
        }
        None
    }

    /// A click on a bar: Re-import reads the changed files again, Dismiss hides the bar until
    /// the file changes once more. True when the click was on a bar.
    pub fn source_bar_press(&mut self, pos: Point) -> bool {
        match self.source_bar_hit(pos) {
            None => false,
            Some(BarHit::Reimport(id)) => {
                if let Some(row) = self.row_of(id) {
                    self.reimport_book(row, true);
                }
                true
            }
            Some(BarHit::Dismiss(id)) => {
                if id != WindowId::NONE {
                    let before = self.motion_before_action();
                    for l in &mut self.import.links {
                        if l.src.window.id == id.0 && l.pending() {
                            l.dismissed = Some(l.status);
                        }
                    }
                    self.motion_after(before);
                }
                true
            }
        }
    }

    // -- remembering ---------------------------------------------------------------------------

    /// Remembers where the columns of an import came from and how they were read.
    pub(crate) fn remember(&mut self, ctx: &Ctx<'_>, o: Origin<'_>) {
        let Some(stamp) = ctx.stamp(o.file) else {
            return;
        };
        let name = self
            .row_of(o.book)
            .and_then(|r| self.window_name(r))
            .unwrap_or_default();
        let src = Source {
            window: Named::new(o.book.0, &name),
            sheet: o.sheet.to_string(),
            dest: o.dest,
            path: o.file.to_path_buf(),
            size: stamp.size,
            mtime: stamp.mtime,
            table: o.table,
            table_name: o.table_name.to_string(),
            columns: o.columns,
            settings: ctx.settings.clone(),
        };
        self.import.links.push(Link::new(src));
        self.import.checked = None;
    }

    /// The remembered sources for the layout file, windows named as they are now; those of
    /// windows the project no longer has are left out.
    pub fn source_list(&self) -> Vec<Source> {
        self.import
            .links
            .iter()
            .filter_map(|l| {
                let row = self.row_of(WindowId(l.src.window.id))?;
                let mut s = l.src.clone();
                s.window.name = self.window_name(row)?;
                Some(s)
            })
            .collect()
    }

    /// Takes the sources a layout file holds back: each is found by the window's id and name.
    pub fn restore_sources(&mut self, saved: Vec<(Source, usize)>) {
        let mut links = Vec::new();
        for (mut s, row) in saved {
            if self.rows[row].kind != Kind::Workbook {
                continue;
            }
            s.window = Named::new(
                self.window_id(row).0,
                &self.window_name(row).unwrap_or_default(),
            );
            links.push(Link::new(s));
        }
        self.import.links = links;
        self.import.checked = None;
    }

    // -- reading again ----------------------------------------------------------------------

    /// Links of the book at `row`, or of its sheet `sheet` alone.
    fn link_indices(&self, row: usize, sheet: Option<usize>) -> Vec<usize> {
        let ids = self.links_of(self.window_id(row));
        let Some(k) = sheet else { return ids };
        let Some(Window::Workbook(b)) = self.window(row) else {
            return Vec::new();
        };
        let Some(name) = b.sheets.get(k).map(|s| s.name.clone()) else {
            return Vec::new();
        };
        ids.into_iter()
            .filter(|&i| self.import.links[i].src.sheet == name)
            .collect()
    }

    /// The menu item that reads the file of `row` (or its sheet `sheet`) again: its title and
    /// whether the file is there. `None` when nothing was imported from a file here.
    pub fn reimport_item(&self, row: usize, sheet: Option<usize>) -> Option<(String, bool)> {
        if !self.watching() {
            return None;
        }
        let idx = self.link_indices(row, sheet);
        let first = *idx.first()?;
        let mut files: Vec<&Path> = idx
            .iter()
            .map(|&i| self.import.links[i].src.path.as_path())
            .collect();
        files.sort();
        files.dedup();
        let present = idx
            .iter()
            .any(|&i| self.import.links[i].status != Status::Missing);
        let name = file_name(&self.import.links[first].src.path);
        Some(if !present {
            (format!("{name} is missing"), false)
        } else if files.len() == 1 {
            (format!("Re-import from {name}"), true)
        } else {
            (
                format!("Re-import from {}", plural(files.len(), "file", "files")),
                true,
            )
        })
    }

    /// Where the sources of `row` (or its sheet) are, for Show Source: the paths, one a line.
    pub fn source_paths(&self, row: usize, sheet: Option<usize>) -> Vec<(String, Status)> {
        let mut out: Vec<(String, Status)> = Vec::new();
        for i in self.link_indices(row, sheet) {
            let l = &self.import.links[i];
            let p = l.src.path.to_string_lossy().into_owned();
            if !out.iter().any(|(q, _)| *q == p) {
                out.push((p, l.status));
            }
        }
        out
    }

    /// Show Source: the book's inspector, which names every source file.
    pub fn show_source(&mut self, row: usize, sheet: Option<usize>) {
        self.inspector = true;
        if let Some(k) = sheet {
            self.show_sheet(row, k);
        }
        self.sel = crate::selection::Selection::None;
        let paths = self.source_paths(row, sheet);
        self.flash = paths.first().map(|(p, _)| format!("Source: {p}"));
    }

    /// Reads the files of the book at `row` (or only its sheet `sheet`) again. With `changed`
    /// only those the check found changed. The outcome is said in the status bar.
    pub fn reimport_book(&mut self, row: usize, changed: bool) {
        self.reimport_links(row, None, changed);
    }

    pub fn reimport_sheet(&mut self, row: usize, sheet: usize) {
        self.reimport_links(row, Some(sheet), false);
    }

    fn reimport_links(&mut self, row: usize, sheet: Option<usize>, changed: bool) {
        let idx: Vec<usize> = self
            .link_indices(row, sheet)
            .into_iter()
            .filter(|&i| !changed || matches!(self.import.links[i].status, Status::Changed(_)))
            .collect();
        if idx.is_empty() {
            self.flash = Some("Nothing to re-import here".into());
            return;
        }
        let mut done: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        // Each link is found again by its place after every step: a step changes no index, but
        // the list is cloned so the loop never holds it.
        let keys: Vec<(u32, String, Dest, Option<String>)> = idx
            .iter()
            .map(|&i| {
                let s = &self.import.links[i].src;
                (
                    s.window.id,
                    s.sheet.clone(),
                    s.dest,
                    s.columns.first().cloned(),
                )
            })
            .collect();
        for key in keys {
            let Some(i) = self.import.links.iter().position(|l| {
                let s = &l.src;
                (s.window.id, &s.sheet, s.dest, s.columns.first())
                    == (key.0, &key.1, key.2, key.3.as_ref())
            }) else {
                continue;
            };
            match self.reimport_link(i) {
                Ok((msg, mut n)) => {
                    done.push(msg);
                    notes.append(&mut n);
                }
                Err(e) => errors.push(e),
            }
        }
        self.reader_warnings.extend(notes.iter().cloned());
        if !errors.is_empty() {
            self.sheet_warning = Some(format!("Not re-imported: {}", errors.join("; ")));
        }
        if !done.is_empty() {
            let mut s = done.join("; ");
            for n in &notes {
                s.push_str("; ");
                s.push_str(n);
            }
            self.flash = Some(s);
        } else if errors.is_empty() {
            self.flash = Some("Nothing to re-import here".into());
        }
    }

    /// Reads link `k`'s file again under its settings and puts the data into the columns it
    /// made. Returns what was done and the notes about what could not be carried over.
    fn reimport_link(&mut self, k: usize) -> Result<(String, Vec<String>), String> {
        let src = self.import.links[k].src.clone();
        let file = file_name(&src.path);
        let Some(stamp) = stamp_of(&src.path) else {
            return Err(format!("{file} is missing"));
        };
        let loaded = exodus_import::load(&src.path, &src.settings, Limit::FULL)
            .map_err(|e| format!("{file}: {e}"))?;
        let table: &Table = loaded
            .tables
            .iter()
            .find(|(n, _)| !src.table_name.is_empty() && *n == src.table_name)
            .or_else(|| loaded.tables.get(src.table))
            .map(|(_, t)| t)
            .ok_or_else(|| format!("{file} has no longer the table {}", src.table_name))?;
        let row = self
            .row_of(WindowId(src.window.id))
            .ok_or_else(|| format!("the book of {file} is gone"))?;
        let sheet = match self.window(row) {
            Some(Window::Workbook(b)) => b.sheets.iter().position(|s| s.name == src.sheet),
            _ => None,
        }
        .ok_or_else(|| format!("the sheet {} is gone", src.sheet))?;
        let ws = self
            .worksheet(row, sheet)
            .ok_or_else(|| format!("the sheet {} is gone", src.sheet))?
            .clone();
        let (fresh, dates) = table.worksheet("", &table.roles());
        let numeric = self.new_column_numeric(row, sheet);
        let mut taken = self.taken_names(row, sheet);
        let mut columns = src.columns.clone();
        let mut ops: Vec<sheetedit::Op> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let mut added: Vec<(String, bool)> = Vec::new();
        let (mut masks, mut emptied, mut lost) = (0usize, Vec::new(), Vec::new());
        let mut at = ws.columns.len();
        for (i, nc) in fresh.columns.iter().enumerate() {
            if let Some(name) = src.columns.get(i) {
                let Some(col) = ws.columns.iter().position(|c| &c.name == name) else {
                    lost.push(name.clone());
                    continue;
                };
                let step = sheetedit::replace_column(&ws, col, nc.data.clone());
                let n = data_len(&nc.data);
                masks += ws.columns[col].mask.count_in(n..usize::MAX);
                ops.extend(step);
            } else {
                let name = sheetedit::next_name(&taken);
                taken.insert(name.clone());
                let mut c: Column = nc.clone();
                c.name = name.clone();
                c.designation = Designation::Y;
                if !numeric && let exodus_model::ColumnData::Numeric(v) = &c.data {
                    c.data = exodus_model::ColumnData::Mixed(
                        v.iter().map(|&x| exodus_model::Cell::Number(x)).collect(),
                    );
                }
                ops.push(sheetedit::Op::InsertColumn { at, column: c });
                at += 1;
                added.push((name.clone(), dates.contains(&nc.name)));
                columns.push(name);
            }
        }
        for name in src.columns.iter().skip(fresh.columns.len()) {
            if let Some(col) = ws.columns.iter().position(|c| &c.name == name) {
                ops.extend(sheetedit::empty_column(&ws, col));
                emptied.push(name.clone());
            }
        }
        if !lost.is_empty() {
            notes.push(format!(
                "{} not updated: renamed or deleted",
                lost.join(", ")
            ));
        }
        if !emptied.is_empty() {
            notes.push(format!(
                "{} left empty: no longer in {file}",
                emptied.join(", ")
            ));
        }
        if masks > 0 {
            notes.push(format!(
                "{} dropped: the rows are gone",
                plural(masks, "masked row", "masked rows")
            ));
        }
        let before = self.import.links[k].snap();
        let after = Snap {
            size: stamp.size,
            mtime: stamp.mtime,
            columns,
        };
        let msg = format!("Re-imported {file} ({})", plural(table.rows, "row", "rows"));
        if ops.is_empty() {
            let l = &mut self.import.links[k];
            l.set_snap(&after);
            l.base = after;
            l.status = Status::Fresh;
            l.dismissed = None;
            return Ok((format!("{file} has the same data"), notes));
        }
        let label = format!("Re-import {file}");
        if !self.run_sheet(row, sheet, ops, &label) {
            return Err(self
                .sheet_warning
                .take()
                .unwrap_or_else(|| format!("{file}: the sheet refused the data")));
        }
        let book = WindowId(src.window.id);
        let mark = self.import.made.len();
        for (name, date) in added {
            if date {
                self.date_cols
                    .insert((book, src.sheet.clone(), name.clone()));
                self.import.made.push(crate::importview::Made::Dates {
                    id: book,
                    sheet: src.sheet.clone(),
                    column: name,
                    source: file.clone(),
                });
            }
        }
        self.note_imported(mark);
        let at = self.history.done().count();
        let label = self.history.undo_label().unwrap_or(&label).to_string();
        let l = &mut self.import.links[k];
        l.steps.retain(|s| s.at < at);
        l.steps.push(Step {
            at,
            label,
            before,
            after: after.clone(),
        });
        if l.steps.len() > MAX_STEPS {
            l.steps.remove(0);
        }
        l.set_snap(&after);
        l.status = Status::Fresh;
        l.dismissed = None;
        Ok((msg, notes))
    }

    /// After an Undo or Redo: each link takes the state its latest step still done leaves it
    /// in (or the state it was imported in), and the files are looked at again.
    pub fn resync_sources(&mut self) {
        if self.import.links.is_empty() {
            return;
        }
        let done: Vec<(String, WindowId, String)> = self
            .history
            .done()
            .map(|c| {
                let s = c.sheet.as_deref();
                (
                    c.label.clone(),
                    s.map_or(WindowId::NONE, |s| s.book_id),
                    s.map(|s| s.sheet_name.clone()).unwrap_or_default(),
                )
            })
            .collect();
        for l in &mut self.import.links {
            let snap = l
                .steps
                .iter()
                .rev()
                .find(|s| {
                    s.at >= 1
                        && done.get(s.at - 1).is_some_and(|(label, id, sheet)| {
                            *label == s.label && id.0 == l.src.window.id && *sheet == l.src.sheet
                        })
                })
                .map(|s| s.after.clone())
                .unwrap_or_else(|| l.base.clone());
            l.set_snap(&snap);
        }
        self.check_sources_now();
    }
}

fn data_len(d: &exodus_model::ColumnData) -> usize {
    match d {
        exodus_model::ColumnData::Numeric(v) => v.len(),
        exodus_model::ColumnData::Text(v) => v.len(),
        exodus_model::ColumnData::Mixed(v) => v.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::importview::Chip;
    use exodus_import::Delimiter;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("exodus-reimport-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_remembered_file_and_settings_come_back_through_the_layout_file() {
        let d = dir("layout");
        let csv = d.join("runs.csv");
        std::fs::write(&csv, "t;v\n1,5;2,5\n2,5;3,5\n").unwrap();
        let (project, _) = crate::figure::tests::sample();
        let mut v = Viewer::from_project(project, "x.opj");
        v.open_import(vec![csv.clone()]);
        v.press_import(Chip::Delim(Delimiter::Semicolon));
        v.press_import(Chip::Import);
        if crate::platform::WEB {
            return;
        }
        assert_eq!(v.import.links.len(), 1);
        let before = v.import.links[0].src.clone();
        assert_eq!(before.settings.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(before.path, csv);
        assert_eq!(before.columns, vec!["A".to_string(), "B".to_string()]);
        let text = v.layout_text();
        assert!(text.starts_with("exodus-layout 6\n"), "{text}");
        let file = d.join("x.opj.exodus-layout");
        std::fs::write(&file, &text).unwrap();
        v.import.links.clear();
        v.read_layout(&file);
        assert_eq!(v.import.links.len(), 1);
        assert_eq!(v.import.links[0].src, before);
        // A new window of the same project finds the book by its id and name.
        assert_eq!(v.import.links[0].status, Status::Fresh);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_changed_file_is_seen_and_nothing_is_read_until_asked() {
        let d = dir("change");
        let csv = d.join("runs.csv");
        std::fs::write(&csv, "t,v\n1,2\n").unwrap();
        let (project, _) = crate::figure::tests::sample();
        let mut v = Viewer::from_project(project, "x.opj");
        v.open_import(vec![csv.clone()]);
        v.press_import(Chip::Import);
        if crate::platform::WEB {
            return;
        }
        assert!(!v.check_sources());
        std::fs::write(&csv, "t,v\n1,2\n3,4\n").unwrap();
        assert!(v.check_sources());
        assert!(v.import.links[0].pending());
        // The slow clock keeps running while a source is remembered, the bar is on offer, and
        // the book still holds one row.
        assert!(v.watching());
        let row = v.row_of(WindowId(v.import.links[0].src.window.id)).unwrap();
        assert!(v.source_bar_text(row).unwrap().can_reimport);
        assert_eq!(sheetedit::rows(v.worksheet(row, 0).unwrap()), 1);
        v.reimport_book(row, true);
        assert_eq!(sheetedit::rows(v.worksheet(row, 0).unwrap()), 2);
        assert!(!v.import.links[0].pending());
        std::fs::remove_file(&csv).unwrap();
        assert!(v.check_sources());
        assert_eq!(v.import.links[0].status, Status::Missing);
        assert!(!v.source_bar_text(row).unwrap().can_reimport);
        let _ = std::fs::remove_dir_all(&d);
    }
}
