//! Save, Save As and closing with unsaved changes, in the window: the document's file, the
//! sheets drawn over the window that ask or explain, and what they ask of the platform. The
//! rules (what is written, what is refused) are in `save.rs`; `docs/saving.md` describes both.
//!
//! What Save promises the person:
//!
//! * the file is written whole or not at all, and only when every sheet change can go in and
//!   the written file, read back, holds every sheet as the window has it;
//! * before the file is first overwritten, it is kept as it was in `<file>.exodus-backup`;
//!   an existing backup is never replaced (delete it to keep a newer state);
//! * a file changed on disk since it was read is never overwritten, nor a read-only one;
//! * the axes of the file's own graphs (range, scale, ticks, title) are written like sheet
//!   changes; fits are not written into the file, and the close question says so when there
//!   are some.

use crate::paint::{Painter, sans, with_alpha};
use crate::platform::{Event, MouseButton, Redraw, Request};
use crate::save::{self, Refused};
use crate::textedit::{KEY_ENTER, KEY_ESC, KEY_RETURN};
use crate::view::Viewer;
use exodus_model::{Project, Window};
use exodus_scene::{Color, HAlign, Point, Rect, TextMetrics};
use std::path::{Path, PathBuf};

/// The page holds the file as bytes: nothing to read back or keep a backup of.
const WEB: bool = cfg!(target_arch = "wasm32");

const KEY_D: u16 = 2;
const KEY_PERIOD: u16 = 47;

/// The file a window shows, as last read or written.
#[derive(Clone, Debug)]
pub struct Document {
    pub path: PathBuf,
    /// The file's bytes as read or last written: what a save edits, and what the file on
    /// disk must still be before it is overwritten.
    pub bytes: Vec<u8>,
}

impl Document {
    pub fn name(&self) -> String {
        file_name(&self.path)
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into())
}

/// What a sheet over the window asks or explains.
#[derive(Clone, Debug, PartialEq)]
pub enum SaveSheet {
    /// "Save changes to ...?" before the window closes.
    Close,
    /// Nothing was written: these changes cannot go into the file.
    Refused { items: Vec<Refused> },
    /// Nothing was written, for this reason (the disk, a file changed elsewhere).
    Failed { title: String, message: String },
}

/// The buttons of the sheets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Save,
    DontSave,
    Cancel,
    Ok,
    CopyWithout,
    SaveAs,
    /// Close without saving when there is nothing Save could write.
    Discard,
    /// Back to the field whose typed text the cell has not taken (the window stays).
    KeepEditing,
    /// Drop that typed text, then close or ask about the other changes.
    DropTyped,
}

impl Button {
    fn title(self) -> &'static str {
        match self {
            Button::Save => "Save",
            Button::DontSave => "Don\u{2019}t Save",
            Button::Cancel => "Cancel",
            Button::Ok => "OK",
            Button::CopyWithout => "Save a Copy Without Them\u{2026}",
            Button::SaveAs => "Save As\u{2026}",
            Button::Discard => "Close",
            Button::KeepEditing => "Keep Editing",
            Button::DropTyped => "Close Without It",
        }
    }
}

/// What the save panel that is open is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Save As: the window then shows the new file.
    SaveAs { close_after: bool },
    /// A copy without the refused changes; the window keeps its file.
    CopyWithout,
    /// Export Graph: a figure file, nothing to do with the document.
    Export,
}

/// The saving state of a window.
#[derive(Debug, Default)]
pub struct SaveState {
    /// `None` for a project made in memory (offscreen checks): nothing to save to.
    pub doc: Option<Document>,
    pub sheet: Option<SaveSheet>,
    /// For the platform, collected after every event.
    pub requests: Vec<Request>,
    /// The person chose: the window may close without asking again.
    pub close_ok: bool,
    pub panel: Option<Purpose>,
    /// The sheets the last copy without refused changes left as the file has them.
    pub left_out: Vec<String>,
    /// The backup the last write kept, said with the save's own message (which the next
    /// action clears), not as a lasting status note.
    pub backup: Option<String>,
    /// Per (book, sheet): whether the document's file stores a new column of numbers as numeric
    /// (`ProjectEdit::new_column_stores_numbers`). Filled on the first ask from the file's
    /// bytes, dropped when a save changes them.
    pub new_numeric: Option<std::collections::BTreeMap<(exodus_model::WindowId, String), bool>>,
    /// The writer, opened on the document's bytes for `ProjectEdit::axis_support`, and what it
    /// answered per axis. Both are dropped when a save changes the bytes.
    pub axis_pe: Option<Option<exodus_opj::ProjectEdit>>,
    pub axis_support:
        std::collections::BTreeMap<(exodus_model::WindowId, usize, bool), exodus_opj::AxisSupport>,
}

impl SaveState {
    /// What the document's file can store of axis `axis` of layer `layer` of graph `graph`;
    /// `None` where there is no file to ask.
    pub fn axis_support(
        &mut self,
        graph: exodus_model::WindowId,
        layer: usize,
        axis: exodus_opj::GraphAxis,
    ) -> Option<exodus_opj::AxisSupport> {
        let key = (graph, layer, axis == exodus_opj::GraphAxis::X);
        if let Some(s) = self.axis_support.get(&key) {
            return Some(s.clone());
        }
        let doc = self.doc.as_ref()?;
        let pe = self
            .axis_pe
            .get_or_insert_with(|| exodus_opj::ProjectEdit::open(doc.bytes.clone()).ok())
            .as_mut()?;
        let s = pe.axis_support(graph, layer, axis);
        self.axis_support.insert(key, s.clone());
        Some(s)
    }

    /// Whether a new column of numbers on `book`/`sheet` is stored numeric in this document's
    /// file; `true` where there is no file to ask (a project made in memory, an unreadable one).
    pub fn new_column_numeric(&mut self, book: exodus_model::WindowId, sheet: &str) -> bool {
        let Some(doc) = &self.doc else { return true };
        let map = self.new_numeric.get_or_insert_with(|| {
            let Ok(pe) = exodus_opj::ProjectEdit::open(doc.bytes.clone()) else {
                return Default::default();
            };
            save::sheet_names(&pe.original().project)
                .into_iter()
                .map(|(b, s)| {
                    let numeric = pe.new_column_stores_numbers(b, &s);
                    ((b, s), numeric)
                })
                .collect()
        });
        map.get(&(book, sheet.to_string())).copied().unwrap_or(true)
    }
}

/// A sheet as laid out: its panel, its text lines (with their style), its buttons.
pub struct SheetGeom {
    pub panel: Rect,
    /// Text, bold, colour is muted, top y of the line.
    pub lines: Vec<(String, bool, bool, f64)>,
    pub buttons: Vec<(Button, Rect)>,
    /// The button Return presses.
    pub default: Button,
    pub hint: String,
}

const WIDTH: f64 = 520.0;

const SESSION: &str = "Fits, and workbooks or sheets imported here, are not written into the file: they last for this session only. Graphs made in Exodus stay in their companion file.";
const LINE: f64 = 17.0;

impl Viewer {
    /// Whether the files lack changes the window has: a cell, row, column or label step of a
    /// sheet the file holds, or an axis step of a graph the file holds, since it was opened or
    /// saved, or graphs made here whose companion file could not be written.
    pub fn edited(&self) -> bool {
        let file_axes = |c: &crate::edit::Command| {
            c.changes.iter().any(|a| !self.made_here(a.axis.graph))
                || c.style.as_ref().is_some_and(|s| !self.made_here(s.graph))
        };
        self.save.doc.is_some() && (self.history.dirty_with(&file_axes) || self.newgraph.failed)
    }

    /// Changes that last only for this session: fits, cells of books made here (fit curves).
    /// Save does not write them.
    pub fn session_only(&self) -> bool {
        self.history.has_unwritten_sheet_change()
            || self.history.any_done(|c| c.fit.is_some())
            || self.import.has_unsaved(&self.project)
    }

    /// Whether closing now would lose something, so the window asks first: unsaved sheet
    /// changes, a cell being typed into, or changes that last only for this session.
    pub fn needs_asking(&self) -> bool {
        self.save.doc.is_some()
            && (self.edited() || self.cell_edit.is_some() || self.session_only())
    }

