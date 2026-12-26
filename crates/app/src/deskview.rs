//! The desktop in the window: pressing, moving and sizing its windows, the shelf of minimized
//! ones, and the one switch between desktop and grid. The rules are in `desk.rs` and
//! `docs/folders.md`, "Desktop and grid".

use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem};
use crate::desk::{self, Arrangement, Grip, Part};
use crate::folders::Member;
use crate::folderview::{FolderId, Shelf};
use crate::layout::contains;
use crate::paint::{self, Painter, inset, sans, stroke, with_alpha};
use crate::platform::Cursor;
use crate::rows::Kind;
use crate::split::{PaneId, Workspace};
use crate::studio::{mid, rect};
use crate::symbols::Symbol;
use crate::view::{Drag, Hover, PaneView, Viewer};
use exodus_scene::{HAlign, Point, Rect};
use std::collections::BTreeMap;

/// How far a held window goes before it moves: a click must not shift it.
const SLACK: f64 = 3.0;
const CHIP_H: f64 = 32.0;
const CHIP_MAX: f64 = 190.0;

/// The minimized windows along the bottom of the desk: a chip each, and one more that lists
/// those with no room.
pub struct Chips {
    pub chips: Vec<(PaneId, Rect)>,
    pub more: Option<(Rect, Vec<PaneId>)>,
}

impl Viewer {
    // -- desktop and grid --------------------------------------------------------------------

    /// Whether the folder has windows that could be laid out one way or the other.
    pub fn can_switch_view(&self) -> bool {
        let here = |r: &&crate::rows::Row| {
            r.is_window && r.path.len() == self.folder.len() + 1 && r.path.starts_with(&self.folder)
        };
        self.rows.iter().filter(here).nth(1).is_some()
    }

    /// Lays every folder out the other way. Each view keeps its own arrangement of each folder;
    /// the focused window, the selection, zooms and scrolling stay.
    pub fn switch_view(&mut self) {
        self.show_overview();
        let focus = self.ws.focused().current();
        self.view = self.view.other();
        let mut waiting = std::mem::take(&mut self.other_view);
        let folder = self.folder.clone();
        let ws = self.arrangement(&folder, &self.ws, waiting.remove(&folder));
        let old = std::mem::replace(&mut self.ws, ws);
        let mut left = BTreeMap::from([(folder, old)]);
        for (f, shelf) in std::mem::take(&mut self.shelved) {
            let ws = self.arrangement(&f, &shelf.ws, waiting.remove(&f));
            left.insert(f.clone(), shelf.ws);
            self.shelved.insert(f, Shelf { ws, ..shelf });
        }
        // Folders the file named for this view that were not shown yet.
        for (f, ws) in waiting {
            self.shelved.insert(f, Shelf::of(ws));
        }
        self.other_view = left;
        if let Some((pane, _)) = focus.and_then(|t| self.ws.find(t)) {
            self.ws.focus = pane;
            self.ws.settle();
        }
        self.refit_folder();
        let (area, f) = (self.chrome().center, self.ws.focus);
        self.ws.reveal(area, f);
        self.drop_selection_off_screen();
    }

    /// Folder `f` in the view on show now: as it was left there (`kept`) or arranged afresh.
    /// Panes take the numbers of the ones in `from`, the view being left, that show the same
    /// window, so what is kept by pane stays with its window and each can be seen moving.
    fn arrangement(&self, f: &FolderId, from: &Workspace, kept: Option<Workspace>) -> Workspace {
        // A grid that is still automatic is arranged for the windows and the size of today.
        let kept = kept.filter(|ws| ws.rearranged || ws.desk.is_some());
        let mut ws = match kept {
            None => self.arrange_folder(f),
            Some(mut ws) => {
                if ws.desk.is_some() {
                    // Made since: on show there and in no arrangement of the file.
                    let new: Vec<Member> = self
                        .members(f)
                        .into_iter()
                        .filter(|m| self.made_here(m.tab) && from.find(m.tab).is_some())
                        .collect();
                    ws.add_missing(&new);
                }
                ws
            }
        };
        ws.adopt_ids(from);
        ws
    }

