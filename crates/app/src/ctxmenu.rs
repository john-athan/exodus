//! Context menus: right click, Ctrl-click and a two-finger click open a menu for the item under
//! the pointer (`docs/mac-app.md`, "Context menus").
//!
//! The menu is drawn by the application, as the worksheet's always was, so a menu can be laid out,
//! scripted and photographed offscreen. Every item runs the code of the command it names: the menu
//! bar action (through `Request::Perform`, so the pasteboard is the platform's), the inspector
//! button, or the key. This file only decides which items an item of the window gets, their order
//! and what is enabled, and carries the choice over to that code. The items of the worksheet are
//! built in `sheetview.rs` (`open_grid_menu`).

use crate::edit::AxisId;
use crate::figure::Hit;
use crate::layout;
use crate::objects::{Btn, Which};
use crate::platform::{Action, Modifiers, Request};
use crate::plotstyle::PlotType;
use crate::plotstyleview::Ctl as StyleCtl;
use crate::rows::Kind;
use crate::selection::Selection;
use crate::split::{Edge, PaneId};
use crate::view::{Hover, PaneView, Viewer};
use exodus_model::{Designation, PlotKind, Window};
use exodus_scene::{HAlign, Point, Rect};

pub const MENU_W: f64 = 236.0;
pub const SUB_W: f64 = 252.0;
const BACK_H: f64 = 40.;
const BACK_SPACE: f64 = BACK_H + 5.;

/// On narrow screens the next level replaces the list under the pointer.
/// Stepping back returns to the same parent item.
fn stacked(width: f64) -> bool {
    width < MENU_W + SUB_W + 16.
}

fn back_row(frame: Rect) -> Rect {
    Rect {
        x: frame.x + 5.,
        y: frame.y + 5.,
        width: frame.width - 10.,
        height: BACK_H,
    }
}
pub const MENU_ITEM: f64 = 27.0;
pub fn menu_row(width: f64) -> f64 {
    if width < 600. { 40. } else { MENU_ITEM }
}
pub const MENU_SEP: f64 = 9.0;

/// What an item does when it is chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuCmd {
    /// Moves a plot (graph, layer, plot) to the second Y axis, or back.
    SecondY(usize, usize, usize),
    /// A small layer inside layer (graph, layer).
    Inset(usize, usize),
    DeleteLayer(usize, usize),
    /// The graph at this tree row is chosen for combining, or let go.
    Mark(usize),
    /// The graphs marked in the sidebar as one figure.
    Combine,
    Connection(exodus_model::Connect),
    /// Point labels of the selected plot: all (`None`) or the point of a row (`labels.rs`).
    Labels(Option<usize>),
    /// A function of the fit card's "More" list.
    FitFunction(crate::fitlib::Func),
    Filter(crate::studio::Filter),
    // -- worksheet (`sheetview.rs`) --
    Designate(Designation),
    InsertColumnsLeft,
    InsertColumnsRight,
    DeleteColumns,
    /// The short name of one column, typed in its header.
    RenameColumn,
    /// Shows a sheet's hidden columns, or hides them again (`hidden.rs`).
    ToggleHidden,
    InsertRowsAbove,
    InsertRowsBelow,
    DeleteRows,
    Clear,
    /// Opens the formula form of the column inspector.
    SetColumnValues,
    /// Opens the plot strip over the selected columns (`plotstrip.rs`).
    Plot,
    /// A new graph of this type from the selected columns, with no strip.
    PlotAs(PlotKind),
    /// The inspector, where a column's statistics and properties are.
    ShowInspector,
    /// Selects every cell of a sheet and copies them (the sheet tab's menu).
    SheetSelectAll(usize, usize),
    ShowSheet(usize, usize),
    SheetList(usize, usize, Point),
    SheetCopy(usize, usize),
    /// Reads the file an imported book (or its sheet, if given) came from again.
    Reimport(usize, Option<usize>),
    /// Names the file an imported book (or its sheet) came from, in the inspector.
    ShowSource(usize, Option<usize>),
    // -- anywhere --
    /// A menu bar action, carried out by the platform (the pasteboard is its).
    Act(Action),
    /// An item that opens a submenu: choosing it opens the flyout.
    Sub,
    /// A worksheet command of `sheettools.rs`.
    Tool(crate::sheettools::ToolCmd),
    // -- the tree --
    /// A change of the project's structure or of the tree's order (`treeedit.rs`).
    Tree(crate::treeedit::TreeCmd),
    OpenRow(usize),
    OpenRowTab(usize),
    OpenRowSplit(usize, Edge),
    ShowInFolder(usize),
    /// Export Graph... / Copy Graph of a window of the tree: it is shown first.
    ExportRow(usize),
    CopyRow(usize),
    OpenFolder(usize),
    /// Every folder at and below the row folded (`true`) or unfolded.
    FoldBelow(usize, bool),
    // -- a graph page --
    AddTextHere {
        pane: PaneId,
        row: usize,
        body: Rect,
        at: Point,
    },
    RescaleAll(usize),
    OriginCompare(usize, bool),
    // -- a plot --
    Style(StyleCtl),
    SelectPoints(usize, usize, usize),
    // -- an axis --
    AxisFormat,
    Axis(crate::axisformat::Ctl),
    // -- a text or the legend --
    Obj(Btn),
    // -- a pane tab --
    TabClose(PaneId, usize),
    TabCloseOthers(PaneId, usize),
    TabMaximize(PaneId),
    /// A window of the desk onto its shelf, and back.
    Minimize(PaneId),
    Unshelve(PaneId),
    TabSplit(PaneId, Edge),
    TabMove(PaneId, usize, Edge),
    // -- a note --
    CopyNote(usize),
    // -- the web page's menu (`web.rs`) --
    /// File > Open...: the page's file picker.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    WebOpen,
}

/// One item: its title, what it does, whether it can be chosen, the shortcut shown beside it
/// and, for a submenu, its own items.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub title: String,
    pub cmd: MenuCmd,
    pub enabled: bool,
    pub key: &'static str,
    pub checked: bool,
    pub sub: Vec<Option<MenuItem>>,
}

impl MenuItem {
    pub fn new(title: impl Into<String>, cmd: MenuCmd) -> MenuItem {
        MenuItem {
            title: title.into(),
            cmd,
            enabled: true,
            key: "",
            checked: false,
            sub: Vec::new(),
        }
    }

    pub fn submenu(title: impl Into<String>, sub: Vec<Option<MenuItem>>) -> MenuItem {
        MenuItem {
            sub,
            ..MenuItem::new(title, MenuCmd::Sub)
        }
    }

    pub fn when(mut self, on: bool) -> MenuItem {
        self.enabled = on;
        self
    }

    pub fn key(mut self, key: &'static str) -> MenuItem {
        self.key = key;
        self
    }

    pub fn checked(mut self, on: bool) -> MenuItem {
        self.checked = on;
        self
    }
}

/// The items of a menu while it is built: separators are where groups meet, never first, last
/// or twice in a row.
#[derive(Default)]
pub struct Items(Vec<Option<MenuItem>>);

impl Items {
    pub fn add(&mut self, i: MenuItem) -> &mut Items {
        self.0.push(Some(i));
        self
    }

    pub fn sep(&mut self) -> &mut Items {
        self.0.push(None);
        self
    }

    pub fn finish(self) -> Vec<Option<MenuItem>> {
        tidy(self.0)
    }
}