    /// The window wants to close: yes when nothing would be lost; otherwise the close
    /// question opens and the answer comes later as a request.
    pub fn request_close(&mut self) -> bool {
        if self.save.close_ok {
            return true;
        }
        match self.save.sheet {
            // The question is open already: its answer decides.
            Some(SaveSheet::Close) => return false,
            // A sheet explaining a failed save is open: a close or quit waiting stops here.
            Some(_) => {
                self.save.requests.push(Request::KeepOpen);
                return false;
            }
            None => {}
        }
        // A cell being typed into is stored first; one the sheet refused stays open, and the
        // close question names it before anything else. No save was asked, so the status bar
        // says nothing about saving.
        self.store_cell();
        if !self.needs_asking() {
            return true;
        }
        self.save.sheet = Some(SaveSheet::Close);
        false
    }

    /// Stores the cell being typed into before a save. A value the cell refused, or text
    /// waiting for its second Return, is neither stored nor dropped: the field stays open with
    /// its reason, nothing is saved, and the status bar says why. Returns whether the save
    /// may go on.
    fn settle_cell_for_save(&mut self) -> bool {
        if self.store_cell() {
            return true;
        }
        let what = self.pending_cell().map(|(w, _)| w).unwrap_or_default();
        self.flash = Some(format!(
            "Not saved: {what} holds typed text the cell has not taken. Press Return to answer \
             its question, or Esc to cancel the edit, then save."
        ));
        false
    }

    /// Stores the cell being typed into when it takes what was typed. Returns false while a
    /// field stays open with text the cell has not taken.
    fn store_cell(&mut self) -> bool {
        self.cell_edit.is_none() || self.commit_cell(None, false)
    }

    /// The open field holding text its cell has not taken: the cell's name (`B[1]`, or the
    /// column field's label) and the text.
    pub fn pending_cell(&self) -> Option<(String, String)> {
        let e = self.cell_edit.as_ref()?;
        let what = match e.target {
            crate::sheetview::Target::Cell(p) => self
                .worksheet(e.book_row, e.sheet)
                .map(|ws| crate::sheetedit::cell_name(ws, p.row, p.col))
                .unwrap_or_default(),
            crate::sheetview::Target::Meta { field, .. } => field.label().to_string(),
        };
        Some((what, e.edit.text.clone()))
    }

    fn doc_name(&self) -> String {
        self.save
            .doc
            .as_ref()
            .map_or_else(|| self.file.clone(), Document::name)
    }

    /// File > Save: writes the sheet changes into the file, or explains why nothing was
    /// written. With `close_after`, the window closes once it is saved.
    pub fn save_document(&mut self, close_after: bool) {
        if !self.settle_cell_for_save() {
            self.save.requests.push(Request::KeepOpen);
            return;
        }
        // The companion files are written as they change; one that failed is tried again.
        self.persist_layout();
        let Some(path) = self.save.doc.as_ref().map(|d| d.path.clone()) else {
            self.flash = Some("This window has no file to save to".into());
            return;
        };
        match self.write(&path, true, false) {
            Ok((0, _)) => {
                self.history.mark_saved();
                self.flash = Some(format!("{} has no changes to save", self.doc_name()));
                self.finish(close_after);
            }
            Ok(_) => {
                self.history.mark_saved();
                self.say_saved(&format!("Saved {}", self.doc_name()));
                self.finish(close_after);
            }
            Err(sheet) => self.stop(sheet),
        }
    }

    fn finish(&mut self, close_after: bool) {
        if close_after {
            self.save.close_ok = true;
            self.save.requests.push(Request::Close);
        }
    }

    /// A sheet that explains why nothing was written; a close or quit waiting on it stops.
    fn stop(&mut self, sheet: SaveSheet) {
        self.save.sheet = Some(sheet);
        self.save.requests.push(Request::KeepOpen);
    }

    fn say_saved(&mut self, what: &str) {
        let mut s = match save::take_delivery() {
            Some(true) => format!("Saved to {}", self.doc_name()),
            Some(false) => format!(
                "Downloaded {}: this browser cannot write to the original file",
                self.doc_name()
            ),
            None => what.to_string(),
        };
        if let Some(b) = self.save.backup.take() {
            s.push_str(&format!("; the file as it was is kept as {b}"));
        }
        if self.session_only() {
            s.push_str("; fits stay in Exodus, not in the file");
        }
        if self.newgraph.failed {
            s.push_str("; the graphs made here could not be written (see the status bar)");
        }
        self.flash = Some(s);
    }

    /// File > Save As: the save panel, in the file's folder, for the file's own extension.
    pub fn save_as(&mut self, close_after: bool) {
        if !self.settle_cell_for_save() {
            self.save.requests.push(Request::KeepOpen);
            return;
        }
        self.ask_panel(Purpose::SaveAs { close_after }, "");
    }

    fn ask_panel(&mut self, purpose: Purpose, suffix: &str) {
        let Some(doc) = &self.save.doc else {
            self.flash = Some("This window has no file to save from".into());
            return;
        };
        self.save.requests.push(Request::SavePanel {
            directory: doc.path.parent().map(Path::to_path_buf),
            name: save::proposed_name(&doc.path, suffix),
            extension: save::extension(&doc.path),
        });
        self.save.panel = Some(purpose);
    }

    /// The save panel closed with `chosen` (or was cancelled). `open` names the files other
    /// windows show, which a Save As never replaces.
    pub fn panel_done(&mut self, chosen: Option<PathBuf>, open: &[PathBuf]) {
        let purpose = self.save.panel.take();
        if purpose == Some(Purpose::Export) {
            return self.export_panel_done(chosen);
        }
        let (Some(purpose), Some(chosen), Some(doc)) = (purpose, chosen, &self.save.doc) else {
            if matches!(purpose, Some(Purpose::SaveAs { close_after: true })) {
                self.save.requests.push(Request::KeepOpen);
            }
            return;
        };
        let target = save::target_path(&chosen, &save::extension(&doc.path));
        // On the web every Save As hands the bytes over, even to the name the project has.
        let own = !WEB && save::same_file(&target, &doc.path);
        if !own && open.iter().any(|o| save::same_file(&target, o)) {
            return self.stop(SaveSheet::Failed {
                title: "Nothing was saved".into(),
                message: format!(
                    "{} is open in another window. Close it there first, or choose another name.",
                    file_name(&target)
                ),
            });
        }
        match purpose {
            Purpose::SaveAs { close_after } if own => self.save_document(close_after),
            Purpose::SaveAs { close_after } => self.save_as_to(&target, close_after),
            Purpose::CopyWithout if own => self.stop(SaveSheet::Failed {
                title: "The copy was not saved".into(),
                message: format!(
                    "A copy without some changes cannot replace {} itself. Choose another name.",
                    doc.name()
                ),
            }),
            Purpose::CopyWithout => self.copy_without(&target),
            Purpose::Export => {}
        }
    }

    fn save_as_to(&mut self, target: &Path, close_after: bool) {
        let Some(from) = self.save.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        if let Err(sheet) = self.write(target, false, false) {
            return self.stop(sheet);
        }
        let name = file_name(target);
        if let Some(doc) = self.save.doc.as_mut() {
            doc.path = target.to_path_buf();
        }
        self.file = name.clone();
        self.history.mark_saved();
        // The layout and the graphs made here move with the document: written fresh beside
        // it from what the window has, never copied from whatever lay there.
        let moved = self.move_companions(&from, target);
        self.save
            .requests
            .push(Request::Moved(target.to_path_buf()));
        self.say_saved(&format!("Saved as {name}"));
        if !moved.is_empty() {
            self.status_note = Some(format!(
                "Layout or graphs not written: {}",
                moved.join("; ")
            ));
        }
        self.finish(close_after);
    }

