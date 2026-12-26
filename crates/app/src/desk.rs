//! The desktop of a folder: its windows where Origin left them, one over another, in the order
//! of Origin's stack. Pure: no drawing, no project. The rules in words are in
//! `docs/folders.md`, "Desktop and grid"; keep the two in step.
//!
//! A desk belongs to a [`Workspace`], whose panes, tabs and focus it shares. The split tree
//! stays valid beside it (every pane is a leaf), so a window that fills the work area can still
//! be split and shown side by side with another. Frames are kept in Origin's own pixels and
//! fitted into the work area as one picture: nothing on a desk is ever out of reach.

use crate::folders::{self, Member, Placement, Shown};
use crate::split::{Pane, PaneId, Workspace};
use exodus_scene::{Point, Rect};
use std::collections::BTreeMap;

/// How the windows of a folder are laid out: one choice for the whole project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrangement {
    /// Where Origin left them, free to move.
    #[default]
    Desktop,
    /// Side by side in reading order.
    Grid,
}

impl Arrangement {
    pub fn other(self) -> Arrangement {
        match self {
            Arrangement::Desktop => Arrangement::Grid,
            Arrangement::Grid => Arrangement::Desktop,
        }
    }
}

/// Free space around the windows, in points.
pub const MARGIN: f64 = 16.0;
/// The strip along the bottom that holds the minimized windows, while there are any.
pub const SHELF_H: f64 = 48.0;
/// The height of a window's title bar.
pub const TITLE_H: f64 = 34.0;
/// The corner radius of a window, and how far its content keeps from its edges: far enough
/// that a square corner of the content stays inside the round one.
pub const RADIUS: f64 = 11.0;
pub const EDGE: f64 = 4.0;
/// The smallest a window is shown, whatever Origin stored: a title and a readable thumbnail.
pub const MIN_W: f64 = 236.0;
pub const MIN_H: f64 = 172.0;
/// Small Origin windows are enlarged at most this much.
const MAX_SCALE: f64 = 1.5;
/// How close an edge comes to a line before it snaps, and the gap kept beside a window.
const SNAP: f64 = 6.0;
const GAP: f64 = 8.0;
/// Each window with no place of its own sits this far down and right of the one before, in
/// Origin's pixels (Origin's own step).
const STEP: f64 = 32.0;
/// A desk of windows that were never placed, in Origin's pixels.
const BLANK: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 1200.0,
    height: 800.0,
};

/// The edges of a window a drag moves: -1 left or top, 1 right or bottom, 0 neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grip {
    pub x: i8,
    pub y: i8,
}

/// What of a window is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    Minimize,
    Maximize,
    Edge(Grip),
    Body,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    /// Every pane's frame, in Origin's pixels.
    pub frames: BTreeMap<PaneId, Rect>,
    /// Every pane once, from the back to the front.
    pub order: Vec<PaneId>,
    /// The shelf, in the order the windows were put away.
    pub minimized: Vec<PaneId>,
    /// The part of Origin's area that is fitted into the work area. It keeps its value while
    /// windows move, so moving one never rescales the others.
    pub extent: Rect,
    /// The usual size of its windows (the median), likewise kept.
    pub usual: (f64, f64),
}

fn right(r: Rect) -> f64 {
    r.x + r.width
}

fn bottom(r: Rect) -> f64 {
    r.y + r.height
}

fn center(r: Rect) -> Point {
    Point {
        x: r.x + r.width / 2.0,
        y: r.y + r.height / 2.0,
    }
}

fn union(rs: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    rs.into_iter().reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect {
            x,
            y,
            width: right(a).max(right(b)) - x,
            height: bottom(a).max(bottom(b)) - y,
        }
    })
}

fn median(v: impl Iterator<Item = f64>, none: f64) -> f64 {
    let mut v: Vec<f64> = v.collect();
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(none)
}

/// `r` moved the least so that it is inside `room`; what is larger starts at its corner.
fn keep_in(r: Rect, room: Rect) -> Rect {
    Rect {
        x: r.x.min(right(room) - r.width).max(room.x),
        y: r.y.min(bottom(room) - r.height).max(room.y),
        ..r
    }
}

impl Desk {
    fn over(extent: Rect, usual: (f64, f64)) -> Desk {
        Desk {
            frames: BTreeMap::new(),
            order: Vec::new(),
            minimized: Vec::new(),
            extent,
            usual,
        }
    }

    /// Where windows can be in `area`.
    pub fn room(&self, area: Rect) -> Rect {
        let shelf = if self.minimized.is_empty() {
            0.0
        } else {
            SHELF_H - MARGIN / 2.0
        };
        Rect {
            x: area.x + MARGIN,
            y: area.y + MARGIN,
            width: (area.width - 2.0 * MARGIN).max(1.0),
            height: (area.height - 2.0 * MARGIN - shelf).max(1.0),
        }
    }

