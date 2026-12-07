//! Folders as workspaces in the window: which folder is shown, switching between folders, and
//! keeping each folder's panes, tabs, focus, zoom and scrolling while another is shown. The
//! first arrangement of a folder comes from `folders::arrange`; saving goes through
//! `interact.rs` into the layout file.

use crate::figure::Zoom;
use crate::folders::{self, Member, Placement};
use crate::rows::Kind;
use crate::selection::Selection;
use crate::split::{PaneId, Workspace};
use crate::view::{Drag, GridKey, Viewer};
use std::collections::HashMap;

/// A folder by its indices from the root: the `path` of its tree row. Empty is the root.
pub type FolderId = Vec<usize>;

/// What a folder not on show keeps, so switching back brings it as it was left. Everything
/// keyed by pane lives here, since pane ids are only unique within one workspace.
#[derive(Clone, Debug)]
pub struct Shelf {
    pub ws: Workspace,
    pub zooms: HashMap<(PaneId, usize), Zoom>,
    pub scroll: HashMap<GridKey, (f64, f64)>,
    pub report_scroll: HashMap<PaneId, f64>,
    /// What was selected when the folder was left: a selection belongs to the folder it was made
    /// in, since an edit must never reach a book that is not on screen.
    pub sel: Selection,
}

impl Viewer {
    /// SEAM, window placement: where Origin left the window of tree row `row` (rectangle,
    /// normal, minimized, maximized or hidden, stacking order), from the placements read with
    /// the project (`folders::from_origin`). `None` gives `folders::arrange`'s fallback.
    pub fn placement_of(&self, row: usize) -> Option<Placement> {
        self.placements.get(&self.window_id(row)).copied()
    }

    /// The folder a tree row belongs to: a window's folder, or a folder itself.
    pub fn folder_of(&self, row: usize) -> Option<FolderId> {
        let r = self.rows.get(row)?;
        Some(if r.is_window {
            r.path[..r.path.len().saturating_sub(1)].to_vec()
        } else {
            r.path.clone()
        })
    }