    /// Points the companion files at `to` and writes them there as they are now. A graphs file
    /// Exodus could not read is copied unchanged (it is never rewritten). Every file is
    /// tried; returns what failed.
    fn move_companions(&mut self, from: &Path, to: &Path) -> Vec<String> {
        let mut failed = Vec::new();
        if self.newgraph.path.is_some() {
            let dst = crate::graphstore::path_for(to);
            if self.newgraph.frozen.is_some() {
                let src = crate::graphstore::path_for(from);
                if let Err(e) = std::fs::read(&src).and_then(|b| save::write_atomic(&dst, &b)) {
                    failed.push(format!("{}: {e}", dst.display()));
                }
            } else {
                // A graphs file left from an earlier file of that name must not join it.
                match std::fs::remove_file(&dst) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => failed.push(format!("{}: {e}", dst.display())),
                }
                self.newgraph.saved.clear();
            }
            self.newgraph.path = Some(dst);
        }
        if self.layout_path.is_some() {
            self.layout_path = Some(crate::interact::layout_path_for(to));
            self.saved_layout.clear();
        }
        let note = self.status_note.take();
        self.persist_layout();
        if let Some(n) = std::mem::replace(&mut self.status_note, note) {
            failed.push(n);
        }
        failed
    }

    /// Writes the window's layout and graphs made here beside a copy at `to`, without moving
    /// the window to it. Every file is tried; returns what failed.
    fn companions_for_copy(&self, from: &Path, to: &Path) -> Vec<String> {
        let mut failed = Vec::new();
        let mut put = |dst: PathBuf, text: Option<String>| {
            let r = match text {
                Some(t) => save::write_atomic(&dst, t.as_bytes()),
                None => match std::fs::remove_file(&dst) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    r => r,
                },
            };
            if let Err(e) = r {
                failed.push(format!("{}: {e}", dst.display()));
            }
        };
        if self.layout_path.is_some() {
            put(
                crate::interact::layout_path_for(to),
                Some(self.layout_text()),
            );
        }
        if self.newgraph.path.is_some() {
            let dst = crate::graphstore::path_for(to);
            if self.newgraph.frozen.is_some() {
                match std::fs::read(crate::graphstore::path_for(from)) {
                    Ok(b) => {
                        if let Err(e) = save::write_atomic(&dst, &b) {
                            failed.push(format!("{}: {e}", dst.display()));
                        }
                    }
                    Err(e) => failed.push(format!("{}: {e}", dst.display())),
                }
            } else {
                put(dst, self.companion_text());
            }
        }
        failed
    }

    fn copy_without(&mut self, target: &Path) {
        let Some(from) = self.save.doc.as_ref().map(|d| d.path.clone()) else {
            return;
        };
        match self.write(target, false, true) {
            Ok((_, left)) => {
                let failed = self.companions_for_copy(&from, target);
                // The count the sheet gave (changes that cannot be written); the sheets left
                // out with them are named, not counted again.
                let kept = std::mem::take(&mut self.save.left_out);
                self.flash = Some(format!(
                    "Saved {} without {} that cannot be written ({} as the file has {}); this window still shows {} with every change, unsaved",
                    file_name(target),
                    crate::draw::plural(left, "change", "changes"),
                    kept.join("; "),
                    if kept.len() == 1 { "it" } else { "them" },
                    self.doc_name()
                ));
                if !failed.is_empty() {
                    self.status_note = Some(format!(
                        "Layout or graphs not written: {}",
                        failed.join("; ")
                    ));
                }
            }
            Err(sheet) => self.stop(sheet),
        }
    }

    /// Writes the sheets into `target`. `own`: it is the document's file, which must still be
    /// as read, writable, and is kept in a backup before it is first overwritten. `without`:
    /// the sheets with refused changes are left out instead of refusing everything. Returns
    /// how many edits went in and how many changes were left out.
    fn write(
        &mut self,
        target: &Path,
        own: bool,
        without: bool,
    ) -> Result<(usize, usize), SaveSheet> {
        let doc = self.save.doc.as_ref().ok_or_else(|| SaveSheet::Failed {
            title: "Nothing was saved".into(),
            message: "This window has no file.".into(),
        })?;
        let name = doc.name();
        let failed = |message: String| SaveSheet::Failed {
            title: format!("{name} was not saved"),
            message,
        };
        // On the web the page holds the bytes it was given: no disk to read back, and a
        // backup would be one more download.
        if own && !WEB {
            // Never overwrite what another program wrote since the file was read.
            match std::fs::read(&doc.path) {
                Ok(b) if b == doc.bytes => {}
                Ok(_) => {
                    return Err(failed(format!(
                        "{name} changed on disk after Exodus read it, perhaps in another program. Saving would overwrite that version, so nothing was written. Save As keeps both."
                    )));
                }
                Err(e) => {
                    return Err(failed(format!(
                        "{name} cannot be read back from disk ({e}), so it is not overwritten. Save As writes a new file."
                    )));
                }
            }
        }
        // A read-only file is not replaced behind its owner's back (renaming over it would).
        if std::fs::metadata(target).is_ok_and(|m| m.permissions().readonly()) {
            return Err(failed(format!(
                "{} is read-only, so nothing was written. Save As writes a new file.",
                file_name(target)
            )));
        }
        let mut built = if without {
            save::build_without(&doc.bytes, &self.project, &self.computed)
        } else {
            save::build(doc.bytes.clone(), &self.project, &self.computed)
        }
        .map_err(|e| {
            failed(format!(
                "Exodus cannot write into this file: {e}. The file is unchanged."
            ))
        })?;
        // Imported workbooks, sheets and date columns: the writer cannot make them, so each is
        // refused with its reason (`importview.rs`).
        built.refused.extend(self.import.unsaved(&self.project));
        if !without && !built.refused.is_empty() {
            return Err(SaveSheet::Refused {
                items: built.refused,
            });
        }
        if own && built.steps == 0 {
            return Ok((0, 0));
        }
        // The bytes are verified by now: the file as it was is kept once, and only then is it
        // replaced. An existing backup stays as it is.
        let mut backup_note = None;
        if own && !WEB {
            let b = save::backup_path(&doc.path);
            match std::fs::symlink_metadata(&b) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    save::write_atomic(&b, &doc.bytes).map_err(|e| {
                        failed(format!(
                            "The backup {} could not be written ({e}), so the file was not overwritten.",
                            file_name(&b)
                        ))
                    })?;
                    backup_note = Some(file_name(&b));
                }
                Err(e) => {
                    return Err(failed(format!(
                        "The backup {} cannot be checked ({e}), so the file was not overwritten.",
                        file_name(&b)
                    )));
                }
            }
        }
        save::write_atomic(target, &built.bytes).map_err(|e| {
            failed(format!(
                "Writing {} failed: {e}. The file on disk is as it was.",
                file_name(target)
            ))
        })?;
        let left = built.refused.len() - built.left_with;
        self.save.left_out = built
            .left_out
            .iter()
            .map(|(_, b, s)| format!("{b}, {s}"))
            .collect();
        let steps = built.steps;
        // The document's file (or, after Save As, its new one) now holds exactly these bytes;
        // a copy without some changes is not the document.
        if !without && let Some(doc) = self.save.doc.as_mut() {
            doc.bytes = built.bytes;
            self.save.new_numeric = None;
            self.save.axis_pe = None;
            self.save.axis_support.clear();
            if let Some(shown) = built.shown {
                self.adopt_recomputed(&shown);
            }
        }
        self.save.backup = backup_note;
        Ok((steps, left))
    }

    /// The cells the file stores as cell formulas or links, as Origin computes them from the
    /// written file (`save::Built::shown`): an edit of the cells they read changes them, in
    /// this book or another.
    fn adopt_recomputed(&mut self, shown: &Project) {
        for row in 0..self.rows.len() {
            let id = self.window_id(row);
            let Some(Window::Workbook(new)) = shown.root.window(id) else {
                continue;
            };
            let Some(Window::Workbook(old)) = self.project.root.window_mut(id) else {
                continue;
            };
            if old.sheets == new.sheets {
                continue;
            }
            old.sheets.clone_from(&new.sheets);
            self.sheet_changed(row);
        }
    }

    // -- the sheets ----------------------------------------------------------------------

    /// The open sheet laid out over the window.
    pub fn sheet_geom(&self) -> Option<SheetGeom> {
        let sheet = self.save.sheet.as_ref()?;
        let name = self.doc_name();
        let mut text: Vec<(String, bool, bool)> = Vec::new();
        // Wrapped by the width each line is drawn at (13 pt bold, 12 pt), measured.
        let ui = self.ui;
        let para = |s: &str, bold: bool, muted: bool, text: &mut Vec<(String, bool, bool)>| {
            let size = if bold { 13.0 } else { 12.0 };
            let measure = |t: &str| ui.width(&sans(t, size, bold, Color::BLACK));
            for l in crate::paint::wrap_width(s, WIDTH - 48.0, &measure) {
                text.push((l, bold, muted));
            }
        };
        let (buttons, default, hint): (Vec<Button>, Button, &str) = match sheet {
            // Typed text the cell has not taken comes first: closing would lose it, so the
            // question names it, and only a button that says so drops it (Return and Esc go
            // back to the field).
            SaveSheet::Close if let Some((what, typed)) = self.pending_cell() => {
                para(
                    &format!("Close \u{201c}{name}\u{201d}?"),
                    true,
                    false,
                    &mut text,
                );
                let why = self
                    .cell_edit
                    .as_ref()
                    .and_then(|c| c.refusal.as_deref())
                    .map(|r| {
                        let r = r.split(". Return again").next().unwrap_or("");
                        r.trim_end_matches(". Esc cancels.").trim_end_matches('.')
                    })
                    .filter(|r| !r.is_empty())
                    .map_or_else(String::new, |r| format!(": {r}"));
                para(
                    &format!("{what} holds \u{201c}{typed}\u{201d}, not stored{why}."),
                    false,
                    false,
                    &mut text,
                );
                let after = if self.edited() || self.session_only() {
                    " and then asks about the other changes"
                } else {
                    ""
                };
                para(
                    &format!(
                        "Keep Editing goes back to the cell. Close Without It drops the text{after}."
                    ),
                    false,
                    true,
                    &mut text,
                );
                (
                    vec![Button::DropTyped, Button::KeepEditing],
                    Button::KeepEditing,
                    "Return or Esc keeps editing",
                )
            }
            SaveSheet::Close if self.edited() => {
                para(
                    &format!("Save changes to \u{201c}{name}\u{201d}?"),
                    true,
                    false,
                    &mut text,
                );
                para(
                    "Your changes are lost if you don\u{2019}t save them.",
                    false,
                    true,
                    &mut text,
                );
                if self.session_only() {
                    para(SESSION, false, true, &mut text);
                }
                (
                    vec![Button::DontSave, Button::Cancel, Button::Save],
                    Button::Save,
                    concat!(
                        "Return saves \u{b7} Esc cancels \u{b7} ",
                        crate::platform::keys!("D"),
                        " does not save"
                    ),
                )
            }
            SaveSheet::Close => {
                para(
                    &format!("Close \u{201c}{name}\u{201d}?"),
                    true,
                    false,
                    &mut text,
                );
                if self.session_only() {
                    para(SESSION, false, true, &mut text);
                }
                (
                    vec![Button::Cancel, Button::Discard],
                    Button::Discard,
                    "Return closes \u{b7} Esc cancels",
                )
            }
            SaveSheet::Refused { items } => {
                para(
                    &format!(
                        "Nothing was saved: {} cannot be written to \u{201c}{name}\u{201d} yet",
                        crate::draw::plural(items.len(), "change", "changes")
                    ),
                    true,
                    false,
                    &mut text,
                );
                para(
                    "The file is unchanged and every change is still here.",
                    false,
                    true,
                    &mut text,
                );
                text.push((String::new(), false, false));
                const SHOWN: usize = 8;
                for r in items.iter().take(SHOWN) {
                    para(
                        &format!("{} ({}): {}", r.subject, r.change, r.why),
                        false,
                        false,
                        &mut text,
                    );
                }
                if items.len() > SHOWN {
                    para(
                        &format!("and {} more", items.len() - SHOWN),
                        false,
                        true,
                        &mut text,
                    );
                }
                (
                    vec![Button::CopyWithout, Button::Ok],
                    Button::Ok,
                    "Return or Esc closes",
                )
            }
            SaveSheet::Failed { title, message } => {
                para(title, true, false, &mut text);
                para(message, false, true, &mut text);
                (
                    vec![Button::SaveAs, Button::Ok],
                    Button::Ok,
                    "Return or Esc closes",
                )
            }
        };
        let c = self.chrome();
        let top = c.title.y + c.title.height;
        let h = 22.0 + text.len() as f64 * LINE + 24.0 + 28.0 + 30.0;
        let panel = Rect {
            x: (self.size.width - WIDTH) / 2.0,
            y: top,
            width: WIDTH,
            height: h,
        };
        let mut y = panel.y + 22.0;
        let lines = text
            .into_iter()
            .map(|(s, b, m)| {
                let l = (s, b, m, y);
                y += LINE;
                l
            })
            .collect();
        // Buttons: the default at the right edge, Cancel left of it; Don't Save, Save a Copy
        // and Save As at the left edge.
        let by = panel.y + panel.height - 30.0 - 28.0;
        let mut rects = Vec::new();
        let mut right = panel.x + panel.width - 20.0;
        let mut left = panel.x + 20.0;
        let at_left = |b: &Button| {
            matches!(
                b,
                Button::DontSave | Button::CopyWithout | Button::SaveAs | Button::DropTyped
            )
        };
        let width = |b: Button| {
            (self.ui.width(&sans(b.title(), 13.0, false, Color::BLACK)) + 28.0).max(84.0)
        };
        for &b in buttons.iter().filter(|b| at_left(b)) {
            let w = width(b);
            rects.push((
                b,
                Rect {
                    x: left,
                    y: by,
                    width: w,
                    height: 28.0,
                },
            ));
            left += w + 10.0;
        }
        for &b in buttons.iter().rev().filter(|b| !at_left(b)) {
            let w = width(b);
            right -= w;
            rects.push((
                b,
                Rect {
                    x: right,
                    y: by,
                    width: w,
                    height: 28.0,
                },
            ));
            right -= 10.0;
        }
        Some(SheetGeom {
            panel,
            lines,
            buttons: rects,
            default,
            hint: hint.into(),
        })
    }

    pub fn draw_save_sheet(&self, p: &mut Painter<'_>) {
        let Some(g) = self.sheet_geom() else {
            return;
        };
        let th = p.th;
        // The window dims behind the sheet, as behind AppKit's.
        p.fill(
            Rect {
                x: 0.0,
                y: g.panel.y,
                width: self.size.width,
                height: (self.size.height - g.panel.y).max(0.0),
            },
            with_alpha(Color::BLACK, if th.text.r > 128 { 0.35 } else { 0.18 }),
        );
        p.shadow(g.panel);
        p.round(g.panel, 10.0, Some(th.side), Some(th.line));
        let x = g.panel.x + 24.0;
        for (s, bold, muted, y) in &g.lines {
            let col = if *muted { th.muted } else { th.text };
            let size = if *bold { 13.0 } else { 12.0 };
            p.text(x, y + LINE / 2.0, s, size, *bold, col, HAlign::Left);
        }
        for (b, r) in &g.buttons {
            let on = *b == g.default;
            let (bg, fg, edge) = if on {
                (th.accent, th.on_accent, None)
            } else {
                (th.field, th.text, Some(th.line))
            };
            p.round(*r, 6.0, Some(bg), edge);
            p.text(
                r.x + r.width / 2.0,
                r.y + r.height / 2.0,
                b.title(),
                13.0,
                false,
                fg,
                HAlign::Center,
            );
        }
        p.text(
            g.panel.x + g.panel.width - 20.0,
            g.panel.y + g.panel.height - 14.0,
            &g.hint,
            11.0,
            false,
            th.muted,
            HAlign::Right,
        );
    }

    /// While a sheet is open it takes every key and click; the window behind waits.
    pub fn save_sheet_event(&mut self, e: &Event) -> Option<Redraw> {
        self.save.sheet.as_ref()?;
        match e {
            Event::KeyDown { key, mods, .. } => {
                let close = matches!(self.save.sheet, Some(SaveSheet::Close));
                // Cmd-D only where the sheet has Don't Save: never as a way to drop typed text.
                let dont = self
                    .sheet_geom()
                    .is_some_and(|g| g.buttons.iter().any(|(b, _)| *b == Button::DontSave));
                let pressed = match *key {
                    KEY_RETURN | KEY_ENTER => self.sheet_geom().map(|g| g.default),
                    KEY_ESC => Some(if close { Button::Cancel } else { Button::Ok }),
                    KEY_PERIOD if mods.cmd => Some(if close { Button::Cancel } else { Button::Ok }),
                    KEY_D if mods.cmd && close && dont => Some(Button::DontSave),
                    _ => None,
                };
                if let Some(b) = pressed {
                    self.press_button(b);
                }
                Some(Redraw::Yes)
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let hit = self
                    .sheet_geom()
                    .and_then(|g| g.buttons.into_iter().find(|(_, r)| inside(*r, *pos)))
                    .map(|(b, _)| b);
                if let Some(b) = hit {
                    self.press_button(b);
                }
                Some(Redraw::Yes)
            }
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => None,
            _ => Some(Redraw::No),
        }
    }

    pub fn press_button(&mut self, b: Button) {
        let sheet = self.save.sheet.take();
        match b {
            Button::Save => self.save_document(true),
            Button::DontSave | Button::Discard => {
                self.save.close_ok = true;
                self.save.requests.push(Request::Close);
            }
            Button::Cancel | Button::KeepEditing => self.save.requests.push(Request::KeepOpen),
            Button::DropTyped => {
                if let Some((what, typed)) = self.pending_cell() {
                    self.cell_edit = None;
                    self.lost_note = Some(format!(
                        "{what} not changed: \u{201c}{typed}\u{201d} dropped on closing"
                    ));
                }
                // The other changes still decide: their question, or the window closes.
                if self.needs_asking() {
                    self.save.sheet = Some(SaveSheet::Close);
                } else {
                    self.save.close_ok = true;
                    self.save.requests.push(Request::Close);
                }
            }
            Button::Ok => {}
            Button::CopyWithout => {
                if matches!(sheet, Some(SaveSheet::Refused { .. })) {
                    self.ask_panel(Purpose::CopyWithout, " copy");
                }
            }
            Button::SaveAs => self.save_as(false),
        }
    }
}