    // -- the pointer -------------------------------------------------------------------------

    /// The window in front at `pos`.
    pub(crate) fn pane_at(&mut self, pos: Point) -> Option<PaneView> {
        let views = self.pane_views();
        views.into_iter().rev().find(|v| contains(v.rect, pos))
    }

    fn part_under(&self, pos: Point) -> Option<(PaneId, Part)> {
        let area = self.chrome().center;
        if !self.ws.desk_on() || self.show_warnings || !contains(area, pos) {
            return None;
        }
        desk::hit(&self.ws.layout(area).0, pos)
    }

    /// A press on the desk. Returns whether that was all: a press inside the window in front
    /// goes on to what it shows.
    pub(crate) fn press_desk(&mut self, pos: Point, clicks: u32) -> bool {
        if !self.ws.desk_on() {
            return false;
        }
        let area = self.chrome().center;
        let shelf = self.shelf(area);
        if let Some(&(id, _)) = shelf.chips.iter().find(|(_, r)| contains(*r, pos)) {
            self.ws.unshelve(id);
            return true;
        }
        if let Some((r, rest)) = shelf.more
            && contains(r, pos)
        {
            let items = rest
                .into_iter()
                .map(|id| Some(MenuItem::new(self.pane_name(id), MenuCmd::Unshelve(id))))
                .collect();
            self.context_menu = Some(ContextMenu::new(Point { x: r.x, y: r.y }, items));
            return true;
        }
        let Some((id, part)) = self.part_under(pos) else {
            return true;
        };
        let front = self.ws.focus == id;
        self.ws.focus = id;
        self.ws.settle();
        let hold = |v: &mut Viewer, grip| {
            let start = v.ws.layout(area).0.iter().find(|p| p.0 == id).map(|p| p.1);
            let frame = v.ws.desk.as_ref().and_then(|d| d.frames.get(&id)).copied();
            if let (Some(start), Some(frame)) = (start, frame) {
                v.drag = Drag::Frame {
                    pane: id,
                    grip,
                    from: pos,
                    start,
                    frame,
                    moved: false,
                };
            }
        };
        match part {
            Part::Edge(g) => hold(self, Some(g)),
            Part::Minimize => self.minimize_pane(id),
            Part::Maximize => self.focus_page(),
            Part::Title => {
                let v = self.pane_at(pos);
                if let Some(v) = &v
                    && let Some((_, b)) = self.overview_warning(v)
                    && contains(b, pos)
                {
                    self.open_project_report(v.tab);
                } else if let Some(v) = &v
                    && let (Some(b), Some(t)) = (v.badge, v.tab)
                    && contains(b, pos)
                {
                    self.toggle_link(t);
                } else if clicks >= 2 {
                    self.focus_page();
                } else {
                    hold(self, None);
                }
            }
            // The press that brings a window forward does nothing else to it.
            Part::Body => return !front,
        }
        true
    }

    pub(crate) fn minimize_pane(&mut self, id: PaneId) {
        self.ws.minimize(id);
        self.ws.settle();
        self.drop_selection_off_screen();
    }

    /// The held window follows the pointer.
    pub(crate) fn drag_frame(&mut self, pos: Point) {
        let area = self.chrome().center;
        let Drag::Frame {
            pane,
            grip,
            from,
            start,
            moved,
            ..
        } = &mut self.drag
        else {
            return;
        };
        let d = (pos.x - from.x, pos.y - from.y);
        if !*moved && d.0.abs().max(d.1.abs()) < SLACK {
            return;
        }
        *moved = true;
        let (pane, grip, start) = (*pane, *grip, *start);
        let others: Vec<Rect> = self
            .ws
            .layout(area)
            .0
            .into_iter()
            .filter(|(id, _)| *id != pane)
            .map(|(_, r)| r)
            .collect();
        if let Some(desk) = &mut self.ws.desk {
            let r = desk::dragged(start, grip, d, &others, desk.room(area));
            desk.put(area, pane, r);
        }
    }