    /// Points per Origin pixel.
    pub fn scale(&self, area: Rect) -> f64 {
        let room = self.room(area);
        (room.width / self.extent.width.max(1.0))
            .min(room.height / self.extent.height.max(1.0))
            .min(MAX_SCALE)
    }

    /// Points per Origin pixel between the middles of windows, across and down. Where windows
    /// are enlarged to stay readable they move apart as much, as far as there is room, so they
    /// cover each other no more than they did in Origin.
    fn spread(&self, area: Rect) -> (f64, f64) {
        let (room, s) = (self.room(area), self.scale(area));
        let one = |least: f64, usual: f64, room: f64, extent: f64| {
            let grown = (least / (usual * s)).max(1.0);
            (s * grown).min(room / extent.max(1.0)).max(s)
        };
        (
            one(MIN_W, self.usual.0, room.width, self.extent.width),
            one(MIN_H, self.usual.1, room.height, self.extent.height),
        )
    }

    /// A frame on screen: scaled about the middle of the desk, at least readable, all of it in
    /// the room, on whole points (so a moved page can be redrawn from its kept bitmap).
    pub fn to_screen(&self, area: Rect, f: Rect) -> Rect {
        let (room, s, (sx, sy)) = (self.room(area), self.scale(area), self.spread(area));
        let (from, to, c) = (center(self.extent), center(room), center(f));
        let width = (f.width * s).max(MIN_W).min(room.width);
        let height = (f.height * s).max(MIN_H).min(room.height);
        let r = Rect {
            x: to.x + (c.x - from.x) * sx - width / 2.0,
            y: to.y + (c.y - from.y) * sy - height / 2.0,
            width,
            height,
        };
        let r = keep_in(r, room);
        Rect {
            x: r.x.round(),
            y: r.y.round(),
            width: r.width.round(),
            height: r.height.round(),
        }
    }

    /// Puts a window at `r` on screen. One that only moved keeps the size it had: it may be
    /// shown larger than it is, and must not stay so in a larger window.
    pub fn put(&mut self, area: Rect, id: PaneId, r: Rect) {
        let (room, s, (sx, sy)) = (self.room(area), self.scale(area), self.spread(area));
        let (from, to, c) = (center(self.extent), center(room), center(r));
        let (mut width, mut height) = (r.width / s, r.height / s);
        if let Some(old) = self.frames.get(&id) {
            let shown = self.to_screen(area, *old);
            if shown.width == r.width {
                width = old.width;
            }
            if shown.height == r.height {
                height = old.height;
            }
        }
        let f = Rect {
            x: from.x + (c.x - to.x) / sx - width / 2.0,
            y: from.y + (c.y - to.y) / sy - height / 2.0,
            width,
            height,
        };
        self.frames.insert(id, f);
    }

    /// The windows on the desk from the back to the front; the focused one is always in front.
    pub fn stack(&self, focus: PaneId) -> Vec<PaneId> {
        let mut v: Vec<PaneId> = self
            .order
            .iter()
            .copied()
            .filter(|id| !self.minimized.contains(id))
            .collect();
        if let Some(i) = v.iter().position(|&id| id == focus) {
            let f = v.remove(i);
            v.push(f);
        }
        v
    }

    pub fn rects(&self, area: Rect, focus: PaneId) -> Vec<(PaneId, Rect)> {
        self.stack(focus)
            .into_iter()
            .filter_map(|id| Some((id, self.to_screen(area, *self.frames.get(&id)?))))
            .collect()
    }

    /// Takes a window off the shelf. Returns whether it was there.
    fn unpack(&mut self, id: PaneId) -> bool {
        let n = self.minimized.len();
        self.minimized.retain(|m| *m != id);
        self.minimized.len() < n
    }

    pub fn raise(&mut self, id: PaneId) {
        self.order.retain(|&o| o != id);
        self.order.push(id);
    }

    /// The window in front of all others.
    pub fn front(&self) -> Option<PaneId> {
        let up = |id: &&PaneId| !self.minimized.contains(id);
        self.order.iter().rev().find(up).copied()
    }

    /// The frame of a window that has none, a step off the one of `beside`.
    fn beside(&self, beside: PaneId) -> Rect {
        let share = Rect {
            x: self.extent.x + self.extent.width * 0.15,
            y: self.extent.y + self.extent.height * 0.12,
            width: self.extent.width * 0.6,
            height: self.extent.height * 0.65,
        };
        match self.frames.get(&beside) {
            Some(f) => Rect {
                x: f.x + STEP,
                y: f.y + STEP,
                ..*f
            },
            None => share,
        }
    }

    /// Adds pane `id` in front, at `frame` or a step off the window of `from`.
    pub fn add(&mut self, id: PaneId, from: PaneId, frame: Option<Rect>) {
        let f = frame.unwrap_or_else(|| self.beside(from));
        self.frames.insert(id, f);
        self.unpack(id);
        self.raise(id);
    }

