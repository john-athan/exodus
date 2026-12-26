//! Folders as workspaces in the window: which folder is shown, switching between folders, and
//! keeping each folder's panes, tabs, focus, zoom and scrolling while another is shown. The
//! first arrangement of a folder comes from `folders::arrange`; saving goes through
//! `interact.rs` into the layout file.

use crate::desk::Arrangement;
use crate::figure::Zoom;
use crate::folders::{self, Member, Placement, Shown};
use crate::paint::Painter;
use crate::rows::Kind;
use crate::selection::Selection;
use crate::split::{PaneId, Workspace};
use crate::studio::{Tool, mid, rect};
use crate::view::Hover;
use crate::view::{Drag, GridKey, Viewer};
use exodus_scene::Rect;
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

impl Shelf {
    pub fn of(ws: Workspace) -> Shelf {
        Shelf {
            ws,
            zooms: HashMap::new(),
            scroll: HashMap::new(),
            report_scroll: HashMap::new(),
            sel: Selection::None,
        }
    }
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

    /// The folder the project opens in: the one Origin was left in, if it shows a window; else
    /// the one holding the first graph, else the first window, else the root.
    pub fn opening_folder(&self) -> FolderId {
        let shows = |f: &FolderId| {
            self.members(f)
                .iter()
                .any(|m| m.placement.is_none_or(|p| p.state != Shown::Hidden))
        };
        if let Some(f) = self.left_in.as_ref().filter(|f| shows(f)) {
            return f.clone();
        }
        let first = self
            .rows
            .iter()
            .position(|r| r.kind == Kind::Graph)
            .or_else(|| self.rows.iter().position(|r| r.is_window));
        first.and_then(|r| self.folder_of(r)).unwrap_or_default()
    }

    /// The tree as a project opens: every folder collapsed except the active folder and its ancestors. The window
    /// itself is visible on opening. Only Origin's file could say otherwise; it does not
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

    /// The windows of folder `f` and where Origin left them.
    pub(crate) fn members(&self, f: &[usize]) -> Vec<Member> {
        (0..self.rows.len())
            .filter(|&r| self.rows[r].is_window && self.folder_of(r).as_deref() == Some(f))
            .map(|r| Member {
                tab: r,
                graph: self.rows[r].kind == Kind::Graph,
                placement: self.placement_of(r),
            })
            .collect()
    }

    /// A folder's first arrangement in the view on show, from where Origin left its windows,
    /// for the work area as it is now (a grid's columns follow its shape).
    pub fn arrange_folder(&self, f: &[usize]) -> Workspace {
        let members = self.members(f);
        if self.view == Arrangement::Desktop {
            return crate::desk::arrange(&members);
        }
        let area = self.chrome().center;
        let mut ws = folders::arrange(&members, area.width, area.height);
        ws.cards = true;
        ws
    }

    /// The shown folder arranged again for the work area as it is now, if it is still in its
    /// automatic arrangement: the window opens at its real size after `build` arranged the
    /// opening folder for a default one, and a resized window should get the grid of its new
    /// shape. Focus and the tabs shown stay. A folder the user rearranged is left alone.
    pub fn refit_folder(&mut self) {
        // A desk is fitted into the work area whenever it is laid out.
        if self.ws.desk.is_some() {
            return;
        }
        let area = self.chrome().center;
        if self.ws.rearranged {
            folders::reflow(&mut self.ws, area);
            return;
        }
        let fresh = self.arrange_folder(&self.folder);
        let ws = folders::refit(&self.ws, fresh, area.width, area.height);
        if ws.root != self.ws.root || ws.row_min != self.ws.row_min {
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

    /// A pane with no open window can still lead to subfolders or a
    /// project-wide search. Bound the list so it fits a short drawer too.
    pub fn empty_actions(&self, area: Rect) -> Vec<(Tool, Rect)> {
        if area.width < 146. || area.height < 92. {
            return Vec::new();
        }
        let mut out = Vec::new();
        let available = ((area.height - 186.) / 54.).floor().clamp(0., 4.) as usize;
        let mut direct = self.rows.iter().enumerate().filter(|(_, r)| {
            r.kind == Kind::Folder
                && r.path.len() == self.folder.len() + 1
                && r.path.starts_with(&self.folder)
        });
        let folders: Vec<_> = direct.by_ref().take(available).map(|(i, _)| i).collect();
        let width = (area.width - 28.).min(386.);
        let cx = mid(area).x;
        let mut y =
            mid(area).y + if area.height < 170. { 0. } else { 26. } - folders.len() as f64 * 27.;
        for i in folders {
            out.push((Tool::BrowseFolder(i), rect(cx - width / 2., y, width, 46.)));
            y += 54.;
        }
        let act = if direct.next().is_some() {
            Tool::BrowseMore
        } else if self.rows.iter().any(|r| r.is_window) {
            Tool::FindWindow
        } else {
            Tool::ChooseProject
        };
        let w = width.min(202.);
        out.push((act, rect(cx - w / 2., y + 5., w, 38.)));
        out
    }

    pub fn draw_empty(&self, p: &mut Painter<'_>, area: Rect) {
        use crate::inspector::short;
        use crate::symbols::Symbol;
        use exodus_scene::HAlign;
        let t = p.th;
        let actions = self.empty_actions(area);
        let y = actions.first().map_or(mid(area).y + 24., |(_, b)| b.y);
        let has_folders = actions
            .iter()
            .any(|(a, _)| matches!(a, Tool::BrowseFolder(_) | Tool::BrowseMore));
        let label = if has_folders {
            "Choose a folder"
        } else if self.rows.iter().any(|r| {
            r.is_window
                && r.path
                    .split_last()
                    .is_some_and(|(_, path)| path == self.folder)
        }) {
            "No windows open"
        } else {
            "This folder is empty"
        };
        if y - area.y >= 76. {
            p.symbol(Symbol::Folder, mid(area).x, y - 68., 37., t.link);
        }
        short(
            p,
            rect(area.x + 6., y - 46., area.width - 12., 31.),
            label,
            if area.width > 286. { 19. } else { 14. },
            true,
            t.text,
            HAlign::Center,
        );
        for (tool, b) in actions {
            let hover = self.hover == Hover::Tool(tool);
            let cy = mid(b).y;
            if let Tool::BrowseFolder(i) = tool {
                p.lift(b, 12., false);
                p.round(
                    b,
                    12.,
                    Some(if hover { t.selected } else { t.raised }),
                    Some(t.line),
                );
                p.symbol(Symbol::Folder, b.x + 23., cy, 19., t.link);
                short(
                    p,
                    rect(b.x + 43., b.y, b.width - 80., b.height),
                    &self.rows[i].text,
                    14.,
                    true,
                    t.text,
                    HAlign::Left,
                );
                p.symbol(Symbol::Right, b.x + b.width - 21., cy, 14., t.muted);
            } else {
                let name = match tool {
                    Tool::FindWindow => "Search Project",
                    Tool::BrowseMore => "Browse All Folders",
                    _ => "Open Project…",
                };
                p.round(
                    b,
                    b.height * 0.5,
                    Some(if hover { t.selected } else { t.soft }),
                    None,
                );
                short(
                    p,
                    rect(b.x + 5., b.y, b.width - 10., b.height),
                    name,
                    13.,
                    true,
                    t.link,
                    HAlign::Center,
                );
            }
        }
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

/// Whether folder `a` (a path of folder indices) contains or is folder `of`.
fn is_ancestor(a: &[usize], of: &[usize]) -> bool {
    of.starts_with(a)
}