    /// The tree row of a folder.
    pub fn folder_row(&self, f: &[usize]) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.kind == Kind::Folder && r.path == f)
    }

    /// The folder the project opens in: the one holding its first graph, else its first
    /// window, else the root. (Origin also saves the folder it was left in; once the reader
    /// knows it, that comes first.)
    pub fn opening_folder(&self) -> FolderId {
        let first = self
            .rows
            .iter()
            .position(|r| r.kind == Kind::Graph)
            .or_else(|| self.rows.iter().position(|r| r.is_window));
        first.and_then(|r| self.folder_of(r)).unwrap_or_default()
    }

    /// The tree as a project opens: every folder collapsed except the ancestors of the folder
    /// on show, so its row is visible. Only Origin's file could say otherwise; it does not
    /// store which folders were open (`docs/format/opju.md`, "Folder header").
    pub fn collapse_folders(&mut self) {
        let shown = self.folder.clone();
        self.collapsed = (0..self.rows.len())
            .filter(|&i| i > 0 && self.rows[i].kind == Kind::Folder)
            .filter(|&i| !is_ancestor(&self.rows[i].path, &shown))
            .collect();
    }

    /// Opens the ancestors of the folder on show, whatever else is folded.
    pub(crate) fn reveal_shown_folder(&mut self) {
        let shown = self.folder.clone();
        for i in 0..self.rows.len() {
            if self.rows[i].kind == Kind::Folder && is_ancestor(&self.rows[i].path, &shown) {
                self.collapsed.remove(&i);
            }
        }
    }

    /// A folder's first arrangement, from where Origin left its windows, for the work area as
    /// it is now (a grid's columns follow its shape).
    pub fn arrange_folder(&self, f: &[usize]) -> Workspace {
        let members: Vec<Member> = (0..self.rows.len())
            .filter(|&r| self.rows[r].is_window && self.folder_of(r).as_deref() == Some(f))
            .map(|r| Member {
                tab: r,
                graph: self.rows[r].kind == Kind::Graph,
                placement: self.placement_of(r),
            })
            .collect();
        let area = self.chrome().center;
        folders::arrange(&members, area.width, area.height)
    }

    /// The shown folder arranged again for the work area as it is now, if it is still in its
    /// automatic arrangement: the window opens at its real size after `build` arranged the
    /// opening folder for a default one, and a resized window should get the grid of its new
    /// shape. Focus and the tabs shown stay. A folder the user rearranged is left alone.
    pub fn refit_folder(&mut self) {
        if self.ws.rearranged {
            return;
        }
        let area = self.chrome().center;
        let fresh = self.arrange_folder(&self.folder);
        let ws = folders::refit(&self.ws, fresh, area.width, area.height);
        if ws.root != self.ws.root {
            // Pane ids follow the reading order, the same before and after, so zooms and
            // scrolling kept per pane still belong to the same window.
            self.ws = ws;
        }
    }

    /// The names of the folders leading to `f`, for the layout file.
    pub fn folder_names(&self, f: &[usize]) -> Option<Vec<String>> {
        let mut out = Vec::new();
        let mut cur = &self.project.root;
        for &i in f {
            cur = cur.folders.get(i)?;
            out.push(cur.name.clone());
        }
        Some(out)
    }

    /// The folder named by `names` from the root; the first of equally named ones.
    pub fn folder_by_names(&self, names: &[String]) -> Option<FolderId> {
        let mut out = Vec::new();
        let mut cur = &self.project.root;
        for n in names {
            let i = cur.folders.iter().position(|s| &s.name == n)?;
            cur = &cur.folders[i];
            out.push(i);
        }
        Some(out)
    }

    /// Shows folder `f`: the current folder's workspace goes on its shelf, and `f`'s comes
    /// back as it was left, or is arranged for the first time.
    pub fn switch_folder(&mut self, f: FolderId) {
        if f == self.folder || self.folder_row(&f).is_none() {
            return;
        }
        // The folder on show now, to fade out over the next one.
        let fading = self.capture_center();
        let shelf = Shelf {
            ws: std::mem::replace(&mut self.ws, Workspace::new(None)),
            zooms: std::mem::take(&mut self.zooms),
            scroll: std::mem::take(&mut self.scroll),
            report_scroll: std::mem::take(&mut self.report_scroll),
            sel: std::mem::take(&mut self.sel),
        };
        let old = std::mem::replace(&mut self.folder, f.clone());
        self.shelved.insert(old, shelf);
        // Switching from elsewhere (a warning, a window of another folder) must not leave the
        // folder's row inside a fold.
        self.reveal_shown_folder();
        match self.shelved.remove(&f) {
            Some(s) => {
                self.ws = s.ws;
                self.zooms = s.zooms;
                self.scroll = s.scroll;
                self.report_scroll = s.report_scroll;
                self.sel = s.sel;
            }
            None => self.ws = self.arrange_folder(&f),
        }
        // The window may have changed size while the folder was shelved.
        self.refit_folder();
        // Windows that went away while the folder was shelved (a fit undone).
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
        // The selection restored (none for a folder shown the first time) is let go when what it
        // names is no longer on show (a window that went away while the folder was shelved).
        self.drop_selection_off_screen();
        self.drag = Drag::None;
        self.show_warnings = false;
        self.report_hits.clear();
        if let Some(snap) = fading {
            let now = self.now();
            self.motion.cross_fade(snap, now);
        }
    }

    /// What an empty pane says: a folder that holds only folders names them (three at most),
    /// else the pane invites a drag.
    pub fn empty_pane_note(&self) -> String {
        let mut cur = &self.project.root;
        for &i in &self.folder {
            match cur.folders.get(i) {
                Some(f) => cur = f,
                None => break,
            }
        }
        if !cur.windows.is_empty() || cur.folders.is_empty() {
            return "Drag a window from the project here".into();
        }
        let n = cur.folders.len();
        let names: Vec<&str> = cur
            .folders
            .iter()
            .take(3)
            .map(|f| f.name.as_str())
            .collect();
        let more = if n > 3 {
            format!(" and {} more", n - 3)
        } else {
            String::new()
        };
        format!(
            "This folder holds only {}: {}{more}",
            if n == 1 { "one folder" } else { "folders" },
            names.join(", ")
        )
    }

    /// Every folder with a workspace, the shown one included, in tree order.
    pub fn workspaces(&self) -> Vec<(FolderId, &Workspace)> {
        let mut v: Vec<(FolderId, &Workspace)> = self
            .shelved
            .iter()
            .map(|(f, s)| (f.clone(), &s.ws))
            .chain(std::iter::once((self.folder.clone(), &self.ws)))
            .collect();
        v.sort_by_key(|(f, _)| self.folder_row(f).unwrap_or(usize::MAX));
        v
    }
}

/// Whether folder `a` (a path of folder indices) is a proper ancestor of folder `of`.
fn is_ancestor(a: &[usize], of: &[usize]) -> bool {
    a.len() < of.len() && of.starts_with(a)
}