    /// Gives every pane its new number.
    pub fn rename(&mut self, map: &BTreeMap<PaneId, PaneId>) {
        self.frames = std::mem::take(&mut self.frames)
            .into_iter()
            .map(|(id, r)| (map[&id], r))
            .collect();
        self.order.iter_mut().for_each(|id| *id = map[id]);
        self.minimized = self.minimized.iter().map(|id| map[id]).collect();
    }

    pub fn remove(&mut self, id: PaneId) {
        self.frames.remove(&id);
        self.unpack(id);
        self.order.retain(|&o| o != id);
    }
}

/// The two buttons at the right end of a title bar: minimize, then maximize.
pub fn controls(bar: Rect) -> [Rect; 2] {
    let b = |k: f64| Rect {
        x: right(bar) - 6.0 - 26.0 * k,
        width: 26.0,
        ..bar
    };
    [b(2.0), b(1.0)]
}

/// The title bar of a window at `r`.
pub fn title(r: Rect) -> Rect {
    Rect {
        height: TITLE_H.min(r.height),
        ..r
    }
}

fn holds(r: Rect, p: Point) -> bool {
    crate::layout::contains(r, p)
}

/// The edge or corner of a window at `r` within reach of `p`: a few points to either side.
pub fn grip_at(r: Rect, p: Point) -> Option<Grip> {
    const OUT: f64 = 4.0;
    const IN: f64 = 4.0;
    const CORNER: f64 = 14.0;
    if !holds(crate::paint::inset(r, -OUT), p) {
        return None;
    }
    let side = |v: f64, lo: f64, hi: f64, reach: f64| {
        if v < lo + reach {
            -1
        } else if v > hi - reach {
            1
        } else {
            0
        }
    };
    let (x, y) = (side(p.x, r.x, right(r), IN), side(p.y, r.y, bottom(r), IN));
    if x == 0 && y == 0 {
        return None;
    }
    // Along an edge, near its end, both edges move.
    Some(Grip {
        x: if y != 0 {
            side(p.x, r.x, right(r), CORNER)
        } else {
            x
        },
        y: if x != 0 {
            side(p.y, r.y, bottom(r), CORNER)
        } else {
            y
        },
    })
}

/// The part of a window at `r` under `p`.
pub fn part_at(r: Rect, p: Point) -> Option<Part> {
    if let Some(g) = grip_at(r, p) {
        return Some(Part::Edge(g));
    }
    if !holds(r, p) {
        return None;
    }
    let bar = title(r);
    if !holds(bar, p) {
        return Some(Part::Body);
    }
    let [min, max] = controls(bar);
    Some(if holds(min, p) {
        Part::Minimize
    } else if holds(max, p) {
        Part::Maximize
    } else {
        Part::Title
    })
}

/// The window under `p` in `stack` (back to front), and its part.
pub fn hit(stack: &[(PaneId, Rect)], p: Point) -> Option<(PaneId, Part)> {
    stack
        .iter()
        .rev()
        .find_map(|&(id, r)| Some((id, part_at(r, p)?)))
}

/// A window at `start` dragged by (`dx`, `dy`), moved whole or by an edge, kept in `room` and
/// snapped to the room's edges and to `others`: in line with their edges, or a gap beside them.
pub fn dragged(
    start: Rect,
    grip: Option<Grip>,
    (dx, dy): (f64, f64),
    others: &[Rect],
    room: Rect,
) -> Rect {
    // The shift that brings `lo` or `hi` onto the nearest line within reach.
    let pull = |edges: &[(f64, Vec<f64>)]| {
        edges
            .iter()
            .flat_map(|(at, lines)| lines.iter().map(move |l| l - at))
            .filter(|d| d.abs() <= SNAP)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0)
    };
    // Lines for a left (top) edge and for a right (bottom) edge, across one axis.
    type Span = fn(Rect) -> (f64, f64);
    let lines = |of: Span| {
        let (a, b) = of(room);
        let (mut lo, mut hi) = (vec![a], vec![b]);
        for o in others {
            let (a, b) = of(*o);
            lo.extend([a, b + GAP]);
            hi.extend([b, a - GAP]);
        }
        (lo, hi)
    };
    let (left, rightward) = lines(|r| (r.x, r.x + r.width));
    let (top, downward) = lines(|r| (r.y, r.y + r.height));
    let Some(g) = grip else {
        let mut r = Rect {
            x: start.x + dx,
            y: start.y + dy,
            ..start
        };
        r.x += pull(&[(r.x, left), (right(r), rightward)]);
        r.y += pull(&[(r.y, top), (bottom(r), downward)]);
        return keep_in(r, room);
    };
    let axis = |side: i8, (lo, hi): (f64, f64), d: f64, least: f64, los, his, (from, to)| {
        let least = least.min(hi - lo);
        match side {
            -1 => {
                let v: f64 = lo + d;
                let v = v + pull(&[(v, los)]);
                (v.max(from).min(hi - least), hi)
            }
            1 => {
                let v: f64 = hi + d;
                let v = v + pull(&[(v, his)]);
                (lo, v.min(to).max(lo + least))
            }
            _ => (lo, hi),
        }
    };
    let (x0, x1) = axis(
        g.x,
        (start.x, right(start)),
        dx,
        MIN_W,
        left,
        rightward,
        (room.x, right(room)),
    );
    let (y0, y1) = axis(
        g.y,
        (start.y, bottom(start)),
        dy,
        MIN_H,
        top,
        downward,
        (room.y, bottom(room)),
    );
    Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