    /// Whether `pos` holds a window of the desk by its title bar or an edge: a finger there
    /// moves it instead of scrolling.
    pub(crate) fn desk_handle(&self, pos: Point) -> bool {
        matches!(self.part_under(pos), Some((_, Part::Title | Part::Edge(_))))
    }

    /// What the pointer is over on the desk; `None` inside the window in front, where what it
    /// shows answers.
    pub(crate) fn desk_hover(&mut self, pos: Point) -> Option<Hover> {
        if !self.ws.desk_on() {
            return None;
        }
        let shelf = self.shelf(self.chrome().center);
        if let Some(&(id, _)) = shelf.chips.iter().find(|(_, r)| contains(*r, pos)) {
            return Some(Hover::Chip(id));
        }
        if shelf.more.is_some_and(|(r, _)| contains(r, pos)) {
            return Some(Hover::Chip(0));
        }
        match self.part_under(pos) {
            Some((id, Part::Body)) if id == self.ws.focus => None,
            Some((id, part)) => Some(Hover::Desk(id, part)),
            None => Some(Hover::None),
        }
    }

    pub(crate) fn desk_cursor(&mut self, pos: Point) -> Option<Cursor> {
        Some(match self.desk_hover(pos)? {
            Hover::Chip(_) | Hover::Desk(_, Part::Minimize | Part::Maximize) => {
                Cursor::PointingHand
            }
            Hover::Desk(_, Part::Edge(g)) => grip_cursor(g),
            Hover::Desk(id, Part::Title) => {
                let v = self.pane_at(pos).filter(|v| v.id == id)?;
                let on = |r: Option<Rect>| r.is_some_and(|r| contains(r, pos));
                if on(v.badge) || on(self.overview_warning(&v).map(|w| w.1)) {
                    Cursor::PointingHand
                } else {
                    Cursor::Arrow
                }
            }
            _ => Cursor::Arrow,
        })
    }

    /// The tooltip on the desk outside of what a window shows; `None` leaves it to the rest.
    pub(crate) fn desk_tip(&mut self, pos: Point) -> Option<Option<String>> {
        Some(match self.desk_hover(pos)? {
            Hover::Chip(0) => Some("More minimized windows".into()),
            Hover::Chip(id) => Some(format!("Bring back {}", self.pane_name(id))),
            Hover::Desk(id, Part::Minimize) => Some(format!("Minimize {}", self.pane_name(id))),
            Hover::Desk(id, Part::Maximize) => Some(format!("Focus on {}", self.pane_name(id))),
            Hover::Desk(_, Part::Title) => return None,
            _ => None,
        })
    }

    pub(crate) fn pane_name(&self, id: PaneId) -> String {
        let row = self.ws.panes.get(&id).and_then(|p| p.current());
        row.map_or_else(String::new, |r| self.row_labels(r).0)
    }

    // -- a window dragged in from the project ---------------------------------------------------

    /// Where window `row`, dropped at `pos`, would lie: its title bar under the pointer.
    pub(crate) fn desk_drop(&self, row: usize, pos: Point) -> Option<Rect> {
        let area = self.chrome().center;
        let d = self.ws.desk.as_ref().filter(|_| self.ws.desk_on())?;
        if !contains(area, pos) {
            return None;
        }
        let own = self.ws.find(row).and_then(|(id, _)| d.frames.get(&id));
        let r = match own {
            Some(f) => d.to_screen(area, *f),
            None => rect(0., 0., area.width * 0.45, area.height * 0.5),
        };
        let start = Rect {
            x: pos.x - r.width.max(desk::MIN_W) / 2.,
            y: pos.y - desk::TITLE_H / 2.,
            width: r.width.max(desk::MIN_W),
            height: r.height.max(desk::MIN_H),
        };
        Some(desk::dragged(start, None, (0., 0.), &[], d.room(area)))
    }