/// `items` without a separator at either end or two in a row.
pub fn tidy(items: Vec<Option<MenuItem>>) -> Vec<Option<MenuItem>> {
    let mut out: Vec<Option<MenuItem>> = Vec::new();
    for i in items {
        if i.is_none() && out.last().is_none_or(Option::is_none) {
            continue;
        }
        out.push(i);
    }
    while out.last().is_some_and(Option::is_none) {
        out.pop();
    }
    out
}

/// The menu while it is open: where it was asked for, its items, the submenu open beside it,
/// and the item the keyboard stands on. `row` is the tree row it is about, which stays marked.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenu {
    pub at: Point,
    pub items: Vec<Option<MenuItem>>,
    pub sub_open: Option<usize>,
    pub focus: Option<usize>,
    pub sub_focus: Option<usize>,
    pub row: Option<usize>,
}

/// The frame and the item boxes (`None` for separators) of `items` with its corner near `at`,
/// kept inside a window of `win`.
fn frame_of(
    items: &[Option<MenuItem>],
    at: Point,
    width: f64,
    win: (f64, f64),
    header: f64,
) -> (Rect, Vec<Option<Rect>>) {
    let n = items.iter().flatten().count();
    let separators = (items.len() - n) as f64 * MENU_SEP;
    let row = menu_row(win.0).min(
        ((win.1 - 20. - separators - header) / n.max(1) as f64)
            .floor()
            .max(15.),
    );
    let h = n as f64 * row + separators + header + 10.;
    let width = width.min((win.0 - 8.).max(0.));
    let x = at.x.min(win.0 - width - 4.0).max(4.0);
    let y = if at.y + h > win.1 - 4.0 {
        (at.y - h).max(4.0)
    } else {
        at.y
    };
    let frame = Rect {
        x,
        y,
        width,
        height: h,
    };
    let mut cy = y + 5.0 + header;
    let boxes = items
        .iter()
        .map(|i| {
            let hh = if i.is_some() { row } else { MENU_SEP };
            let b = Rect {
                x: x + 5.0,
                y: cy,
                width: width - 10.0,
                height: hh,
            };
            cy += hh;
            i.as_ref().map(|_| b)
        })
        .collect();
    (frame, boxes)
}

impl ContextMenu {
    pub fn new(at: Point, items: Vec<Option<MenuItem>>) -> ContextMenu {
        ContextMenu {
            at,
            items,
            sub_open: None,
            focus: None,
            sub_focus: None,
            row: None,
        }
    }

    /// The menu's frame and each item's box (`None` for separators), kept inside the window.
    pub fn rects(&self, win_w: f64, win_h: f64) -> (Rect, Vec<Option<Rect>>) {
        let mut at = self.at;
        let width = if stacked(win_w) {
            (win_w - 24.).clamp(0., 284.)
        } else {
            // Reserve room on one side from the first paint. Opening a
            // submenu never shifts a parent from under the pointer.
            let left = SUB_W;
            let right = win_w - MENU_W - SUB_W;
            if at.x > right && at.x < left && self.items.iter().flatten().any(|i| !i.sub.is_empty())
            {
                at.x = if at.x - right < left - at.x {
                    right
                } else {
                    left
                };
            }
            MENU_W
        };
        frame_of(&self.items, at, width, (win_w, win_h), 0.)
    }

    /// The open submenu: its items, frame and boxes. It opens right of its item, or left when
    /// the window has no room.
    #[allow(clippy::type_complexity)]
    pub fn sub_rects(
        &self,
        win_w: f64,
        win_h: f64,
    ) -> Option<(&[Option<MenuItem>], Rect, Vec<Option<Rect>>)> {
        let k = self.sub_open?;
        let parent = self.items.get(k)?.as_ref()?;
        if parent.sub.is_empty() {
            return None;
        }
        let (frame, boxes) = self.rects(win_w, win_h);
        let b = boxes.get(k).copied().flatten()?;
        if stacked(win_w) {
            let at = Point {
                x: frame.x,
                y: frame.y,
            };
            let (f, bx) = frame_of(&parent.sub, at, frame.width, (win_w, win_h), BACK_SPACE);
            return Some((&parent.sub, f, bx));
        }
        let x = if frame.x + frame.width + SUB_W - 4.0 > win_w - 4.0 {
            frame.x - SUB_W + 4.0
        } else {
            frame.x + frame.width - 4.0
        };
        let at = Point { x, y: b.y - 5.0 };
        let (f, bx) = frame_of(&parent.sub, at, SUB_W, (win_w, win_h), 0.);
        // `frame_of` keeps x inside the window; the offset above already chose the side.
        Some((&parent.sub, f, bx))
    }

    /// The items as scripts and logs show them: `Cut [Cmd-X] | Plot As > (Line | Scatter)`,
    /// `(off)` for an item that cannot be chosen, `(on)` for a checked one.
    pub fn describe(&self) -> String {
        fn one(i: &MenuItem) -> String {
            let mut s = i.title.clone();
            if !i.key.is_empty() {
                s.push_str(&format!(" [{}]", i.key));
            }
            if i.checked {
                s.push_str(" (on)");
            }
            if !i.enabled {
                s.push_str(" (off)");
            }
            if !i.sub.is_empty() {
                let inner: Vec<String> = i.sub.iter().flatten().map(one).collect();
                s.push_str(&format!(" > ({})", inner.join(" | ")));
            }
            s
        }
        self.items
            .iter()
            .flatten()
            .map(one)
            .collect::<Vec<_>>()
            .join(" | ")
    }

    /// The item titled `title` of the menu, or of its submenus; `path` is `A > B` for a
    /// submenu's item.
    pub fn find(&self, path: &str) -> Option<&MenuItem> {
        let mut level: &[Option<MenuItem>] = &self.items;
        let mut found = None;
        for part in path.split(" > ") {
            let it = level.iter().flatten().find(|i| i.title == part.trim())?;
            level = &it.sub;
            found = Some(it);
        }
        found
    }
}

fn next_enabled(items: &[Option<MenuItem>], from: Option<usize>, dir: isize) -> Option<usize> {
    let n = items.len() as isize;
    if n == 0 {
        return None;
    }
    let mut k = match (from, dir) {
        (Some(f), _) => f as isize,
        (None, d) if d > 0 => -1,
        (None, _) => n,
    };
    for _ in 0..n {
        k = (k + dir).rem_euclid(n);
        if items[k as usize].as_ref().is_some_and(|i| i.enabled) {
            return Some(k as usize);
        }
    }
    None
}

// -- shortcuts shown beside items ----------------------------------------------------------------

const K_CUT: &str = crate::platform::shortcut!("X");
const K_COPY: &str = crate::platform::shortcut!("C");
const K_PASTE: &str = crate::platform::shortcut!("V");
const K_ALL: &str = crate::platform::shortcut!("A");
const K_EXPORT: &str = crate::platform::shortcut!("E");
const K_COPY_GRAPH: &str = crate::platform::shortcut!(shift "C");
const K_FIT: &str = crate::platform::shortcut!("0");
const K_CLOSE: &str = crate::platform::shortcut!("W");
const K_SPLIT_RIGHT: &str = crate::platform::shortcut!("\\");
const K_SPLIT_BELOW: &str = crate::platform::shortcut!(shift "\\");

impl Viewer {
    /// An item for a menu bar action: enabled as the bar's item is.
    pub fn act_item(&mut self, title: &str, a: Action, key: &'static str) -> MenuItem {
        let on = self.menu_item(a).enabled;
        MenuItem::new(title, MenuCmd::Act(a)).when(on).key(key)
    }