/// Whether a window at `over` hides all of the one at `r` behind it, round corners included.
pub fn covers(over: Rect, r: Rect) -> bool {
    let o = crate::paint::inset(over, RADIUS * 0.3);
    o.x <= r.x && o.y <= r.y && right(o) >= right(r) && bottom(o) >= bottom(r)
}

/// The rectangle a stored window has, whatever its state.
pub fn frame_of(p: &Placement) -> Option<Rect> {
    let (x, y, width, height) = p.rect;
    let ok = [x, y, width, height].iter().all(|v| v.is_finite()) && width > 0.0 && height > 0.0;
    ok.then_some(Rect {
        x,
        y,
        width,
        height,
    })
}

/// The first arrangement of a folder on its desk, from where Origin left its windows.
///
/// - Every window is where it was, with its place in Origin's stack; minimized ones are on the
///   shelf, hidden ones in the tree only.
/// - The window in front has the focus. One that filled Origin's area is shown at the size it
///   returns to: the desk always opens as a desk.
/// - A window with no usable rectangle is cascaded in the middle, behind the placed ones.
/// - With no placement at all the folder's first graph opens alone, as in the grid.
///
/// Panes are numbered as [`folders::arrange`] numbers them, so a window keeps its pane from one
/// arrangement to the other and can be seen moving between them.
pub fn arrange(members: &[Member]) -> Workspace {
    if members.iter().all(|m| m.placement.is_none()) {
        let first = members.iter().find(|m| m.graph).or(members.first());
        return alone(first.map(|m| m.tab));
    }
    let state = |i: usize| members[i].placement.map(|p| p.state);
    let mut ids = folders::order(members);
    let up = ids.len();
    ids.extend((0..members.len()).filter(|&i| state(i) == Some(Shown::Minimized)));
    if ids.is_empty() {
        return alone(None);
    }
    let frame = |i: usize| members[i].placement.as_ref().and_then(frame_of);
    let shown = if up > 0 { &ids[..up] } else { &ids[..] };
    let extent = union(shown.iter().filter_map(|&i| frame(i))).unwrap_or(BLANK);
    let sizes: Vec<Rect> = shown.iter().filter_map(|&i| frame(i)).collect();
    let usual = (
        median(sizes.iter().map(|r| r.width), BLANK.width),
        median(sizes.iter().map(|r| r.height), BLANK.height),
    );
    let blank = Desk::over(extent, usual);
    let mut loose = 0.0;
    let mut windows = Vec::new();
    for (k, &i) in ids.iter().enumerate() {
        let f = frame(i).unwrap_or_else(|| {
            let mut f = blank.beside(0);
            f.x += STEP * loose;
            f.y += STEP * loose;
            loose += 1.0;
            f
        });
        // What has no place in Origin's stack lies at the back.
        let z = members[i].placement.map_or(u32::MAX, |p| p.z);
        windows.push((z, (members[i].tab, f, k >= up)));
    }
    let mut order: Vec<usize> = (0..windows.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse((windows[k].0, k)));
    let windows: Vec<_> = windows.into_iter().map(|w| w.1).collect();
    build(&windows, &order, extent, usual)
}

/// A desk of `windows` (tab, frame, minimized) from the back to the front.
pub fn of(windows: &[(usize, Rect, bool)], extent: Rect, usual: (f64, f64)) -> Workspace {
    let order: Vec<usize> = (0..windows.len()).collect();
    build(windows, &order, extent, usual)
}

/// Panes are numbered from 1 as `windows` lists them; `order` is the stack, by index.
fn build(
    windows: &[(usize, Rect, bool)],
    order: &[usize],
    extent: Rect,
    usual: (f64, f64),
) -> Workspace {
    let id = |k: usize| k as PaneId + 1;
    let mut desk = Desk::over(extent, usual);
    desk.order = order.iter().map(|&k| id(k)).collect();
    let mut panes = BTreeMap::new();
    for (k, &(tab, frame, minimized)) in windows.iter().enumerate() {
        let tabs = vec![tab];
        panes.insert(id(k), Pane { tabs, active: 0 });
        desk.frames.insert(id(k), frame);
        if minimized {
            desk.minimized.push(id(k));
        }
    }
    let Some(focus) = desk.front().or(desk.order.last().copied()) else {
        return alone(None);
    };
    let ids: Vec<PaneId> = panes.keys().copied().collect();
    let tree = folders::grid_tree(&ids, BLANK.width, BLANK.height);
    let Some(mut ws) = Workspace::restore(tree, panes, focus, None) else {
        return alone(None);
    };
    ws.cards = true;
    ws.desk = Some(desk);
    ws
}