    pub(crate) fn drop_on_desk(&mut self, row: usize, pos: Point) {
        let Some(r) = self.desk_drop(row, pos) else {
            return;
        };
        let area = self.chrome().center;
        self.ws.open(row);
        let id = self.ws.focus;
        if let Some(d) = &mut self.ws.desk {
            d.put(area, id, r);
        }
        self.ws.rearranged = true;
        self.ensure_graph(row);
    }

    // -- the shelf ------------------------------------------------------------------------------

    pub(crate) fn shelf(&self, area: Rect) -> Chips {
        let mut out = Chips {
            chips: Vec::new(),
            more: None,
        };
        let Some(d) = self.ws.desk.as_ref().filter(|_| self.ws.desk_on()) else {
            return out;
        };
        let p = Painter::new(self.theme(), &self.ui);
        let y = area.y + area.height - 14. - CHIP_H;
        let end = area.x + area.width - desk::MARGIN;
        let mut x = area.x + desk::MARGIN;
        let ids: Vec<PaneId> = d.minimized.to_vec();
        for (k, &id) in ids.iter().enumerate() {
            let w = (p.text_width(&self.pane_name(id), 12.5, false) + 46.).min(CHIP_MAX);
            // Room for the chip that stands for the rest, unless this is the last one.
            let tail = if k + 1 < ids.len() { 60. } else { 0. };
            if x + w + tail > end {
                out.more = Some((rect(x, y, 52., CHIP_H), ids[k..].to_vec()));
                break;
            }
            out.chips.push((id, rect(x, y, w, CHIP_H)));
            x += w + 8.;
        }
        out
    }

    /// Where a minimized window goes to and comes from.
    pub(crate) fn chip_of(&self, id: PaneId) -> Option<Rect> {
        let shelf = self.shelf(self.chrome().center);
        let chip = shelf.chips.iter().find(|c| c.0 == id).map(|c| c.1);
        chip.or(shelf.more.filter(|m| m.1.contains(&id)).map(|m| m.0))
    }

    fn kind_symbol(kind: Kind) -> Symbol {
        match kind {
            Kind::Graph => Symbol::Graph,
            Kind::Note => Symbol::Report,
            _ => Symbol::Book,
        }
    }