/// Offscreen renders of saving (`EXODUS_UI_ONLY=save exodus --ui <file> <dir>`): a copy of
/// `file` in `dir` is opened, edited and saved; `file` is only read.
pub fn preview_states(file: &str, dir: &Path, dark: bool) -> Result<(), String> {
    use crate::platform::{Size, render_frame_png};
    use crate::rows::Kind;
    use crate::sheetedit::{self, Meta, Value};
    let tone = if dark { "dark" } else { "light" };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let work = dir.join(format!("work-{tone}"));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let src = Path::new(file);
    let copy = work.join(src.file_name().ok_or("no file name")?);
    std::fs::copy(src, &copy).map_err(|e| e.to_string())?;
    for c in save::companions(&copy) {
        let _ = std::fs::remove_file(c);
    }
    let _ = std::fs::remove_file(save::backup_path(&copy));
    let mut v = Viewer::open_with_layout(&copy.to_string_lossy())?;
    v.preview = true;
    v.motion.off = true;
    v.system_dark = dark;
    v.mode = crate::theme::Mode::System;
    v.handle(Event::Resize(Size {
        width: 1440.0,
        height: 900.0,
    }));
    let shot = |v: &mut Viewer, name: &str| -> Result<(), String> {
        let frame = v.paint();
        let png = render_frame_png(&frame, 2.0).map_err(|e| format!("{name}: {e}"))?;
        let path = dir.join(format!("{name}-{tone}.png"));
        std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
        eprintln!("wrote {}", path.display());
        Ok(())
    };
    let book = (0..v.rows.len())
        .find(|&r| v.rows[r].kind == Kind::Workbook)
        .ok_or("no workbook")?;
    v.ws.open(book);
    // A cell and a label changed: the title says Edited, the close button has its dot.
    let ws = v.worksheet(book, 0).ok_or("no sheet")?.clone();
    let ops = sheetedit::set_cells(&ws, 0, 0, &[Value::Number(42.5)], true)?;
    v.run_sheet(book, 0, ops, "Typing");
    let ws = v.worksheet(book, 0).ok_or("no sheet")?.clone();
    if ws.columns.len() > 1 {
        let meta = Meta {
            units: "mV".into(),
            ..sheetedit::meta(&ws.columns[1])
        };
        v.run_sheet(book, 0, sheetedit::set_meta(&ws, 1, meta), "Units");
    }
    // An axis range of a graph the file holds too, which Save writes like the sheets.
    if let Some(g) = (0..v.rows.len()).find(|&r| v.rows[r].kind == Kind::Graph) {
        let id = crate::edit::AxisId {
            graph: g,
            layer: 0,
            kind: crate::figure::AxisKind::X,
        };
        if let Some(a) = v.axis_of(id).cloned() {
            let after = exodus_model::Axis {
                to: a.to + (a.to - a.from) * 0.5,
                ..a
            };
            v.run_axis(
                id,
                after,
                "range",
                crate::layout::Slot::Field(crate::edit::Field::To),
            );
        }
    }
    shot(&mut v, "save-01-edited")?;
    // Close: the question, drawn over the window.
    v.request_close();
    shot(&mut v, "save-02-close")?;
    v.press_button(Button::Cancel);
    v.save.requests.clear();
    // A change the writer refuses: a text in a column the file keeps as numbers only, and the
    // first column deleted (only the file's last dataset can go).
    let ws = v.worksheet(book, 0).ok_or("no sheet")?.clone();
    if ws.columns.len() > 1 {
        let ops = sheetedit::set_cells(&ws, 1, 0, &[Value::Text("peak".into())], true)?;
        v.run_sheet(book, 0, ops, "Typing");
    }
    let ws = v.worksheet(book, 0).ok_or("no sheet")?.clone();
    v.run_sheet(
        book,
        0,
        sheetedit::delete_columns(&ws, 0..1),
        "Delete Column",
    );
    let before = std::fs::read(&copy).map_err(|e| e.to_string())?;
    v.save_document(false);
    let after = std::fs::read(&copy).map_err(|e| e.to_string())?;
    if before != after {
        return Err("a refused save wrote the file".into());
    }
    shot(&mut v, "save-03-refused")?;
    // Another program changed the file: nothing is overwritten.
    v.press_button(Button::Ok);
    v.save.requests.clear();
    v.save.sheet = Some(SaveSheet::Failed {
        title: format!("{} was not saved", file_name(&copy)),
        message: format!(
            "{} changed on disk after Exodus read it, perhaps in another program. Saving would overwrite that version, so nothing was written. Save As keeps both.",
            file_name(&copy)
        ),
    });
    shot(&mut v, "save-04-changed-on-disk")?;
    v.save.sheet = None;
    // Undo to a state every change of which can be written, then save: the title is clean
    // and the status bar names the backup.
    v.undo(false);
    v.undo(false);
    v.save_document(false);
    shot(&mut v, "save-05-saved")?;
    // Saved with the axis range: closing no longer asks.
    if !v.request_close() {
        shot(&mut v, "save-06-close-after-save")?;
    }
    Ok(())
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Kind;
    use crate::sheetedit::{self, Meta, Value};
    use exodus_model::{Project, Window};
    use std::collections::BTreeSet;

    /// The corpus, read only; `None` skips (as the reader's corpus tests do).
    fn corpus() -> Option<Vec<PathBuf>> {
        let dir = std::env::var_os("EXODUS_CORPUS")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
            })?;
        let private = std::env::var_os("EXODUS_PRIVATE_OPJU").map(PathBuf::from);
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .ok()?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| matches!(save::extension(p).as_str(), "opj" | "opju"))
            .filter(|p| private.as_deref() != Some(p.as_path()))
            .collect();
        files.sort();
        Some(files)
    }

    /// Where copies are edited: `EXODUS_SAVE_OUT` (kept, for liborigin), else a temp dir.
    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::var_os("EXODUS_SAVE_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!("exodus-save-{tag}-{}", std::process::id()))
            });
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn copy_in(file: &Path, dir: &Path) -> PathBuf {
        let to = dir.join(file.file_name().unwrap());
        std::fs::copy(file, &to).unwrap();
        for c in save::companions(&to) {
            let _ = std::fs::remove_file(c);
        }
        let _ = std::fs::remove_file(save::backup_path(&to));
        to
    }

    /// The first worksheet whose first two columns hold numbers (or text and numbers) in three
    /// rows or more: its tree row and index.
    fn target(v: &Viewer) -> Option<(usize, usize)> {
        (0..v.rows.len())
            .filter(|&r| v.rows[r].kind == Kind::Workbook)
            .find_map(|r| {
                let Some(Window::Workbook(b)) = v.window(r) else {
                    return None;
                };
                b.sheets
                    .iter()
                    .position(|s| {
                        s.columns.len() >= 2
                            && s.columns[..2].iter().all(|c| match &c.data {
                                exodus_model::ColumnData::Numeric(d) => d.len() >= 3,
                                exodus_model::ColumnData::Mixed(d) => d.len() >= 3,
                                exodus_model::ColumnData::Text(_) => false,
                            })
                    })
                    .map(|s| (r, s))
            })
    }

    /// The four kinds of edit a person makes: a cell, rows, labels, a new column.
    fn edit(v: &mut Viewer, b: usize, s: usize) {
        let ws = v.worksheet(b, s).unwrap().clone();
        let ops = sheetedit::set_cells(&ws, 0, 1, &[Value::Number(42.5)], false).unwrap();
        v.run_sheet(b, s, ops, "Typing");
        let ws = v.worksheet(b, s).unwrap().clone();
        v.run_sheet(b, s, sheetedit::insert_rows(&ws, 2, 2), "Insert Rows");
        let ws = v.worksheet(b, s).unwrap().clone();
        let meta = Meta {
            long_name: "Saved by Exodus".into(),
            units: "mV".into(),
            ..sheetedit::meta(&ws.columns[1])
        };
        v.run_sheet(b, s, sheetedit::set_meta(&ws, 1, meta), "Labels");
        let ws = v.worksheet(b, s).unwrap().clone();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        let n = ws.columns.len();
        let numeric = v.new_column_numeric(b, s);
        let ops = sheetedit::insert_columns_of(n, 1, &taken, numeric);
        v.run_sheet(b, s, ops, "New Column");
        let ws = v.worksheet(b, s).unwrap().clone();
        let vals = [Value::Number(1.0), Value::Missing, Value::Number(-3.25)];
        let ops = sheetedit::set_cells(&ws, n, 0, &vals, false).unwrap();
        v.run_sheet(b, s, ops, "Typing");
    }

    /// Every workbook of the file, as the window has it and as `p` has it, compared cell for
    /// cell (bits), with designations and labels.
    fn sheets_match(file_project: &Project, now: &Project) -> Result<(), String> {
        let plan = save::plan(file_project, now);
        if plan.steps.is_empty() && plan.unwritable.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{:?}",
                plan.steps.iter().map(Step::describe).collect::<Vec<_>>()
            ))
        }
    }
    use crate::save::Step;

    #[test]
    fn saving_corpus_copies_writes_every_edit_or_nothing() {
        let Some(files) = corpus() else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let dir = scratch("e2e");
        // Debug builds take every eighth file, as the writer's own corpus test does.
        let step = if cfg!(debug_assertions) { 8 } else { 1 };
        let (mut saved, mut refused, mut skipped) = (0, 0, 0);
        for file in files.iter().step_by(step) {
            let path = copy_in(file, &dir);
            let original = std::fs::read(&path).unwrap();
            let Ok(mut v) = Viewer::open_with_layout(&path.to_string_lossy()) else {
                skipped += 1;
                continue;
            };
            let Some((b, s)) = target(&v) else {
                skipped += 1;
                continue;
            };
            edit(&mut v, b, s);
            assert!(v.edited(), "{}", path.display());
            v.save_document(false);
            let on_disk = std::fs::read(&path).unwrap();
            match &v.save.sheet {
                None => {
                    saved += 1;
                    assert!(!v.edited());
                    // Read back by a fresh reader: the window's sheets, cell for cell.
                    let back = exodus_opj::read_project(&on_disk).unwrap().project;
                    sheets_match(&back, &v.project)
                        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                    // The file as it was, kept once.
                    assert_eq!(std::fs::read(save::backup_path(&path)).unwrap(), original);
                    // With EXODUS_SAVE_OUT, the edited file is kept for liborigin.
                    if std::env::var_os("EXODUS_SAVE_OUT").is_some() {
                        let kept = dir.join("edited");
                        std::fs::create_dir_all(&kept).unwrap();
                        std::fs::write(kept.join(path.file_name().unwrap()), &on_disk).unwrap();
                    }
                    // Undo past the save: dirty again; saving puts the file's sheets back.
                    for _ in 0..5 {
                        v.undo(false);
                    }
                    assert!(v.edited());
                    v.save_document(false);
                    assert!(
                        v.save.sheet.is_none(),
                        "{}: {:?}",
                        path.display(),
                        v.save.sheet
                    );
                    let again = std::fs::read(&path).unwrap();
                    let back = exodus_opj::read_project(&again).unwrap().project;
                    let first = exodus_opj::read_project(&original).unwrap().project;
                    sheets_match(&first, &back)
                        .unwrap_or_else(|e| panic!("{} undone: {e}", path.display()));
                    // The backup is still the file as it was before the session.
                    assert_eq!(std::fs::read(save::backup_path(&path)).unwrap(), original);
                }
                Some(SaveSheet::Refused { items }) => {
                    refused += 1;
                    eprintln!(
                        "refused {}: {} ({}): {}",
                        file_name(&path),
                        items[0].subject,
                        items[0].change,
                        items[0].why
                    );
                    assert!(!items.is_empty());
                    assert_eq!(on_disk, original, "{}: refused but written", path.display());
                    assert!(!save::backup_path(&path).exists());
                    assert!(v.edited());
                }
                Some(other) => {
                    refused += 1;
                    assert_eq!(on_disk, original, "{}: {other:?}", path.display());
                }
            }
        }
        eprintln!("saved {saved}, refused {refused}, no editable sheet {skipped}");
        assert!(saved > 0);
        if std::env::var_os("EXODUS_SAVE_OUT").is_none() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn close_save_as_and_a_changed_file() {
        let Some(files) = corpus() else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let dir = scratch("flow");
        // The first file whose edits can all be written.
        let mut found = None;
        for file in &files {
            let path = copy_in(file, &dir);
            let Ok(mut v) = Viewer::open_with_layout(&path.to_string_lossy()) else {
                continue;
            };
            let Some((b, s)) = target(&v) else { continue };
            edit(&mut v, b, s);
            let doc = v.save.doc.clone().unwrap();
            if save::build(doc.bytes, &v.project, &v.computed).is_ok_and(|x| x.refused.is_empty()) {
                found = Some((v, path));
                break;
            }
        }
        let (mut v, path) = found.expect("a corpus file that takes the edits");
        // Closing asks; Cancel keeps the window; Don't Save closes without writing.
        assert!(!v.request_close());
        assert_eq!(v.save.sheet, Some(SaveSheet::Close));
        v.press_button(Button::Cancel);
        assert_eq!(v.save.requests, vec![Request::KeepOpen]);
        v.save.requests.clear();
        assert!(!v.request_close());
        // Cmd-D is Don't Save.
        v.handle_event(Event::KeyDown {
            text: "d".into(),
            key: KEY_D,
            mods: crate::platform::Modifiers {
                cmd: true,
                ..Default::default()
            },
            repeat: false,
        });
        assert_eq!(v.save.requests, vec![Request::Close]);
        assert!(v.request_close());
        v.save.close_ok = false;
        v.save.requests.clear();

        // Save As: the copy has the edits, the window moves to it with its companions.
        v.persist_layout();
        let layout = crate::interact::layout_path_for(&path);
        std::fs::write(&layout, v.layout_text()).unwrap();
        v.save_as(false);
        let ext = save::extension(&path);
        assert!(matches!(
            &v.save.requests[..],
            [Request::SavePanel { extension, .. }] if *extension == ext
        ));
        v.save.requests.clear();
        let chosen = dir.join("moved");
        let target = dir.join(format!("moved.{ext}"));
        // A graphs file left from an earlier file of that name does not join the document.
        let stale = crate::graphstore::path_for(&target);
        std::fs::write(&stale, "exodus-graphs 1\nstale\n").unwrap();
        // A file another window shows is not replaced.
        std::fs::write(&target, b"other window").unwrap();
        v.panel_done(Some(chosen.clone()), std::slice::from_ref(&target));
        assert!(matches!(v.save.sheet, Some(SaveSheet::Failed { .. })));
        assert_eq!(std::fs::read(&target).unwrap(), b"other window");
        v.press_button(Button::Ok);
        v.save.requests.clear();
        std::fs::remove_file(&target).unwrap();
        v.save.panel = Some(Purpose::SaveAs { close_after: false });
        v.panel_done(Some(chosen.clone()), &[]);
        assert_eq!(v.save.requests, vec![Request::Moved(target.clone())]);
        assert_eq!(v.save.doc.as_ref().unwrap().path, target);
        assert!(!v.edited());
        assert!(crate::interact::layout_path_for(&target).exists());
        assert!(!stale.exists(), "a stale graphs file joined the document");
        let back = exodus_opj::read_project(&std::fs::read(&target).unwrap())
            .unwrap()
            .project;
        sheets_match(&back, &v.project).unwrap();
        // The original is untouched by Save As.
        let orig = files
            .iter()
            .find(|f| f.file_name() == path.file_name())
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(orig).unwrap());

        // Another program changes the file: Save writes nothing and says so.
        let ws_row = target_row(&v);
        let ws = v.worksheet(ws_row.0, ws_row.1).unwrap().clone();
        let ops = sheetedit::set_cells(&ws, 0, 0, &[Value::Number(7.0)], false).unwrap();
        v.run_sheet(ws_row.0, ws_row.1, ops, "Typing");
        let mut other = std::fs::read(&target).unwrap();
        other.push(0);
        std::fs::write(&target, &other).unwrap();
        v.save_document(false);
        assert!(matches!(v.save.sheet, Some(SaveSheet::Failed { .. })));
        assert_eq!(std::fs::read(&target).unwrap(), other);
        assert!(v.edited());
        // A Quit that meets this sheet stops (KeepOpen), and the window stays.
        v.save.requests.clear();
        assert!(!v.request_close());
        assert_eq!(v.save.requests, vec![Request::KeepOpen]);
        v.press_button(Button::Ok);
        v.save.requests.clear();

        // A read-only file is not replaced; the window stays edited.
        std::fs::write(&target, &v.save.doc.as_ref().unwrap().bytes).unwrap();
        let mut perm = std::fs::metadata(&target).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&target, perm.clone()).unwrap();
        let before = std::fs::read(&target).unwrap();
        v.save_document(false);
        assert!(
            matches!(&v.save.sheet, Some(SaveSheet::Failed { message, .. }) if message.contains("read-only"))
        );
        assert_eq!(std::fs::read(&target).unwrap(), before);
        assert!(v.edited());
        v.press_button(Button::Ok);
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&target, perm).unwrap();

        // A backup that exists is never replaced: it holds what the person keeps.
        let backup = save::backup_path(&target);
        std::fs::write(&backup, b"kept by the person").unwrap();
        v.save_document(false);
        assert!(v.save.sheet.is_none(), "{:?}", v.save.sheet);
        assert_eq!(std::fs::read(&backup).unwrap(), b"kept by the person");
        // The document's bytes are the ones written.
        assert_eq!(
            std::fs::read(&target).unwrap(),
            v.save.doc.as_ref().unwrap().bytes
        );
        if std::env::var_os("EXODUS_SAVE_OUT").is_none() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    fn target_row(v: &Viewer) -> (usize, usize) {
        target(v).unwrap()
    }

    #[test]
    fn a_refused_change_writes_nothing_and_a_copy_leaves_its_sheet_out() {
        let Some(files) = corpus() else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let dir = scratch("refuse");
        // A file whose first editable sheet takes the edits, with a text typed into a column
        // the file keeps as numbers only or in a string list: the writer refuses that one.
        for file in files.iter().filter(|f| save::extension(f) == "opj") {
            let path = copy_in(file, &dir);
            let original = std::fs::read(&path).unwrap();
            let Ok(mut v) = Viewer::open_with_layout(&path.to_string_lossy()) else {
                continue;
            };
            let Some((b, s)) = target(&v) else { continue };
            let ws = v.worksheet(b, s).unwrap().clone();
            let ops = sheetedit::set_cells(&ws, 0, 0, &[Value::Text("peak".into())], true).unwrap();
            v.run_sheet(b, s, ops, "Typing");
            v.save_document(false);
            let Some(SaveSheet::Refused { items }) = v.save.sheet.clone() else {
                continue;
            };
            assert_eq!(std::fs::read(&path).unwrap(), original);
            assert!(!save::backup_path(&path).exists());
            assert!(items[0].subject.starts_with("Column "), "{items:?}");
            // The copy without it: the refused sheet stays as the file had it.
            v.press_button(Button::CopyWithout);
            assert!(matches!(
                v.save.requests.last(),
                Some(Request::SavePanel { .. })
            ));
            let copy = dir.join("without.opj");
            v.panel_done(Some(copy.clone()), &[]);
            assert!(v.save.sheet.is_none(), "{:?}", v.save.sheet);
            let back = exodus_opj::read_project(&std::fs::read(&copy).unwrap()).unwrap();
            let first = exodus_opj::read_project(&original).unwrap();
            sheets_match(&first.project, &back.project).unwrap();
            // The window keeps its file and its change, unsaved.
            assert_eq!(
                v.save.doc.as_ref().unwrap().path,
                path.canonicalize().unwrap()
            );
            assert!(v.edited());
            if std::env::var_os("EXODUS_SAVE_OUT").is_none() {
                std::fs::remove_dir_all(&dir).unwrap();
            }
            return;
        }
        panic!("no corpus .opj refused a text in a numeric column");
    }

    #[test]
    fn of_two_books_named_alike_only_the_edited_one_changes() {
        // 10715905__Fig2b.opju: a book of loose datasets /Book1 [Sheet1] and a worksheet
        // /Folder1/Book1 [Sheet1]. A row deleted in the second is written to the second only.
        let Some(files) = corpus() else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let Some(file) = files
            .iter()
            .find(|f| f.file_name().is_some_and(|n| n == "10715905__Fig2b.opju"))
        else {
            eprintln!("10715905__Fig2b.opju absent: skipping");
            return;
        };
        let dir = scratch("twice");
        let path = copy_in(file, &dir);
        let original = std::fs::read(&path).unwrap();
        let mut v = Viewer::open_with_layout(&path.to_string_lossy()).unwrap();
        let mut now = v.project.clone();
        let mut all = Vec::new();
        fn books_mut<'a>(
            f: &'a mut exodus_model::Folder,
            out: &mut Vec<&'a mut exodus_model::Workbook>,
        ) {
            for w in &mut f.windows {
                if let Window::Workbook(b) = w {
                    out.push(b);
                }
            }
            for c in &mut f.folders {
                books_mut(c, out);
            }
        }
        books_mut(&mut now.root, &mut all);
        let named: Vec<usize> = (0..all.len()).filter(|&i| all[i].name == "Book1").collect();
        assert!(named.len() >= 2, "the file holds Book1 twice");
        let mut changed = None;
        for &i in named.iter().skip(1) {
            let book_id = all[i].id;
            for c in &mut all[i].sheets[0].columns {
                if let exodus_model::ColumnData::Numeric(d) = &mut c.data
                    && d.len() > 6
                {
                    d.remove(6);
                    changed = Some(book_id);
                }
            }
            if changed.is_some() {
                break;
            }
        }
        let id = changed.expect("a later Book1 with seven rows or more");
        v.project = now;
        let built =
            save::build(v.save.doc.clone().unwrap().bytes, &v.project, &v.computed).unwrap();
        assert!(built.refused.is_empty(), "{:?}", built.refused);
        let row = v.row_of(id).unwrap();
        v.history.record(crate::edit::Command {
            label: "Delete Row".into(),
            changes: Vec::new(),
            fit: None,
            sheet: Some(Box::new(crate::sheetedit::SheetChange {
                book_row: row,
                sheet: 0,
                book_id: id,
                book: "Book1".into(),
                sheet_name: v.sheet_name(row, 0),
                ops: vec![crate::sheetedit::Op::Meta {
                    col: 0,
                    old: Meta::default(),
                    new: Meta::default(),
                }],
            })),
            graph: None,
            style: None,
        });
        v.save_document(false);
        assert!(v.save.sheet.is_none(), "{:?}", v.save.sheet);
        // Read back: the edited book lost its row, every other book (the other Book1 too) is
        // as the file held it.
        let before = exodus_opj::read_project(&original).unwrap().project;
        let back = exodus_opj::read_project(&std::fs::read(&path).unwrap())
            .unwrap()
            .project;
        sheets_match(&back, &v.project).unwrap();
        let p = save::plan(&before, &back);
        assert!(!p.steps.is_empty());
        assert!(
            p.steps.iter().all(|s| s.key().0 == id),
            "{:?}",
            p.steps.iter().map(Step::describe).collect::<Vec<_>>()
        );
        if std::env::var_os("EXODUS_SAVE_OUT").is_none() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// The axis range and title of the first graph a file holds, edited in the window: the
    /// window is edited, Save writes both (read back by a fresh reader they are the window's),
    /// and undoing past the save and saving again gives the file's axes back. A file whose
    /// title the writer cannot write is refused with nothing written. Opening a file gives no
    /// axis step at all: the window's graphs are the file's.
    #[test]
    fn axis_edits_of_the_files_graphs_are_saved() {
        let Some(files) = corpus() else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let dir = scratch("axes");
        let step = if cfg!(debug_assertions) { 8 } else { 1 };
        let (mut saved, mut refused) = (0, 0);
        let mut why: std::collections::BTreeMap<String, usize> = Default::default();
        for file in files.iter().step_by(step) {
            let path = copy_in(file, &dir);
            let original = std::fs::read(&path).unwrap();
            let Ok(mut v) = Viewer::open_with_layout(&path.to_string_lossy()) else {
                continue;
            };
            let Ok(first) = exodus_opj::read_project(&original) else {
                continue;
            };
            let plan = save::plan(&first.project, &v.project);
            // A window may differ from its file in a sheet right after open (a formula the app
            // recomputes); its graphs never do.
            let axes: Vec<_> = plan
                .steps
                .iter()
                .filter(|s| matches!(s, Step::Axis { .. }))
                .map(Step::describe)
                .collect();
            assert!(
                axes.is_empty(),
                "{}: opened, the graphs already differ: {axes:?}",
                path.display()
            );
            if !plan.steps.is_empty() || !plan.unwritable.is_empty() {
                continue;
            }
            let Some(g) =
                (0..v.rows.len()).find(|&r| v.rows[r].kind == Kind::Graph && !v.made_here(r))
            else {
                continue;
            };
            let id = crate::edit::AxisId {
                graph: g,
                layer: 0,
                kind: crate::figure::AxisKind::X,
            };
            let Some(a) = v.axis_of(id).cloned() else {
                continue;
            };
            assert!(!v.edited());
            let to = a.to + (a.to - a.from) * 0.5;
            let after = exodus_model::Axis { to, ..a.clone() };
            let field = |f| crate::layout::Slot::Field(f);
            v.run_axis(id, after.clone(), "range", field(crate::edit::Field::To));
            let titled = exodus_model::Axis {
                title: format!("{} (saved)", a.title),
                ..after
            };
            v.run_axis(id, titled, "title", field(crate::edit::Field::Title));
            assert!(v.edited(), "{}", path.display());
            assert!(!v.session_only());
            v.save_document(false);
            let on_disk = std::fs::read(&path).unwrap();
            let gid = match v.window(g) {
                Some(Window::Graph(gr)) => gr.id,
                _ => unreachable!(),
            };
            let axis_in = |p: &Project| match p.root.window(gid) {
                Some(Window::Graph(gr)) => gr.layers[0].x.clone(),
                _ => panic!("graph gone"),
            };
            match &v.save.sheet {
                None => {
                    saved += 1;
                    assert!(!v.edited());
                    let back = exodus_opj::read_project(&on_disk).unwrap().project;
                    assert_eq!(axis_in(&back), axis_in(&v.project), "{}", path.display());
                    assert_eq!(axis_in(&back).to, to);
                    // Undo past the save: edited again; saving puts the file's axis back.
                    v.undo(false);
                    v.undo(false);
                    assert!(v.edited());
                    v.save_document(false);
                    assert!(v.save.sheet.is_none(), "{:?}", v.save.sheet);
                    let again = std::fs::read(&path).unwrap();
                    let back = exodus_opj::read_project(&again).unwrap().project;
                    assert_eq!(axis_in(&back), axis_in(&first.project));
                    assert_eq!(std::fs::read(save::backup_path(&path)).unwrap(), original);
                }
                Some(SaveSheet::Refused { items }) => {
                    refused += 1;
                    for i in items {
                        *why.entry(format!("{}: {}", i.change, i.why)).or_default() += 1;
                    }
                    assert_eq!(on_disk, original, "{}: refused but written", path.display());
                    assert!(v.edited());
                }
                Some(other) => panic!("{}: {other:?}", path.display()),
            }
        }
        eprintln!("axis edits: saved {saved}, refused {refused}");
        for (k, n) in &why {
            eprintln!("{n:6}  {k}");
        }
        assert!(saved > 0);
        if std::env::var_os("EXODUS_SAVE_OUT").is_none() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Every workbook column of `a` against the same column of `b` (book by id, sheet by place,
    /// column by name and which of that name), strictly: cells bit for bit and of the same
    /// kind of column, labels, designation. The differences, described.
    fn strict_differences(a: &Project, b: &Project) -> Vec<String> {
        use exodus_model::{ColumnData, Workbook};
        let books = |p: &Project| -> Vec<Workbook> {
            p.root
                .all_windows()
                .into_iter()
                .filter_map(|w| match w {
                    Window::Workbook(b) => Some(b.clone()),
                    _ => None,
                })
                .collect()
        };
        let kind = |d: &ColumnData| std::mem::discriminant(d);
        let (ab, bb) = (books(a), books(b));
        let mut out = Vec::new();
        for x in &ab {
            let Some(y) = bb.iter().find(|y| y.id == x.id) else {
                out.push(format!("book {} missing", x.name));
                continue;
            };
            if x.sheets.len() != y.sheets.len() {
                out.push(format!("{}: sheet count", x.name));
            }
            for (s, t) in x.sheets.iter().zip(&y.sheets) {
                if s.columns.len() != t.columns.len() {
                    out.push(format!("{}!{}: column count", x.name, s.name));
                }
                for (c, d) in s.columns.iter().zip(&t.columns) {
                    let at = format!("{}!{} {}", x.name, s.name, c.name);
                    let cells = |d: &ColumnData| -> Vec<Cell> {
                        match d {
                            ColumnData::Numeric(v) => v.iter().map(|&x| Cell::Number(x)).collect(),
                            ColumnData::Text(v) => {
                                v.iter().map(|s| Cell::Text(s.clone())).collect()
                            }
                            ColumnData::Mixed(v) => v.clone(),
                        }
                    };
                    let (p, q) = (cells(&c.data), cells(&d.data));
                    let same = p.len() == q.len()
                        && p.iter()
                            .zip(&q)
                            .all(|(u, v)| crate::links::same(Some(u), Some(v)));
                    if c.name != d.name || kind(&c.data) != kind(&d.data) || !same {
                        out.push(format!("{at}: cells"));
                    }
                    if (&c.long_name, &c.units, &c.comments, c.designation)
                        != (&d.long_name, &d.units, &d.comments, d.designation)
                    {
                        out.push(format!("{at}: labels or designation"));
                    }
                }
            }
        }
        out
    }
    use exodus_model::Cell;

    /// A file opened and saved without an edit stays the bytes it was: the window holds what
    /// the reader gives (strictly), Save's own comparison finds no change, recomputing the
    /// computed cells as after any edit changes none, and Save says there is nothing to save
    /// and leaves the file and no backup (`docs/saving.md`, "Open is not an edit").
    #[test]
    fn corpus_files_opened_and_saved_without_an_edit_stay_the_same() {
        let Some(files) = corpus() else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        // Its own folder: the copies are removed as it goes, and other tests share `scratch`.
        let dir = scratch("unedited").join("unedited");
        std::fs::create_dir_all(&dir).unwrap();
        let step = if cfg!(debug_assertions) { 8 } else { 1 };
        let (mut checked, mut unopened) = (0, 0);
        for file in files.iter().step_by(step) {
            let path = copy_in(file, &dir);
            let original = std::fs::read(&path).unwrap();
            let Ok(mut v) = Viewer::open_with_layout(&path.to_string_lossy()) else {
                unopened += 1;
                let _ = std::fs::remove_file(&path);
                continue;
            };
            let name = file_name(&path);
            // One copy of the project at a time: the largest corpus file is 148 MB.
            let diff = {
                let read = exodus_opj::read_project(&original).unwrap().project;
                strict_differences(&read, &v.project)
            };
            assert!(
                diff.is_empty(),
                "{name}: the window differs at open: {diff:?}"
            );
            let moved = {
                let mut after = v.project.clone();
                let changed = v.computed.apply(&mut after);
                (!changed.is_empty()).then(|| strict_differences(&v.project, &after))
            };
            assert!(
                moved.is_none(),
                "{name}: recomputing changes cells no edit touched: {moved:?}"
            );
            // Save itself compares the window with the file (`save::build`): nothing to write.
            v.save_document(false);
            assert!(v.save.sheet.is_none(), "{name}: {:?}", v.save.sheet);
            assert_eq!(
                v.flash.as_deref(),
                Some(format!("{} has no changes to save", v.doc_name()).as_str()),
                "{name}"
            );
            assert!(std::fs::read(&path).unwrap() == original, "{name}: written");
            assert!(!save::backup_path(&path).exists(), "{name}: backup made");
            checked += 1;
            drop(v);
            let _ = std::fs::remove_file(&path);
            for c in save::companions(&path) {
                let _ = std::fs::remove_file(c);
            }
        }
        eprintln!("unedited: {checked} files the same, {unopened} not opened");
        let _ = std::fs::remove_dir_all(&dir);
        if std::env::var_os("EXODUS_SAVE_OUT").is_none() {
            let _ = std::fs::remove_dir(dir.parent().unwrap());
        }
        assert!(checked > 0);
    }
}