/// A desk of one window, or none.
fn alone(tab: Option<usize>) -> Workspace {
    let mut ws = Workspace::new(tab);
    ws.cards = true;
    let mut desk = Desk::over(BLANK, (BLANK.width, BLANK.height));
    desk.add(1, 1, None);
    ws.desk = Some(desk);
    ws
}

impl Workspace {
    /// Whether the windows lie on a desk now: it is one, and no window fills the area.
    pub fn desk_on(&self) -> bool {
        self.desk.is_some() && self.maximized.is_none() && self.panes.len() > 1
    }

    /// Takes the window of pane `id` off the desk and onto the shelf. The focus goes to the
    /// window that is in front then.
    pub fn minimize(&mut self, id: PaneId) {
        let Some(d) = &mut self.desk else { return };
        if !d.frames.contains_key(&id) {
            return;
        }
        if !d.minimized.contains(&id) {
            d.minimized.push(id);
        }
        if let Some(f) = d.front() {
            self.focus = f;
        }
        self.rearranged = true;
    }

    /// Puts the window with the focus in front, and off the shelf. Any code may set the focus;
    /// this makes the desk follow once the step is done.
    pub fn settle(&mut self) {
        let f = self.focus;
        let Some(d) = &mut self.desk else { return };
        // With every window on the shelf the focus has nowhere to go: it stays there.
        if d.front().is_some() && d.unpack(f) {
            self.rearranged = true;
        }
        if d.order.last() != Some(&f) {
            d.raise(f);
        }
    }

    /// Takes the window of pane `id` off the shelf, in front.
    pub fn unshelve(&mut self, id: PaneId) {
        self.focus = id;
        if let Some(d) = &mut self.desk {
            if d.unpack(id) {
                self.rearranged = true;
            }
            d.raise(id);
        }
    }

    /// Brings the next window to the front. Forwards the front one goes to the back, so going on
    /// passes through all of them; backwards the rearmost comes up. Returns whether it moved.
    pub fn cycle_desk(&mut self, back: bool) -> bool {
        let focus = self.focus;
        let Some(d) = &mut self.desk else {
            return false;
        };
        let stack = d.stack(focus);
        if stack.len() < 2 {
            return false;
        }
        if back {
            self.focus = stack[0];
        } else {
            d.order.retain(|&o| o != focus);
            d.order.insert(0, focus);
            self.focus = stack[stack.len() - 2];
        }
        self.settle();
        true
    }