    /// Cut, Copy and Paste as the bar has them.
    pub fn clipboard_items(&mut self, items: &mut Items) {
        let cut = self.act_item("Cut", Action::Cut, K_CUT);
        let copy = self.act_item("Copy", Action::Copy, K_COPY);
        let paste = self.act_item("Paste", Action::Paste, K_PASTE);
        items.add(cut).add(copy).add(paste);
    }

    /// Opens the menu for what is under `pos`, after selecting it as a click would. `false`
    /// when nothing there has a menu.
    pub fn open_context_menu(&mut self, pos: Point) -> bool {
        self.objs.adding = false;
        self.settle_edits();
        let ch = self.chrome();
        if layout::contains(ch.tree, pos) {
            return self.tree_menu(ch.tree, pos);
        }
        if self.page_mode() == crate::studio::Page::Compare
            || ch.drawer.is_some()
            || self.dock_at(pos).is_some()
        {
            return false;
        }
        if !layout::contains(ch.center, pos) || self.show_warnings {
            return false;
        }
        let Some(v) = self.pane_at(pos) else {
            return false;
        };
        if v.parts.bar.is_some_and(|b| layout::contains(b, pos)) {
            return self.tab_menu(&v, pos);
        }
        if v.grid.is_some() {
            if let Some((key, sheet, g)) = &v.grid
                && g.sheet_bar
                    .or(g.caption)
                    .is_some_and(|b| layout::contains(b, pos))
            {
                return self.sheet_tab_menu(&v, key.book, *sheet, g, pos);
            }
            return self.open_grid_menu(pos);
        }
        let Some(tab) = v.tab else { return false };
        if !layout::contains(v.parts.body, pos) {
            return false;
        }
        match self.rows[tab].kind {
            Kind::Graph => self.graph_menu(&v, tab, pos),
            Kind::Note => {
                self.ws.focus = v.id;
                let mut it = Items::default();
                it.add(MenuItem::new("Copy Note Text", MenuCmd::CopyNote(tab)));
                self.context_menu = Some(ContextMenu::new(pos, it.finish()));
                true
            }
            _ => false,
        }
    }

    /// What a click elsewhere would settle first: a field being typed into is applied.
    fn settle_edits(&mut self) {
        if self.objs.edit.is_some() {
            self.commit_obj_edit();
        }
        if self.style.edit.is_some() {
            self.commit_style_edit();
        }
        if self.param_edit.is_some() {
            self.commit_param();
        }
        if self.formula_edit.is_some() {
            self.commit_or_drop_formula();
        }
        if self.editing.is_some() && !self.commit_edit() {
            self.editing = None;
        }
    }

    // -- the tree -------------------------------------------------------------------------------

    fn tree_menu(&mut self, tree: Rect, pos: Point) -> bool {
        if layout::contains(layout::tree_header(tree), pos) {
            return self.folder_menu(0, pos);
        }
        let Some(row) = self.navigator(tree).hit(pos) else {
            return false;
        };
        if self.rows[row].kind == Kind::Folder {
            self.folder_menu(row, pos)
        } else {
            self.window_menu(row, pos)
        }
    }

    /// Whether Export Graph and Copy Graph would work on the graph at `row` once it is shown.
    fn graph_exportable(&mut self, row: usize) -> bool {
        if self.rows[row].kind != Kind::Graph {
            return false;
        }
        self.ensure_graph(row);
        !self.shows_origin_picture(row) && self.graphs.get(&row).is_some_and(|g| g.scene.is_some())
    }

    fn window_menu(&mut self, row: usize, pos: Point) -> bool {
        let mut it = Items::default();
        it.add(MenuItem::new("Open", MenuCmd::OpenRow(row)));
        it.add(MenuItem::new("Open in New Tab", MenuCmd::OpenRowTab(row)));
        it.add(MenuItem::new(
            "Open in Split Right",
            MenuCmd::OpenRowSplit(row, Edge::Right),
        ));
        it.add(MenuItem::new(
            "Open in Split Below",
            MenuCmd::OpenRowSplit(row, Edge::Bottom),
        ));
        it.add(MenuItem::new("Show in Folder", MenuCmd::ShowInFolder(row)));
        self.source_items(&mut it, row, None);
        if self.rows[row].kind == Kind::Graph {
            let ok = self.graph_exportable(row);
            it.sep();
            it.add(
                MenuItem::new("Export Graph...", MenuCmd::ExportRow(row))
                    .when(ok)
                    .key(K_EXPORT),
            );
            it.add(
                MenuItem::new("Copy Graph", MenuCmd::CopyRow(row))
                    .when(ok)
                    .key(K_COPY_GRAPH),
            );
        }
        self.tree_items(&mut it, row);
        if self.rows[row].kind == Kind::Graph {
            let chosen = self.newgraph.marked.contains(&self.window_id(row));
            it.sep();
            it.add(MenuItem::new("Choose for Combining", MenuCmd::Mark(row)).checked(chosen));
            if !self.newgraph.marked.is_empty() {
                it.add(
                    MenuItem::new("Combine into One Figure", MenuCmd::Combine)
                        .when(self.combine_refusal().is_none()),
                );
            }
        }
        let mut m = ContextMenu::new(pos, it.finish());
        m.row = Some(row);
        self.context_menu = Some(m);
        true
    }

    /// Re-import and Show Source for an imported book (or its sheet): nothing when the window
    /// has no remembered file.
    fn source_items(&self, it: &mut Items, row: usize, sheet: Option<usize>) {
        if self.rows[row].kind != Kind::Workbook {
            return;
        }
        let Some((title, on)) = self.reimport_item(row, sheet) else {
            return;
        };
        it.sep();
        it.add(MenuItem::new(title, MenuCmd::Reimport(row, sheet)).when(on));
        it.add(MenuItem::new(
            "Show Source",
            MenuCmd::ShowSource(row, sheet),
        ));
    }