    pub(crate) fn draw_shelf(&self, p: &mut Painter<'_>, area: Rect) {
        let t = p.th;
        let shelf = self.shelf(area);
        let base = |p: &mut Painter<'_>, r: Rect, on: bool| {
            p.lift(r, CHIP_H / 2., false);
            let edge = if on { t.focus } else { t.line };
            p.round(r, CHIP_H / 2., Some(t.chrome), Some(edge));
            if on {
                p.round(r, CHIP_H / 2., Some(with_alpha(t.text, 0.05)), None);
            }
        };
        for (id, r) in shelf.chips {
            let row = self.ws.panes.get(&id).and_then(|p| p.current());
            let on =
                self.hover == Hover::Chip(id) || row.is_some_and(|r| self.hover == Hover::Tree(r));
            base(p, r, on);
            let y = mid(r).y;
            if let Some(row) = row {
                let icon = Self::kind_symbol(self.rows[row].kind);
                p.symbol(icon, r.x + 18., y, 15., t.link);
            }
            let name = sans(&self.pane_name(id), 12.5, false, t.text);
            let name = p.fit_run(name, r.width - 44.);
            p.runs(r.x + 32., y, vec![name], HAlign::Left);
        }
        if let Some((r, rest)) = shelf.more {
            base(p, r, self.hover == Hover::Chip(0));
            let at = mid(r);
            let n = format!("+{}", rest.len());
            p.text(at.x, at.y, &n, 12.5, true, t.muted, HAlign::Center);
        }
    }

    /// Shows where a window lies while the pointer is on its row in the project: outlined, over
    /// whatever covers it.
    pub(crate) fn draw_peek(&self, p: &mut Painter<'_>, views: &[PaneView]) {
        let Hover::Tree(row) = self.hover else { return };
        let Some(v) = views.iter().find(|v| v.tab == Some(row)) else {
            return;
        };
        let path = paint::round_path(v.rect, desk::RADIUS);
        p.path(
            path,
            Some(with_alpha(p.th.accent, 0.10)),
            Some(stroke(p.th.focus, 2.5)),
        );
    }

    /// The buttons at the right of a title bar: quiet but on the window in front and the one
    /// pointed at.
    pub(crate) fn draw_controls(&self, p: &mut Painter<'_>, v: &PaneView, bar: Rect) {
        let over = match self.hover {
            Hover::Desk(id, part) if id == v.id => Some(part),
            _ => None,
        };
        let [min, max] = desk::controls(bar);
        for (r, part, icon, size) in [
            (min, Part::Minimize, Symbol::Minus, 16.),
            (max, Part::Maximize, Symbol::Focus, 15.),
        ] {
            let on = over == Some(part);
            if on {
                p.round(inset(r, 2.), 8., Some(with_alpha(p.th.text, 0.08)), None);
            }
            let ink = match (on, v.focused || over.is_some()) {
                (true, _) => p.th.text,
                (_, true) => p.th.muted,
                _ => with_alpha(p.th.muted, 0.45),
            };
            p.symbol(icon, mid(r).x, mid(r).y, size, ink);
        }
    }

    /// The desk for the script log: windows from the back to the front, then the shelf.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn desk_state(&self) -> String {
        let name = |id: PaneId| {
            let row = self.ws.panes.get(&id).and_then(|p| p.current());
            row.and_then(|r| self.window_name(r)).unwrap_or_default()
        };
        let mut s = format!("  view: {:?}\n", self.view);
        if !self.ws.desk_on() {
            return s;
        }
        let up: Vec<String> = self
            .pane_targets()
            .into_iter()
            .map(|(id, r)| {
                let n = name(id);
                format!("{n} [{},{} {}x{}]", r.x, r.y, r.width, r.height)
            })
            .collect();
        s += &format!("  desk: {}\n", up.join(" < "));
        let down = self.ws.desk.iter().flat_map(|d| d.minimized.iter());
        let down: Vec<String> = down.map(|&id| name(id)).collect();
        s += &format!("  shelf: [{}]\n", down.join(", "));
        s
    }

    /// Where a script finds a part of the desk's window `name`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn desk_target(&self, name: &str, part: &str) -> Option<Point> {
        let is = |id: PaneId| {
            let row = self.ws.panes.get(&id).and_then(|p| p.current());
            row.and_then(|r| self.window_name(r)).as_deref() == Some(name)
        };
        if part == "chip" {
            let shelf = self.shelf(self.chrome().center);
            return shelf.chips.into_iter().find(|c| is(c.0)).map(|c| mid(c.1));
        }
        let r = self.pane_targets().into_iter().find(|p| is(p.0))?.1;
        let bar = desk::title(r);
        let [min, max] = desk::controls(bar);
        let (c, right, bottom) = (mid(r), r.x + r.width, r.y + r.height);
        let (x, y) = match part {
            "title" => (r.x + 60., mid(bar).y),
            "body" => (c.x, c.y),
            "min" => (mid(min).x, mid(min).y),
            "max" => (mid(max).x, mid(max).y),
            "left" => (r.x, c.y),
            "right" => (right, c.y),
            "bottom" => (c.x, bottom),
            "corner" => (right - 2., bottom - 2.),
            _ => return None,
        };
        Some(Point { x, y })
    }
}

/// There is no diagonal pointer on every platform: a corner shows the one of its width.
pub(crate) fn grip_cursor(g: Grip) -> Cursor {
    if g.x == 0 {
        Cursor::ResizeUpDown
    } else {
        Cursor::ResizeLeftRight
    }
}

/// The tool that switches shows where it leads: its symbol, name and explanation.
pub(crate) fn switch_look(to: Arrangement) -> (Symbol, &'static str, &'static str) {
    match to {
        Arrangement::Desktop => (
            Symbol::Desktop,
            "Desktop",
            "Show the windows where Origin left them (V)",
        ),
        Arrangement::Grid => (
            Symbol::Overview,
            "Grid",
            "Show the windows side by side (V)",
        ),
    }
}