    /// Focus to the nearest window whose middle lies towards (`dx`, `dy`), one of them zero.
    pub fn desk_towards(&mut self, area: Rect, dx: f64, dy: f64) -> bool {
        let stack = self.layout(area).0;
        let Some(from) = stack
            .iter()
            .find(|(id, _)| *id == self.focus)
            .map(|(_, r)| center(*r))
        else {
            return false;
        };
        let best = stack
            .iter()
            .filter(|(id, _)| *id != self.focus)
            .filter_map(|&(id, r)| {
                let c = center(r);
                let (vx, vy) = (c.x - from.x, c.y - from.y);
                let ahead = vx * dx + vy * dy;
                let aside = (vx * dy).abs() + (vy * dx).abs();
                (ahead > 1.0 && aside <= 2.0 * ahead).then_some((id, ahead + 1.5 * aside))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((id, _)) = best {
            self.focus = id;
            self.settle();
        }
        best.is_some()
    }

    /// Opens window `tab` on the desk in a pane of its own, at `frame` or beside the focused
    /// window. While one window fills the area, the new one fills it instead.
    pub fn open_on_desk(&mut self, tab: usize, frame: Option<Rect>) -> PaneId {
        let filling = self.panes.len() == 1 || self.maximized.is_some();
        let empty = self.panes.len() == 1 && self.focused().tabs.is_empty();
        self.rearranged = true;
        if empty {
            let id = self.focus;
            if let Some(p) = self.panes.get_mut(&id) {
                p.tabs.push(tab);
                p.active = 0;
            }
            if let (Some(d), Some(f)) = (&mut self.desk, frame) {
                d.frames.insert(id, f);
            }
            return id;
        }
        let from = self.focus;
        let id = self.insert_leaf(from, tab);
        if let Some(d) = &mut self.desk {
            d.add(id, from, frame);
        }
        self.focus = id;
        self.fill(filling.then_some(id));
        id
    }

    /// Adds the windows of `members` the desk does not have: made while it was not on show.
    /// They come up right behind the window in front.
    pub fn add_missing(&mut self, members: &[Member]) {
        let (focus, rearranged) = (self.focus, self.rearranged);
        let filled = self.maximized;
        let hidden = |m: &Member| m.placement.is_some_and(|p| p.state == Shown::Hidden);
        for m in members {
            if !hidden(m) && self.find(m.tab).is_none() {
                self.open_on_desk(m.tab, m.placement.as_ref().and_then(frame_of));
                self.focus = focus;
                self.settle();
            }
        }
        self.fill(filled);
        self.rearranged = rearranged;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::Edge;

    const AREA: Rect = Rect {
        x: 240.0,
        y: 60.0,
        width: 1200.0,
        height: 832.0,
    };

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn at(tab: usize, r: (f64, f64, f64, f64), state: Shown, z: u32) -> Member {
        Member {
            tab,
            graph: true,
            placement: Some(Placement { rect: r, state, z }),
        }
    }

    /// Three overlapping windows (10 behind 11 behind 12), one minimized, one hidden.
    fn folder() -> Vec<Member> {
        vec![
            at(12, (300.0, 200.0, 700.0, 500.0), Shown::Normal, 0),
            at(10, (0.0, 0.0, 800.0, 600.0), Shown::Normal, 3),
            at(11, (900.0, 100.0, 300.0, 400.0), Shown::Maximized, 1),
            at(13, (50.0, 50.0, 400.0, 300.0), Shown::Minimized, 2),
            at(14, (50.0, 50.0, 400.0, 300.0), Shown::Hidden, 4),
        ]
    }

    fn tabs(ws: &Workspace) -> Vec<usize> {
        ws.layout(AREA)
            .0
            .iter()
            .map(|(id, _)| ws.panes[id].tabs[0])
            .collect()
    }

    fn pane(ws: &Workspace, tab: usize) -> PaneId {
        ws.find(tab).expect("on the desk").0
    }

    #[test]
    fn a_desk_shows_origins_stack_with_its_front_window_focused() {
        let ws = arrange(&folder());
        assert!(ws.desk_on() && !ws.rearranged);
        assert_eq!(tabs(&ws), vec![10, 11, 12]);
        assert_eq!(ws.focused().current(), Some(12));
        assert_eq!(ws.maximized, None, "a desk opens as a desk");
        let d = ws.desk.as_ref().unwrap();
        assert_eq!(d.minimized, [pane(&ws, 13)]);
        assert_eq!(ws.find(14), None, "hidden: in the tree only");
        assert!(ws.layout(AREA).1.is_empty(), "no dividers on a desk");
        // The panes are the grid's: the same window has the same pane in both.
        let grid = folders::arrange(&folder(), AREA.width, AREA.height);
        for t in [10, 11, 12] {
            assert_eq!(ws.find(t).unwrap().0, grid.find(t).unwrap().0);
        }
    }

    #[test]
    fn the_desk_is_origins_picture_fitted_and_centred() {
        let ws = arrange(&folder());
        let d = ws.desk.as_ref().unwrap();
        assert_eq!(d.extent, rect(0.0, 0.0, 1200.0, 700.0));
        let (room, s) = (d.room(AREA), d.scale(AREA));
        let r: BTreeMap<usize, Rect> = tabs(&ws)
            .into_iter()
            .zip(ws.layout(AREA).0.into_iter().map(|p| p.1))
            .collect();
        assert!((r[&10].width - 800.0 * s).abs() <= 1.0);
        assert!((r[&12].x - r[&10].x - 300.0 * s).abs() <= 1.0);
        assert!((r[&12].y - r[&10].y - 200.0 * s).abs() <= 1.0);
        for q in r.values() {
            assert!(q.x >= room.x - 0.5 && right(*q) <= right(room) + 0.5);
            assert!(q.y >= room.y - 0.5 && bottom(*q) <= bottom(room) + 0.5);
        }
        // Equal space left and right, or above and below.
        let u = union(r.values().copied()).unwrap();
        assert!((u.x - room.x - (right(room) - right(u))).abs() <= 2.0);
        // Eight side by side, far too small to read as they are: enlarged, they use the width.
        let row: Vec<Member> = (0..8)
            .map(|i| {
                let x = f64::from(i) * 320.0;
                at(
                    i as usize,
                    (x, f64::from(i % 2) * 2600.0, 300.0, 200.0),
                    Shown::Normal,
                    0,
                )
            })
            .collect();
        let r = arrange(&row).layout(AREA).0;
        let u = union(r.iter().map(|p| p.1)).unwrap();
        assert!(u.width > 1100.0, "{u:?}");
        // Small and far away windows are still readable and in reach.
        let far = [
            at(1, (-4000.0, 0.0, 200.0, 100.0), Shown::Normal, 1),
            at(2, (4000.0, 3000.0, 200.0, 100.0), Shown::Normal, 0),
        ];
        for (_, q) in arrange(&far).layout(AREA).0 {
            assert!(q.width >= MIN_W && q.height >= MIN_H);
            assert!(q.x >= AREA.x && right(q) <= right(AREA));
            assert!(q.y >= AREA.y && bottom(q) <= bottom(AREA));
        }
    }

    #[test]
    fn a_smaller_work_area_keeps_the_picture() {
        let ws = arrange(&folder());
        let phone = rect(0.0, 64.0, 390.0, 700.0);
        for (_, r) in ws.layout(phone).0 {
            assert!(r.x >= 0.0 && right(r) <= 390.0 && bottom(r) <= 764.0);
        }
        assert_eq!(ws, arrange(&folder()), "looking changes nothing");
    }

    #[test]
    fn a_focus_set_anywhere_comes_to_the_front_and_stays_in_the_stack() {
        let mut ws = arrange(&folder());
        ws.focus = pane(&ws, 10);
        assert_eq!(tabs(&ws), vec![11, 12, 10], "at once");
        ws.settle();
        ws.focus = pane(&ws, 11);
        ws.settle();
        assert_eq!(tabs(&ws), vec![12, 10, 11], "and after the next one");
        assert!(!ws.rearranged, "raising is looking");
        // A window on the shelf that gets the focus comes off it.
        ws.focus = pane(&ws, 13);
        ws.settle();
        assert_eq!(tabs(&ws), vec![12, 10, 11, 13]);
        assert!(ws.rearranged);
    }

    #[test]
    fn minimize_hands_the_focus_on_until_the_desk_is_empty() {
        let mut ws = arrange(&folder());
        for next in [11, 10] {
            ws.minimize(ws.focus);
            ws.settle();
            assert_eq!(ws.focused().current(), Some(next));
        }
        ws.minimize(ws.focus);
        ws.settle();
        assert!(ws.layout(AREA).0.is_empty());
        assert_eq!(ws.focused().current(), Some(10));
        ws.open(12);
        assert_eq!(tabs(&ws), vec![12]);
        // Filling the area takes a window off the shelf too.
        ws.minimize(ws.focus);
        ws.toggle_maximize(pane(&ws, 11));
        ws.toggle_maximize(pane(&ws, 11));
        ws.settle();
        assert_eq!(tabs(&ws), vec![11]);
    }

    #[test]
    fn cycling_forwards_passes_every_window_and_backwards_returns() {
        let mut ws = arrange(&folder());
        let mut seen = Vec::new();
        for _ in 0..3 {
            assert!(ws.cycle_desk(false));
            seen.push(ws.focused().current().unwrap());
        }
        assert_eq!(seen, vec![11, 10, 12]);
        let before = tabs(&ws);
        ws.cycle_desk(false);
        ws.cycle_desk(true);
        assert_eq!(tabs(&ws), before);
    }

    #[test]
    fn arrows_go_to_the_window_that_way() {
        let mut ws = arrange(&folder());
        assert!(ws.focus_towards(AREA, Edge::Right));
        assert_eq!(ws.focused().current(), Some(11));
        assert!(!ws.focus_towards(AREA, Edge::Right));
        assert!(ws.focus_towards(AREA, Edge::Left));
        assert_eq!(ws.focused().current(), Some(12));
    }

    #[test]
    fn windows_open_in_front_and_a_filling_one_hands_the_area_on() {
        let mut ws = arrange(&folder());
        ws.open(20);
        assert_eq!(tabs(&ws), vec![10, 11, 12, 20]);
        ws.toggle_maximize(ws.focus);
        ws.open(21);
        assert_eq!(tabs(&ws), vec![21]);
        assert_eq!(ws.maximized, Some(ws.focus));
        ws.toggle_maximize(ws.focus);
        assert_eq!(tabs(&ws), vec![10, 11, 12, 20, 21]);
        ws.close_tab(ws.focus, 0);
        assert_eq!(ws.focused().current(), Some(20), "the next in the stack");
        assert_eq!(ws.desk.as_ref().unwrap().frames.len(), ws.panes.len());
    }

    #[test]
    fn splitting_a_window_that_fills_the_area_shows_the_two_side_by_side() {
        for lone in [true, false] {
            let mut ws = if lone {
                arrange(&folder()[..1])
            } else {
                arrange(&folder())
            };
            if !lone {
                ws.toggle_maximize(ws.focus);
            }
            ws.split(ws.focus, Edge::Right, 30);
            let r = ws.layout(AREA);
            assert_eq!((r.0.len(), r.1.len()), (2, 1));
            assert_eq!(r.0[0].1.height, AREA.height);
            // The overview then has both on the desk.
            ws.toggle_maximize(ws.focus);
            assert!(ws.desk_on());
            assert_eq!(ws.focused().current(), Some(30));
        }
    }

    #[test]
    fn a_window_made_while_the_desk_was_away_lies_behind_the_front_one() {
        let mut ws = arrange(&folder());
        let mut m = folder();
        m.push(Member {
            tab: 40,
            graph: true,
            placement: None,
        });
        ws.add_missing(&m);
        assert_eq!(tabs(&ws), vec![10, 11, 40, 12]);
        assert!(!ws.rearranged);
        assert_eq!(ws.find(14), None);
    }

    #[test]
    fn moving_a_window_moves_only_it_and_keeps_its_size() {
        let mut ws = arrange(&folder());
        let id = pane(&ws, 11);
        let before = ws.layout(AREA).0;
        let old = ws.desk.as_ref().unwrap().frames[&id];
        let mut r = before.iter().find(|p| p.0 == id).unwrap().1;
        r.x -= 100.0;
        r.y += 37.0;
        ws.desk.as_mut().unwrap().put(AREA, id, r);
        let new = ws.desk.as_ref().unwrap().frames[&id];
        assert_eq!((new.width, new.height), (old.width, old.height));
        for (a, b) in before.iter().zip(ws.layout(AREA).0) {
            assert_eq!(b.1, if a.0 == id { r } else { a.1 });
        }
    }

    #[test]
    fn edges_corners_and_buttons_are_told_apart() {
        let r = rect(100.0, 100.0, 400.0, 300.0);
        let p = |x: f64, y: f64| part_at(r, Point { x, y });
        let edge = |x, y| Some(Part::Edge(Grip { x, y }));
        assert_eq!(p(300.0, 250.0), Some(Part::Body));
        assert_eq!(p(300.0, 117.0), Some(Part::Title));
        assert_eq!(p(481.0, 117.0), Some(Part::Maximize));
        assert_eq!(p(455.0, 117.0), Some(Part::Minimize));
        assert_eq!(p(98.0, 250.0), edge(-1, 0));
        assert_eq!(p(300.0, 402.0), edge(0, 1));
        assert_eq!(p(498.0, 398.0), edge(1, 1));
        assert_eq!(p(110.0, 101.0), edge(-1, -1));
        assert_eq!(p(90.0, 250.0), None);
        // The front window takes the press where two overlap.
        let stack = [(1, r), (2, rect(300.0, 200.0, 400.0, 300.0))];
        let at = |x, y| hit(&stack, Point { x, y }).map(|h| h.0);
        assert_eq!((at(320.0, 260.0), at(150.0, 260.0)), (Some(2), Some(1)));
    }

    #[test]
    fn a_dragged_window_snaps_and_stays_in_the_room() {
        let room = rect(0.0, 0.0, 1000.0, 800.0);
        let start = rect(300.0, 300.0, 300.0, 200.0);
        let other = rect(650.0, 100.0, 300.0, 300.0);
        let go = |g, d| dragged(start, g, d, &[other], room);
        assert_eq!(go(None, (10.0, 20.0)), rect(310.0, 320.0, 300.0, 200.0));
        // A gap beside the other window, and its bottom edges in line.
        assert_eq!(go(None, (45.0, -97.0)), rect(342.0, 200.0, 300.0, 200.0));
        assert_eq!(go(None, (-900.0, 900.0)), rect(0.0, 600.0, 300.0, 200.0));
        let g = |x, y| Some(Grip { x, y });
        assert_eq!(go(g(1, 0), (38.0, 50.0)), rect(300.0, 300.0, 342.0, 200.0));
        assert_eq!(
            go(g(-1, -1), (-20.0, -30.0)),
            rect(280.0, 270.0, 320.0, 230.0)
        );
        // No smaller than readable, and the far edge stays.
        let r = go(g(-1, 0), (290.0, 0.0));
        assert_eq!((right(r), r.width), (600.0, MIN_W));
        let r = go(g(0, 1), (0.0, 2000.0));
        assert_eq!(bottom(r), 800.0);
    }

    #[test]
    fn a_window_keeps_its_pane_number_across_the_views() {
        let mut grid = folders::arrange(&folder(), AREA.width, AREA.height);
        let mut ws = arrange(&folder());
        ws.open(20);
        ws.close_tab(pane(&ws, 10), 0);
        ws.open(10);
        ws.minimize(pane(&ws, 11));
        let (order, focus) = (tabs(&ws), ws.focused().current());
        ws.adopt_ids(&grid);
        for t in [10, 11, 12] {
            assert_eq!(ws.find(t).unwrap().0, grid.find(t).unwrap().0);
        }
        assert_eq!((tabs(&ws), ws.focused().current()), (order, focus));
        assert_eq!(ws.leaves().len(), ws.panes.len());
        let d = ws.desk.as_ref().unwrap();
        assert!(d.frames.keys().eq(ws.panes.keys()));
        // The shelf is in the order they were put away: 13 came minimized.
        assert_eq!(d.minimized, [pane(&ws, 13), pane(&ws, 11)]);
        grid.adopt_ids(&ws);
        assert_eq!(grid.find(12).unwrap().0, pane(&ws, 12));
        // New panes never take a number in use.
        ws.open(30);
        assert_eq!(ws.leaves().len(), ws.panes.len());
    }

    #[test]
    fn a_desk_without_placements_opens_its_first_graph_alone() {
        let m = [Member {
            tab: 5,
            graph: true,
            placement: None,
        }];
        let ws = arrange(&m);
        assert!(!ws.desk_on() && ws.desk.is_some());
        assert_eq!(ws.layout(AREA).0, vec![(1, AREA)]);
        assert_eq!(arrange(&[]).focused().current(), None);
        // The first window opened in an empty folder takes the empty pane.
        let mut ws = arrange(&[]);
        ws.open(7);
        assert_eq!((ws.panes.len(), ws.focused().current()), (1, Some(7)));
    }
}