    fn folder_menu(&mut self, row: usize, pos: Point) -> bool {
        let path = self.rows[row].path.clone();
        let below: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                i > 0 && self.rows[i].kind == Kind::Folder && self.rows[i].path.starts_with(&path)
            })
            .collect();
        let any_open = below.iter().any(|i| !self.collapsed.contains(i));
        let any_shut = below.iter().any(|i| self.collapsed.contains(i));
        let mut it = Items::default();
        it.add(MenuItem::new("Open", MenuCmd::OpenFolder(row)));
        it.sep();
        it.add(MenuItem::new("Expand All Below", MenuCmd::FoldBelow(row, false)).when(any_shut));
        it.add(MenuItem::new("Collapse All Below", MenuCmd::FoldBelow(row, true)).when(any_open));
        self.tree_items(&mut it, row);
        let mut m = ContextMenu::new(pos, it.finish());
        m.row = Some(row);
        self.context_menu = Some(m);
        true
    }

    // -- tabs -----------------------------------------------------------------------------------

    fn tab_menu(&mut self, v: &PaneView, pos: Point) -> bool {
        let Some(idx) = v.tabs.iter().position(|(_, r)| layout::contains(*r, pos)) else {
            return false;
        };
        // Selected as a click on the tab does.
        self.ws.focus = v.id;
        if let Some(p) = self.ws.panes.get_mut(&v.id) {
            p.active = idx;
        }
        let n = self.ws.panes.get(&v.id).map_or(0, |p| p.tabs.len());
        let panes = self.ws.panes.len();
        let shut = self.ws.maximized.is_some() && self.ws.shown().contains(&v.id);
        let mut it = Items::default();
        if self.ws.desk_on() {
            it.add(MenuItem::new("Focus on Window", MenuCmd::TabMaximize(v.id)));
            it.add(MenuItem::new("Minimize", MenuCmd::Minimize(v.id)));
            it.add(MenuItem::new("Close Window", MenuCmd::TabClose(v.id, idx)).key(K_CLOSE));
            if let Some(&(row, _)) = v.tabs.get(idx) {
                self.source_items(&mut it, row, None);
            }
            self.context_menu = Some(ContextMenu::new(pos, it.finish()));
            return true;
        }
        it.add(MenuItem::new("Close Tab", MenuCmd::TabClose(v.id, idx)).key(K_CLOSE));
        if n > 1 {
            it.add(MenuItem::new(
                "Close Other Tabs",
                MenuCmd::TabCloseOthers(v.id, idx),
            ));
        }
        if panes > 1 {
            it.sep();
            it.add(MenuItem::new(
                if shut {
                    "Show All Panes"
                } else {
                    "Maximize Pane"
                },
                MenuCmd::TabMaximize(v.id),
            ));
        }
        if let Some(&(row, _)) = v.tabs.get(idx) {
            self.source_items(&mut it, row, None);
        }
        it.sep();
        it.add(
            MenuItem::new("Split Right", MenuCmd::TabSplit(v.id, Edge::Right)).key(K_SPLIT_RIGHT),
        );
        it.add(
            MenuItem::new("Split Below", MenuCmd::TabSplit(v.id, Edge::Bottom)).key(K_SPLIT_BELOW),
        );
        if n > 1 {
            it.add(MenuItem::new(
                "Move to New Split Right",
                MenuCmd::TabMove(v.id, idx, Edge::Right),
            ));
            it.add(MenuItem::new(
                "Move to New Split Below",
                MenuCmd::TabMove(v.id, idx, Edge::Bottom),
            ));
        }
        self.context_menu = Some(ContextMenu::new(pos, it.finish()));
        true
    }

    fn sheet_tab_menu(
        &mut self,
        v: &PaneView,
        book: usize,
        shown: usize,
        g: &layout::Grid,
        pos: Point,
    ) -> bool {
        let k = match g.sheet_bar {
            Some(bar) => self.sheet_tabs(book, shown, bar).hit(pos),
            // A book of one sheet has no tabs: the sheet's name above the grid stands for it.
            None => g
                .caption
                .filter(|c| {
                    layout::contains(*c, pos)
                        && matches!(self.window(book), Some(exodus_model::Window::Workbook(_)))
                })
                .map(|_| shown),
        };
        let Some(k) = k else {
            return false;
        };
        // Selected as a click on the tab does.
        self.ws.focus = v.id;
        self.show_sheet(book, k);
        let editable = self
            .window(book)
            .and_then(|w| crate::table::of_window(w, k))
            .is_some_and(|t| t.editable);
        let mut it = Items::default();
        if editable {
            it.add(MenuItem::new("Select All Cells", MenuCmd::SheetSelectAll(book, k)).key(K_ALL));
            it.add(MenuItem::new("Copy Sheet", MenuCmd::SheetCopy(book, k)));
            it.sep();
            self.export_items(&mut it);
        }
        self.sheet_items(&mut it, book, k);
        self.source_items(&mut it, book, Some(k));
        let items = it.finish();
        if items.is_empty() {
            return false;
        }
        self.context_menu = Some(ContextMenu::new(pos, items));
        true
    }

    // -- a graph page ---------------------------------------------------------------------------

    fn graph_menu(&mut self, v: &PaneView, tab: usize, pos: Point) -> bool {
        self.ws.focus = v.id;
        let body = v.parts.body;
        let Some(pl) = self.placement(v.id, tab, body) else {
            return false;
        };
        let q = pl.to_page(pos);
        let hit = self.figure_hit(v.id, tab, body, pos).map(|(h, _)| h);
        // The same order as a left click: a text or the legend, an axis title, then the plot,
        // the axis and the empty page.
        if let Some((layer, which)) = self.object_at(tab, q) {
            let entry = matches!(hit, Some(Hit::Plot(..))) && which == Which::Legend;
            if !matches!(hit, Some(Hit::Point(_))) && !entry {
                self.sel = Selection::Object {
                    graph: tab,
                    layer,
                    which,
                };
                return self.object_menu(tab, layer, which, pos);
            }
        }
        if !matches!(hit, Some(Hit::Point(_)))
            && let Some(id) = self.title_at(tab, q)
        {
            self.sel = Selection::Axis {
                graph: tab,
                layer: id.layer,
                kind: id.kind,
            };
            return self.axis_menu(id, pos);
        }
        match hit {
            Some(Hit::Plot(layer, plot)) => {
                self.click_plot(tab, layer, plot, false);
                self.plot_menu(tab, layer, plot, pos)
            }
            Some(Hit::Point(i)) => {
                let Some(pt) = self.graphs.get(&tab).and_then(|g| g.geom.points.get(i)) else {
                    return false;
                };
                let (layer, plot) = (pt.layer, pt.plot);
                let row = pt.row;
                // Looked at before the plot becomes the selection.
                let points = self.point_area(tab, layer, plot, row);
                self.click_plot(tab, layer, plot, false);
                let shown = self.plot_menu(tab, layer, plot, pos);
                if let (true, Some(a)) = (shown, points) {
                    let mut it = Items::default();
                    if let Some(title) = self.label_item(tab, layer, plot, row) {
                        it.add(MenuItem::new(title, MenuCmd::Labels(Some(row))));
                    }
                    self.point_mask_items(&mut it, a);
                    if let Some(m) = self.context_menu.as_mut() {
                        m.items.push(None);
                        m.items.extend(it.finish());
                    }
                }
                shown
            }
            Some(Hit::Axis(i)) => {
                let Some(ax) = self.graphs.get(&tab).and_then(|g| g.geom.axes.get(i)) else {
                    return false;
                };
                let id = AxisId {
                    graph: tab,
                    layer: ax.layer,
                    kind: ax.kind,
                };
                self.sel = Selection::Axis {
                    graph: tab,
                    layer: id.layer,
                    kind: id.kind,
                };
                self.axis_menu(id, pos)
            }
            _ => {
                self.sel = Selection::None;
                self.page_menu(v, tab, pos)
            }
        }
    }

    fn page_menu(&mut self, v: &PaneView, tab: usize, pos: Point) -> bool {
        let picture = self.shows_origin_picture(tab);
        let axes = self.graphs.get(&tab).map_or(0, |g| g.geom.axes.len());
        let mut it = Items::default();
        if !picture {
            it.add(MenuItem::new(
                "Add Text Here",
                MenuCmd::AddTextHere {
                    pane: v.id,
                    row: tab,
                    body: v.parts.body,
                    at: pos,
                },
            ));
        }
        if axes > 0 && !picture {
            it.add(MenuItem::new("Rescale All Axes", MenuCmd::RescaleAll(tab)));
        }
        // Inside a frame: what acts on that layer (the smallest under the pointer).
        if !picture
            && let Some(q) = self
                .placement(v.id, tab, v.parts.body)
                .map(|pl| pl.to_page(pos))
            && let Some(Window::Graph(g)) = self.window(tab)
            && let Some((layer, _)) = g
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    let f = l.frame;
                    q.x >= f.x && q.x <= f.x + f.width && q.y >= f.y && q.y <= f.y + f.height
                })
                .min_by(|a, b| {
                    (a.1.frame.width * a.1.frame.height)
                        .total_cmp(&(b.1.frame.width * b.1.frame.height))
                        .then(b.0.cmp(&a.0))
                })
        {
            let deletable = self.delete_layer_refusal(tab, layer).is_none();
            it.sep();
            it.add(MenuItem::new("Add Inset", MenuCmd::Inset(tab, layer)));
            it.add(MenuItem::new("Delete Layer", MenuCmd::DeleteLayer(tab, layer)).when(deletable));
        }
        it.sep();
        let fit = MenuItem::new("Fit Page", MenuCmd::Act(Action::FitPage)).key(K_FIT);
        it.add(fit);
        it.sep();
        let export = self.act_item("Export Graph...", Action::ExportGraph, K_EXPORT);
        let copy = self.act_item("Copy Graph", Action::CopyGraph, K_COPY_GRAPH);
        it.add(export).add(copy);
        if self.can_compare_origin(tab) {
            it.sep();
            it.add(if picture {
                MenuItem::new("Show Exodus's Drawing", MenuCmd::OriginCompare(tab, false))
            } else {
                MenuItem::new("Show Origin's Preview", MenuCmd::OriginCompare(tab, true))
            });
        } else if picture && self.origin.previews.contains_key(&self.window_id(tab)) {
            // Origin's picture is all there is of this graph: nothing to switch to.
        }
        let items = it.finish();
        self.context_menu = Some(ContextMenu::new(pos, items));
        true
    }

    fn plot_menu(&mut self, graph: usize, layer: usize, plot: usize, pos: Point) -> bool {
        let Some(Window::Graph(g)) = self.window(graph) else {
            return false;
        };
        let Some(p) = g.layers.get(layer).and_then(|l| l.plots.get(plot)) else {
            return false;
        };
        let now = PlotType::of(p.kind, &p.style);
        let types: Vec<Option<MenuItem>> = PlotType::ALL
            .iter()
            .enumerate()
            .map(|(i, t)| {
                Some(
                    MenuItem::new(t.name(), MenuCmd::Style(StyleCtl::Kind(i)))
                        .checked(now == Some(*t)),
                )
            })
            .collect();
        let mut it = Items::default();
        it.add(MenuItem::new("Style", MenuCmd::Style(StyleCtl::TabStyle)));
        it.add(MenuItem::submenu("Change Type", types).when(now.is_some()));
        it.add(MenuItem::new("Hide Plot", MenuCmd::Style(StyleCtl::Hide)));
        let labelled = p.style.labels.as_ref().is_some_and(|l| l.rows.is_empty());
        it.add(MenuItem::new("Point Labels", MenuCmd::Labels(None)).checked(labelled));
        let back = crate::panels::is_second_y(g, layer);
        let title = if back {
            "Move to First Y Axis"
        } else {
            "Plot on a Second Y Axis"
        };
        it.add(
            MenuItem::new(title, MenuCmd::SecondY(graph, layer, plot))
                .when(back || crate::panels::second_y_refusal(g, layer, plot).is_none()),
        );
        it.sep();
        it.add(MenuItem::new("Fit...", MenuCmd::Style(StyleCtl::TabFit)));
        it.add(MenuItem::new(
            "Select All Points",
            MenuCmd::SelectPoints(graph, layer, plot),
        ));
        self.context_menu = Some(ContextMenu::new(pos, it.finish()));
        true
    }

    fn axis_menu(&mut self, id: AxisId, pos: Point) -> bool {
        let Some(axis) = self.axis_of(id) else {
            return false;
        };
        let reversed = axis.from > axis.to;
        let mut it = Items::default();
        it.add(MenuItem::new("Format...", MenuCmd::AxisFormat));
        it.sep();
        it.add(MenuItem::new(
            "Rescale to Data",
            MenuCmd::Axis(crate::axisformat::Ctl::Rescale),
        ));
        it.add(
            MenuItem::new("Reverse", MenuCmd::Axis(crate::axisformat::Ctl::Reverse))
                .checked(reversed),
        );
        it.add(MenuItem::new(
            "Add Line at Value...",
            MenuCmd::Axis(crate::axisformat::Ctl::AddLine),
        ));
        it.add(MenuItem::new(
            "Add Break...",
            MenuCmd::Axis(crate::axisformat::Ctl::AddBreak),
        ));
        self.context_menu = Some(ContextMenu::new(pos, it.finish()));
        true
    }

    fn object_menu(&mut self, graph: usize, layer: usize, which: Which, pos: Point) -> bool {
        let mut it = Items::default();
        it.add(MenuItem::new("Edit", MenuCmd::Obj(Btn::Edit)));
        it.add(MenuItem::new("Delete", MenuCmd::Obj(Btn::Delete)));
        it.sep();
        it.add(MenuItem::new("Bigger Font", MenuCmd::Obj(Btn::Larger)));
        it.add(MenuItem::new("Smaller Font", MenuCmd::Obj(Btn::Smaller)));
        if which == Which::Legend {
            it.sep();
            it.add(MenuItem::new(
                "Regenerate Legend",
                MenuCmd::Obj(Btn::Regenerate),
            ));
        }
        let _ = (graph, layer);
        self.context_menu = Some(ContextMenu::new(pos, it.finish()));
        true
    }

    // -- choosing -------------------------------------------------------------------------------

    /// A press while the menu is open: an item runs, a submenu's parent opens it, anywhere else
    /// closes the menu. The press goes no further either way.
    pub fn press_menu(&mut self, pos: Point) {
        let hit = self.menu_hover(pos);
        let Some(mut m) = self.context_menu.take() else {
            return;
        };
        match hit {
            Some(Hover::MenuBack) => {
                m.focus = m.sub_open.take();
                m.sub_focus = None;
                self.context_menu = Some(m);
            }
            Some(Hover::MenuSub(k)) => {
                if let Some(i) = m.sub_open
                    && let Some(parent) = m.items[i].as_ref()
                    && let Some(item) = parent.sub[k].as_ref()
                    && item.enabled
                {
                    self.choose(item.cmd);
                }
            }
            Some(Hover::Menu(k)) => {
                let Some(item) = m.items[k].as_ref().filter(|i| i.enabled) else {
                    return;
                };
                if item.sub.is_empty() {
                    self.choose(item.cmd);
                } else {
                    m.sub_open = Some(k);
                    m.focus = Some(k);
                    m.sub_focus = None;
                    self.context_menu = Some(m);
                }
            }
            _ => {}
        }
    }

    /// The deepest visible level owns its entire rectangle, including gaps.
    pub fn menu_hover(&self, pos: Point) -> Option<Hover> {
        let m = self.context_menu.as_ref()?;
        let (w, h) = (self.size.width, self.size.height);
        let hit = |boxes: &[Option<Rect>]| {
            boxes
                .iter()
                .position(|b| b.is_some_and(|b| layout::contains(b, pos)))
        };
        if let Some((_, frame, boxes)) = m.sub_rects(w, h) {
            if stacked(w) && layout::contains(back_row(frame), pos) {
                return Some(Hover::MenuBack);
            }
            if stacked(w) || layout::contains(frame, pos) {
                return hit(&boxes).map(Hover::MenuSub);
            }
        }
        hit(&m.rects(w, h).1).map(Hover::Menu)
    }

    /// The pointer moved onto an item: a submenu's parent opens it, another item closes it.
    pub fn menu_follow(&mut self, h: Hover) {
        // Replacing a menu during hover would put an unrelated command
        // under the next click. In a single column only a press advances.
        if stacked(self.size.width) {
            return;
        }
        let Some(m) = self.context_menu.as_mut() else {
            return;
        };
        if let Hover::Menu(i) = h {
            let has = m
                .items
                .get(i)
                .and_then(Option::as_ref)
                .is_some_and(|it| !it.sub.is_empty() && it.enabled);
            let open = has.then_some(i);
            if m.sub_open != open {
                m.sub_open = open;
                m.sub_focus = None;
            }
        }
    }

    /// Keys while a menu is open: arrows move, Return chooses, Esc closes (a submenu first).
    /// Any other key closes the menu and goes on.
    pub fn menu_key(&mut self, key: u16, _mods: Modifiers) -> bool {
        use crate::textedit::{KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_RETURN, KEY_RIGHT};
        const KEY_DOWN: u16 = 125;
        const KEY_UP: u16 = 126;
        let Some(m) = self.context_menu.as_mut() else {
            return false;
        };
        self.hover = Hover::None;
        match key {
            KEY_ESC => {
                if m.sub_open.is_some() {
                    m.sub_open = None;
                    m.sub_focus = None;
                } else {
                    self.context_menu = None;
                }
            }
            KEY_DOWN | KEY_UP => {
                let dir = if key == KEY_DOWN { 1 } else { -1 };
                let in_sub =
                    m.sub_open.is_some() && (m.sub_focus.is_some() || stacked(self.size.width));
                if in_sub {
                    let sub = m
                        .sub_open
                        .and_then(|k| m.items.get(k))
                        .and_then(Option::as_ref)
                        .map(|i| i.sub.clone())
                        .unwrap_or_default();
                    m.sub_focus = next_enabled(&sub, m.sub_focus, dir);
                } else {
                    m.focus = next_enabled(&m.items, m.focus, dir);
                    m.sub_open = None;
                }
            }
            KEY_RIGHT => {
                if let Some(k) = m.focus
                    && let Some(Some(i)) = m.items.get(k)
                    && !i.sub.is_empty()
                    && i.enabled
                {
                    m.sub_open = Some(k);
                    m.sub_focus = next_enabled(&i.sub, None, 1);
                }
            }
            KEY_LEFT => {
                m.sub_open = None;
                m.sub_focus = None;
            }
            KEY_RETURN | KEY_ENTER => {
                let item = match (m.sub_open, m.sub_focus, m.focus) {
                    (Some(k), Some(s), _) => m
                        .items
                        .get(k)
                        .and_then(Option::as_ref)
                        .and_then(|i| i.sub.get(s))
                        .and_then(Option::as_ref)
                        .cloned(),
                    (_, _, Some(f)) => m.items.get(f).and_then(Option::as_ref).cloned(),
                    _ => None,
                };
                match item {
                    Some(i) if !i.sub.is_empty() => {
                        if let Some(f) = m.focus {
                            m.sub_open = Some(f);
                            m.sub_focus = next_enabled(&i.sub, None, 1);
                        }
                    }
                    Some(i) if i.enabled => {
                        self.context_menu = None;
                        self.choose(i.cmd);
                    }
                    _ => {}
                }
            }
            _ => {
                self.context_menu = None;
                return false;
            }
        }
        true
    }

    /// Carries out the chosen item.
    pub fn choose(&mut self, c: MenuCmd) {
        self.context_menu = None;
        match c {
            MenuCmd::Act(a) => self.save.requests.push(Request::Perform(a)),
            MenuCmd::Tree(c) => self.tree_command(c),
            MenuCmd::ShowSheet(book, k) => self.show_sheet(book, k),
            MenuCmd::SheetList(book, start, at) => self.sheet_list(book, start, at),
            MenuCmd::Connection(c) => self.change_connection(c),
            MenuCmd::FitFunction(f) => self.choose_function(f),
            MenuCmd::Filter(f) => {
                self.studio.filter = f;
                self.tree_scroll = 0.;
                self.studio.reveal = true;
            }
            MenuCmd::Sub => {}
            MenuCmd::Tool(t) => self.do_tool(t),
            #[cfg(target_arch = "wasm32")]
            MenuCmd::WebOpen => crate::platform::pick_file(),
            #[cfg(not(target_arch = "wasm32"))]
            MenuCmd::WebOpen => {}
            MenuCmd::Designate(_)
            | MenuCmd::InsertColumnsLeft
            | MenuCmd::InsertColumnsRight
            | MenuCmd::DeleteColumns
            | MenuCmd::RenameColumn
            | MenuCmd::ToggleHidden
            | MenuCmd::InsertRowsAbove
            | MenuCmd::InsertRowsBelow
            | MenuCmd::DeleteRows
            | MenuCmd::Clear
            | MenuCmd::SetColumnValues
            | MenuCmd::Plot => self.do_grid_menu(c),
            MenuCmd::PlotAs(kind) => self.plot_as(kind),
            MenuCmd::ShowInspector => self.inspector = true,
            MenuCmd::SheetSelectAll(book, k) => {
                self.show_sheet(book, k);
                self.save.requests.push(Request::Perform(Action::SelectAll));
            }
            MenuCmd::SheetCopy(book, k) => {
                self.show_sheet(book, k);
                self.save.requests.push(Request::Perform(Action::SelectAll));
                self.save.requests.push(Request::Perform(Action::Copy));
            }
            MenuCmd::Reimport(row, sheet) => match sheet {
                Some(k) => self.reimport_sheet(row, k),
                None => self.reimport_book(row, false),
            },
            MenuCmd::ShowSource(row, sheet) => self.show_source(row, sheet),
            MenuCmd::OpenRow(row) => self.open_from_project(row, false),
            MenuCmd::OpenRowTab(row) => self.open_from_project(row, true),
            MenuCmd::OpenRowSplit(row, edge) => self.open_in_split(row, edge),
            MenuCmd::ShowInFolder(row) => {
                if let Some(f) = self.folder_of(row) {
                    self.switch_folder(f);
                }
                self.reveal_shown_folder();
                self.ws.open(row);
                self.ensure_graph(row);
            }
            MenuCmd::ExportRow(row) | MenuCmd::CopyRow(row) => {
                let new = self.ws.find(row).is_none();
                self.open_row(row, new);
                let a = if matches!(c, MenuCmd::ExportRow(_)) {
                    Action::ExportGraph
                } else {
                    Action::CopyGraph
                };
                self.save.requests.push(Request::Perform(a));
            }
            MenuCmd::OpenFolder(row) => {
                let f = self.rows[row].path.clone();
                self.switch_folder(f);
            }
            MenuCmd::FoldBelow(row, shut) => {
                let path = self.rows[row].path.clone();
                for i in 1..self.rows.len() {
                    if self.rows[i].kind == Kind::Folder && self.rows[i].path.starts_with(&path) {
                        if shut {
                            self.collapsed.insert(i);
                        } else {
                            self.collapsed.remove(&i);
                        }
                    }
                }
            }
            MenuCmd::AddTextHere {
                pane,
                row,
                body,
                at,
            } => {
                self.begin_add_text();
                self.objects_press(pane, row, body, at, 1, Modifiers::default());
            }
            MenuCmd::RescaleAll(row) => {
                let ids: Vec<AxisId> = self
                    .graphs
                    .get(&row)
                    .map(|g| {
                        g.geom
                            .axes
                            .iter()
                            .map(|a| AxisId {
                                graph: row,
                                layer: a.layer,
                                kind: a.kind,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                for id in ids {
                    self.fmt_do(id, crate::axisformat::Ctl::Rescale);
                }
                self.show_axis_refusal();
            }
            MenuCmd::OriginCompare(row, on) => self.set_origin_compare(row, on),
            MenuCmd::Labels(row) => {
                self.toggle_labels(row);
                if let Some(n) = self.style.note.clone() {
                    self.flash = Some(n);
                }
            }
            MenuCmd::SecondY(g, l, p) => self.second_y_toggle(g, l, p),
            MenuCmd::Inset(g, l) => self.add_inset(g, l),
            MenuCmd::DeleteLayer(g, l) => self.delete_layer(g, l),
            MenuCmd::Mark(row) => self.mark_graph(row),
            MenuCmd::Combine => self.begin_combine(),
            MenuCmd::Style(ctl) => {
                self.style_do(ctl);
                match ctl {
                    StyleCtl::TabStyle | StyleCtl::TabFit => self.inspector = true,
                    _ => {
                        if let Some(n) = self.style.note.clone() {
                            self.flash = Some(n);
                            self.inspector = true;
                        }
                    }
                }
            }
            MenuCmd::SelectPoints(graph, layer, plot) => {
                self.select_plot_points(graph, layer, plot)
            }
            MenuCmd::AxisFormat => self.inspector = true,
            MenuCmd::Axis(ctl) => {
                if let Some(id) = self.selected_axis() {
                    self.fmt_do(id, ctl);
                    use crate::axisformat::Ctl as Axis;
                    if matches!(ctl, Axis::AddBreak | Axis::AddLine) {
                        self.inspector = true;
                    }
                    self.show_axis_refusal();
                }
            }
            MenuCmd::Obj(b) => {
                if let Selection::Object {
                    graph,
                    layer,
                    which,
                } = self.sel.clone()
                {
                    self.object_button(graph, layer, which, b);
                }
            }
            MenuCmd::TabClose(pane, idx) => {
                self.ws.focus = pane;
                if let Some(p) = self.ws.panes.get_mut(&pane) {
                    p.active = idx;
                }
                self.close_focused_tab();
            }
            MenuCmd::TabCloseOthers(pane, idx) => {
                self.ws.focus = pane;
                let n = self.ws.panes.get(&pane).map_or(0, |p| p.tabs.len());
                // From the last: the indices before it stay what they were.
                for i in (0..n).rev().filter(|&i| i != idx) {
                    self.close_tab_at(pane, i);
                }
                if let Some(p) = self.ws.panes.get_mut(&pane) {
                    p.active = 0;
                }
            }
            MenuCmd::TabMaximize(pane) => self.ws.toggle_maximize(pane),
            MenuCmd::Minimize(pane) => self.minimize_pane(pane),
            MenuCmd::Unshelve(pane) => self.ws.unshelve(pane),
            MenuCmd::TabSplit(pane, edge) => {
                self.ws.focus = pane;
                self.split_focused(edge);
            }
            MenuCmd::TabMove(pane, idx, edge) => {
                let area = self.chrome().center;
                match self.ws.split_refusal(area, pane, edge) {
                    Some(why) => self.sheet_warning = Some(why),
                    None => {
                        self.ws.move_tab(pane, idx, pane, edge);
                    }
                }
            }
            MenuCmd::CopyNote(row) => {
                if let Some(Window::Note(n)) = self.window(row) {
                    let text = n.text.clone();
                    self.flash = Some(format!("Copied the text of {}", n.name));
                    self.save.requests.push(Request::CopyText(text));
                }
            }
        }
    }

    /// A refusal of the axis format section, shown where it is: the inspector is opened.
    fn show_axis_refusal(&mut self) {
        if let Some(r) = &self.refusal {
            self.flash = Some(r.text.clone());
            self.inspector = true;
        }
    }

    /// Window `row` in a new split of the focused pane, at `edge`: as dropping it there does.
    fn open_in_split(&mut self, row: usize, edge: Edge) {
        if let Some(f) = self.folder_of(row).filter(|f| *f != self.folder) {
            self.switch_folder(f);
        }
        let area = self.chrome().center;
        let pane = self.ws.focus;
        if let Some(why) = self.ws.split_refusal(area, pane, edge) {
            self.sheet_warning = Some(why);
            return;
        }
        match self.ws.find(row) {
            Some((from, idx)) => {
                if !self.ws.move_tab(from, idx, pane, edge) {
                    self.flash = Some("That window is alone in its view already".into());
                }
            }
            None => {
                self.ws.split(pane, edge, row);
            }
        }
        self.drop_selection_off_screen();
        let f = self.ws.focus;
        self.ws.reveal(area, f);
        self.ensure_graph(row);
    }

    /// Every point of plot `plot` selected, as a rubber band over all of them would.
    fn select_plot_points(&mut self, graph: usize, layer: usize, plot: usize) {
        let Some(gv) = self.graphs.get(&graph) else {
            return;
        };
        let hits: Vec<usize> = gv
            .geom
            .points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.layer == layer && p.plot == plot)
            .map(|(i, _)| i)
            .collect();
        let geom = gv.geom.clone();
        if let Some(Window::Graph(g)) = self.window(graph) {
            let mut sel = self.sel.clone();
            sel.select_points(g, &geom, &hits, false);
            self.sel = sel;
            self.reveal = true;
        }
        self.flash = Some(format!(
            "Selected {}",
            crate::draw::plural(hits.len(), "point", "points")
        ));
    }

    // -- drawing --------------------------------------------------------------------------------

    /// The tree row the open menu is about, for its tint.
    pub fn menu_subject(&self) -> Option<usize> {
        self.context_menu.as_ref().and_then(|m| m.row)
    }

    /// The context menu, over everything.
    pub fn draw_context_menu(&self, p: &mut crate::paint::Painter<'_>) {
        let Some(m) = &self.context_menu else {
            return;
        };
        let (w, h) = (self.size.width, self.size.height);
        let (frame, boxes) = m.rects(w, h);
        let hot = match self.hover {
            Hover::Menu(i) => Some(i),
            _ => m.focus,
        };
        if !stacked(w) || m.sub_open.is_none() {
            draw_level(p, &m.items, frame, &boxes, hot, m.sub_open, None);
        }
        if let Some((items, f, bx)) = m.sub_rects(w, h) {
            let hot = match self.hover {
                Hover::MenuSub(i) => Some(i),
                _ => m.sub_focus,
            };
            let back = m
                .sub_open
                .filter(|_| stacked(w))
                .and_then(|k| m.items[k].as_ref())
                .map(|parent| (parent.title.as_str(), self.hover == Hover::MenuBack));
            draw_level(p, items, f, &bx, hot, None, back);
        }
    }
}

fn draw_level(
    p: &mut crate::paint::Painter<'_>,
    items: &[Option<MenuItem>],
    frame: Rect,
    boxes: &[Option<Rect>],
    hot: Option<usize>,
    open: Option<usize>,
    back: Option<(&str, bool)>,
) {
    let th = p.th;
    p.lift(frame, 13., false);
    p.round(frame, 13., Some(th.field), Some(th.line));
    let checks = items.iter().flatten().any(|i| i.checked);
    let mut sep_y = frame.y + 5.0;
    if let Some((title, over)) = back {
        let b = back_row(frame);
        let y = b.y + b.height / 2.;
        if over {
            p.round(b, 7., Some(th.selected), None)
        }
        let ink = if over { th.selected_text } else { th.link };
        p.symbol(crate::symbols::Symbol::Back, b.x + 16., y, 16., ink);
        let text = p.fit_run(crate::paint::sans(title, 14., true, ink), b.width - 44.);
        p.runs(b.x + 32., y, vec![text], HAlign::Left);
        sep_y += BACK_SPACE;
        p.hline(
            frame.x + 14.,
            frame.x + frame.width - 14.,
            sep_y - 2.5,
            th.line,
        );
    }
    for (i, (item, b)) in items.iter().zip(boxes).enumerate() {
        match (item, b) {
            (Some(item), Some(b)) => {
                let lit = item.enabled && hot == Some(i);
                if lit {
                    p.round(*b, 7.0, Some(th.accent), None);
                } else if open == Some(i) {
                    p.round(*b, 7.0, Some(crate::paint::with_alpha(th.text, 0.10)), None);
                }
                let col = if lit {
                    th.on_accent
                } else if item.enabled {
                    th.text
                } else {
                    th.muted
                };
                let mid = b.y + b.height / 2.0;
                let mut x = b.x + 10.0;
                if checks {
                    if item.checked {
                        p.symbol(
                            crate::symbols::Symbol::Check,
                            x + 4.,
                            mid,
                            14.,
                            if lit { col } else { th.link },
                        );
                    }
                    x += 16.0;
                }
                let allowance = if !item.sub.is_empty() {
                    27.
                } else if item.key.is_empty() {
                    10.
                } else {
                    p.text_width(item.key, 12., false) + 22.
                };
                let room = b.x + b.width - x - allowance;
                let label = p.fit_run(
                    crate::paint::sans(
                        &item.title,
                        if b.height > 32. { 14. } else { 13. },
                        false,
                        col,
                    ),
                    room,
                );
                p.runs(x, mid, vec![label], HAlign::Left);
                let ink = if lit { th.on_accent } else { th.muted };
                if !item.sub.is_empty() {
                    p.symbol(
                        crate::symbols::Symbol::Right,
                        b.x + b.width - 12.,
                        mid,
                        14.,
                        ink,
                    );
                } else if !item.key.is_empty() {
                    p.text(
                        b.x + b.width - 10.0,
                        mid,
                        item.key,
                        12.0,
                        false,
                        ink,
                        HAlign::Right,
                    );
                }
                sep_y += b.height;
            }
            _ => {
                p.hline(
                    frame.x + 10.0,
                    frame.x + frame.width - 10.0,
                    sep_y + MENU_SEP / 2.0,
                    th.line,
                );
                sep_y += MENU_SEP;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(items: Vec<Option<MenuItem>>) -> ContextMenu {
        ContextMenu::new(
            Point {
                x: 1400.0,
                y: 880.0,
            },
            items,
        )
    }

    #[test]
    fn the_context_menu_stays_in_the_window() {
        let m = menu(vec![
            Some(MenuItem::new("A", MenuCmd::Clear)),
            None,
            Some(MenuItem::new("B", MenuCmd::DeleteRows)),
        ]);
        let (f, boxes) = m.rects(1440.0, 900.0);
        assert!(f.x + f.width <= 1440.0 && f.y + f.height <= 900.0);
        assert_eq!(f.height, 2.0 * MENU_ITEM + MENU_SEP + 10.0);
        assert!(boxes[1].is_none());
        assert_eq!(boxes[2].unwrap().y, f.y + 5.0 + MENU_ITEM + MENU_SEP);
    }

    #[test]
    fn a_submenu_opens_beside_its_item_and_flips_at_the_edge() {
        let sub = vec![
            Some(MenuItem::new("One", MenuCmd::Clear)),
            Some(MenuItem::new("Two", MenuCmd::Clear)),
        ];
        let mut m = ContextMenu::new(
            Point { x: 100.0, y: 100.0 },
            vec![
                Some(MenuItem::new("A", MenuCmd::Clear)),
                Some(MenuItem::submenu("B", sub)),
            ],
        );
        assert!(m.sub_rects(1440.0, 900.0).is_none());
        m.sub_open = Some(1);
        let (f, _) = m.rects(1440.0, 900.0);
        let (_, sf, boxes) = m.sub_rects(1440.0, 900.0).unwrap();
        assert!(sf.x >= f.x + f.width - 5.0, "right of the menu");
        assert_eq!(boxes.len(), 2);
        // Near the right edge it opens on the left.
        m.at.x = 1400.0;
        let (f, _) = m.rects(1440.0, 900.0);
        let (_, sf, _) = m.sub_rects(1440.0, 900.0).unwrap();
        assert!(sf.x + sf.width <= f.x + 5.0, "left of the menu");
    }

    #[test]
    fn both_menu_levels_stay_inside_short_and_narrow_windows() {
        let sub = (0..10)
            .map(|i| Some(MenuItem::new(i.to_string(), MenuCmd::Clear)))
            .collect();
        let mut menu = menu(vec![Some(MenuItem::submenu("Edit", sub))]);
        menu.sub_open = Some(0);
        for (w, h) in [
            (320., 290.),
            (390., 844.),
            (503., 390.),
            (504., 320.),
            (568., 320.),
            (1440., 900.),
        ] {
            for x in [0., w / 3., w / 2., w - 80.] {
                menu.at = Point { x, y: h - 54. };
                let (parent, _) = menu.rects(w, h);
                let (_, f, boxes) = menu.sub_rects(w, h).unwrap();
                assert!(
                    f.x >= 4. && f.y >= 4. && f.x + f.width <= w - 4. && f.y + f.height <= h - 4.
                );
                let first = boxes[0].unwrap();
                if stacked(w) {
                    let back = back_row(f);
                    assert!(first.y >= back.y + back.height);
                    assert_eq!((parent.x, parent.width), (f.x, f.width));
                } else {
                    assert!(f.x + f.width <= parent.x + 5. || f.x + 5. >= parent.x + parent.width);
                }
            }
        }
    }

    #[test]
    fn separators_are_never_first_last_or_doubled() {
        let a = || Some(MenuItem::new("A", MenuCmd::Clear));
        let t = tidy(vec![None, a(), None, None, a(), None]);
        assert_eq!(t.len(), 3);
        assert!(t[0].is_some() && t[1].is_none() && t[2].is_some());
    }

    #[test]
    fn the_description_names_state_shortcuts_and_submenus() {
        let m = ContextMenu::new(
            Point { x: 0.0, y: 0.0 },
            vec![
                Some(MenuItem::new("Cut", MenuCmd::Act(Action::Cut)).key("Cmd-X")),
                Some(MenuItem::new("Paste", MenuCmd::Act(Action::Paste)).when(false)),
                Some(MenuItem::submenu(
                    "Type",
                    vec![Some(MenuItem::new("Line", MenuCmd::Clear).checked(true))],
                )),
            ],
        );
        assert_eq!(
            m.describe(),
            "Cut [Cmd-X] | Paste (off) | Type > (Line (on))"
        );
        assert_eq!(m.find("Type > Line").map(|i| i.checked), Some(true));
        assert!(m.find("Type > Nope").is_none());
    }

    #[test]
    fn the_keyboard_skips_what_is_off() {
        let items = vec![
            Some(MenuItem::new("A", MenuCmd::Clear)),
            Some(MenuItem::new("B", MenuCmd::Clear).when(false)),
            None,
            Some(MenuItem::new("C", MenuCmd::Clear)),
        ];
        assert_eq!(next_enabled(&items, None, 1), Some(0));
        assert_eq!(next_enabled(&items, Some(0), 1), Some(3));
        assert_eq!(next_enabled(&items, Some(3), 1), Some(0));
        assert_eq!(next_enabled(&items, None, -1), Some(3));
        assert_eq!(next_enabled(&items, Some(0), -1), Some(3));
    }
}
