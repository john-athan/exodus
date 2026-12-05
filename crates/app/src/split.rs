//! The tiled workspace: panes in a binary split tree, tabs in each pane.
//!
//! A tab is a tree row index (a window of the project). Pure data and geometry: no drawing.

use ordinate_scene::{Point, Rect};
use std::collections::BTreeMap;

pub type PaneId = u32;

/// Width of the line between two panes, in points.
pub const DIVIDER: f64 = 1.0;
/// How far from a divider a press still grabs it.
pub const DIVIDER_GRAB: f64 = 4.0;
/// Smallest share of a split either side keeps when a divider is dragged.
pub const MIN_RATIO: f64 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// The two children side by side.
    Row,
    /// The two children stacked.
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        dir: Dir,
        /// Share of the first child, 0..1.
        ratio: f64,
        a: Box<Node>,
        b: Box<Node>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    pub tabs: Vec<usize>,
    pub active: usize,
}

impl Pane {
    pub fn current(&self) -> Option<usize> {
        self.tabs.get(self.active).copied()
    }
}

/// Where on a pane something is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
    /// Into the pane, as a tab.
    Center,
}

/// A divider: `path` leads from the root to its split (false is the first child).
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub path: Vec<bool>,
    pub dir: Dir,
    /// The drawn line.
    pub line: Rect,
    /// The rectangle the split divides, for turning a drag into a ratio.
    pub span: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub root: Node,
    pub panes: BTreeMap<PaneId, Pane>,
    pub focus: PaneId,
    pub maximized: Option<PaneId>,
    next: PaneId,
}

fn split_rect(r: Rect, dir: Dir, ratio: f64) -> (Rect, Rect, Rect) {
    match dir {
        Dir::Row => {
            let w = ((r.width - DIVIDER) * ratio).round().max(0.0);
            let a = Rect { width: w, ..r };
            let line = Rect {
                x: r.x + w,
                width: DIVIDER,
                ..r
            };
            let b = Rect {
                x: r.x + w + DIVIDER,
                width: (r.width - w - DIVIDER).max(0.0),
                ..r
            };
            (a, line, b)
        }
        Dir::Column => {
            let h = ((r.height - DIVIDER) * ratio).round().max(0.0);
            let a = Rect { height: h, ..r };
            let line = Rect {
                y: r.y + h,
                height: DIVIDER,
                ..r
            };
            let b = Rect {
                y: r.y + h + DIVIDER,
                height: (r.height - h - DIVIDER).max(0.0),
                ..r
            };
            (a, line, b)
        }
    }
}

fn walk(
    n: &Node,
    r: Rect,
    path: &mut Vec<bool>,
    panes: &mut Vec<(PaneId, Rect)>,
    divs: &mut Vec<Divider>,
) {
    match n {
        Node::Leaf(id) => panes.push((*id, r)),
        Node::Split { dir, ratio, a, b } => {
            let (ra, line, rb) = split_rect(r, *dir, *ratio);
            path.push(false);
            walk(a, ra, path, panes, divs);
            path.pop();
            path.push(true);
            walk(b, rb, path, panes, divs);
            path.pop();
            divs.push(Divider {
                path: path.clone(),
                dir: *dir,
                line,
                span: r,
            });
        }
    }
}

fn leaf_ids(n: &Node, out: &mut Vec<PaneId>) {
    match n {
        Node::Leaf(id) => out.push(*id),
        Node::Split { a, b, .. } => {
            leaf_ids(a, out);
            leaf_ids(b, out);
        }
    }
}

/// Replaces the leaf `id` with what `f` makes of it. Returns whether the leaf was found.
fn replace_leaf(n: &mut Node, id: PaneId, f: &mut dyn FnMut(Node) -> Node) -> bool {
    match n {
        Node::Leaf(x) if *x == id => {
            let old = std::mem::replace(n, Node::Leaf(id));
            *n = f(old);
            true
        }
        Node::Leaf(_) => false,
        Node::Split { a, b, .. } => replace_leaf(a, id, f) || replace_leaf(b, id, f),
    }
}

/// Removes the leaf `id`, replacing its parent split by the sibling.
fn remove_leaf(n: &mut Node, id: PaneId) -> bool {
    let Node::Split { a, b, .. } = n else {
        return false;
    };
    if **a == Node::Leaf(id) {
        *n = std::mem::replace(&mut **b, Node::Leaf(id));
        return true;
    }
    if **b == Node::Leaf(id) {
        *n = std::mem::replace(&mut **a, Node::Leaf(id));
        return true;
    }
    remove_leaf(a, id) || remove_leaf(b, id)
}

fn node_at<'a>(n: &'a mut Node, path: &[bool]) -> Option<&'a mut Node> {
    match path.split_first() {
        None => Some(n),
        Some((&second, rest)) => match n {
            Node::Split { a, b, .. } => node_at(if second { b } else { a }, rest),
            Node::Leaf(_) => None,
        },
    }
}

/// Where a drop at `p` on pane rectangle `r` goes: the nearest edge when `p` is in its outer
/// quarter, else the middle.
pub fn drop_edge(r: Rect, p: Point) -> Edge {
    let fx = ((p.x - r.x) / r.width.max(1.0)).clamp(0.0, 1.0);
    let fy = ((p.y - r.y) / r.height.max(1.0)).clamp(0.0, 1.0);
    let cands = [
        (fx, Edge::Left),
        (1.0 - fx, Edge::Right),
        (fy, Edge::Top),
        (1.0 - fy, Edge::Bottom),
    ];
    let (d, e) = cands
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("four candidates");
    if d > 0.25 { Edge::Center } else { e }
}

/// The part of `r` a drop on `edge` will take, for showing the drop zone.
pub fn drop_rect(r: Rect, edge: Edge) -> Rect {
    let hw = (r.width / 2.0).round();
    let hh = (r.height / 2.0).round();
    match edge {
        Edge::Left => Rect { width: hw, ..r },
        Edge::Right => Rect {
            x: r.x + r.width - hw,
            width: hw,
            ..r
        },
        Edge::Top => Rect { height: hh, ..r },
        Edge::Bottom => Rect {
            y: r.y + r.height - hh,
            height: hh,
            ..r
        },
        Edge::Center => r,
    }
}

impl Workspace {
    /// One pane holding `tab`, or empty.
    pub fn new(tab: Option<usize>) -> Workspace {
        let mut panes = BTreeMap::new();
        panes.insert(
            1,
            Pane {
                tabs: tab.into_iter().collect(),
                active: 0,
            },
        );
        Workspace {
            root: Node::Leaf(1),
            panes,
            focus: 1,
            maximized: None,
            next: 2,
        }
    }

    /// A workspace from a split tree and its panes, as a saved layout gives them. Every leaf
    /// must have a pane and the other way round; `focus` falls back to the first pane.
    pub fn restore(
        root: Node,
        panes: BTreeMap<PaneId, Pane>,
        focus: PaneId,
        maximized: Option<PaneId>,
    ) -> Option<Workspace> {
        let mut ids = Vec::new();
        leaf_ids(&root, &mut ids);
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != ids.len() || !sorted.iter().copied().eq(panes.keys().copied()) {
            return None;
        }
        let first = *sorted.first()?;
        let focus = if panes.contains_key(&focus) {
            focus
        } else {
            first
        };
        Some(Workspace {
            root,
            next: sorted.last().copied().unwrap_or(0) + 1,
            maximized: maximized.filter(|m| panes.contains_key(m) && panes.len() > 1),
            panes,
            focus,
        })
    }

    /// Pane ids in tree order.
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut ids = Vec::new();
        leaf_ids(&self.root, &mut ids);
        ids
    }

    pub fn focused(&self) -> &Pane {
        &self.panes[&self.focus]
    }

    /// Pane rectangles in tree order, and the dividers between them. A maximized pane takes
    /// the whole area alone.
    pub fn layout(&self, area: Rect) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        if let Some(m) = self.maximized {
            return (vec![(m, area)], Vec::new());
        }
        let (mut panes, mut divs) = (Vec::new(), Vec::new());
        walk(&self.root, area, &mut Vec::new(), &mut panes, &mut divs);
        (panes, divs)
    }

    /// The divider within grabbing reach of `p`; where two meet, the nearer line wins.
    pub fn divider_at(&self, area: Rect, p: Point) -> Option<Divider> {
        let dist = |d: &Divider| {
            let dx = (d.line.x - p.x)
                .max(p.x - (d.line.x + d.line.width))
                .max(0.0);
            let dy = (d.line.y - p.y)
                .max(p.y - (d.line.y + d.line.height))
                .max(0.0);
            dx.max(dy)
        };
        self.layout(area)
            .1
            .into_iter()
            .filter(|d| dist(d) <= DIVIDER_GRAB)
            // A tie at a junction goes to the longer line, the split that holds the other.
            .min_by(|a, b| {
                let len = |d: &Divider| d.line.width.max(d.line.height);
                dist(a).total_cmp(&dist(b)).then(len(b).total_cmp(&len(a)))
            })
    }

    /// The pane showing `tab`, the focused one first.
    pub fn find(&self, tab: usize) -> Option<(PaneId, usize)> {
        let order = std::iter::once(self.focus).chain(self.panes.keys().copied());
        for id in order {
            if let Some(i) = self.panes[&id].tabs.iter().position(|&t| t == tab) {
                return Some((id, i));
            }
        }
        None
    }

    /// Shows `tab`: where it is already open, or in place of the focused pane's current tab.
    pub fn open(&mut self, tab: usize) {
        if let Some((id, i)) = self.find(tab) {
            self.focus = id;
            self.panes.get_mut(&id).expect("found").active = i;
            if self.maximized.is_some() {
                self.maximized = Some(id);
            }
            return;
        }
        let p = self.panes.get_mut(&self.focus).expect("focus exists");
        if p.tabs.is_empty() {
            p.tabs.push(tab);
            p.active = 0;
        } else {
            p.tabs[p.active] = tab;
        }
    }

    /// Adds `tab` to `pane` (or activates it there) and focuses the pane.
    pub fn add_tab(&mut self, pane: PaneId, tab: usize) {
        let Some(p) = self.panes.get_mut(&pane) else {
            return;
        };
        match p.tabs.iter().position(|&t| t == tab) {
            Some(i) => p.active = i,
            None => {
                p.tabs.push(tab);
                p.active = p.tabs.len() - 1;
            }
        }
        self.focus = pane;
    }

    /// Splits `pane` at `edge` with a new pane holding `tab`; the middle adds a tab instead.
    /// Returns the pane `tab` ends up in.
    pub fn split(&mut self, pane: PaneId, edge: Edge, tab: usize) -> PaneId {
        if edge == Edge::Center || !self.panes.contains_key(&pane) {
            self.add_tab(pane, tab);
            return pane;
        }
        let id = self.next;
        self.next += 1;
        let dir = match edge {
            Edge::Left | Edge::Right => Dir::Row,
            _ => Dir::Column,
        };
        let new_first = matches!(edge, Edge::Left | Edge::Top);
        replace_leaf(&mut self.root, pane, &mut |old| {
            let new = Box::new(Node::Leaf(id));
            let (a, b) = if new_first {
                (new, Box::new(old))
            } else {
                (Box::new(old), new)
            };
            Node::Split {
                dir,
                ratio: 0.5,
                a,
                b,
            }
        });
        self.panes.insert(
            id,
            Pane {
                tabs: vec![tab],
                active: 0,
            },
        );
        self.focus = id;
        self.maximized = None;
        id
    }

    /// Removes tab `idx` from `pane` and returns it. A pane left empty closes, unless it is
    /// the last one.
    pub fn take_tab(&mut self, pane: PaneId, idx: usize) -> Option<usize> {
        let p = self.panes.get_mut(&pane)?;
        if idx >= p.tabs.len() {
            return None;
        }
        let tab = p.tabs.remove(idx);
        if p.active >= p.tabs.len() || p.active > idx {
            p.active = p.active.saturating_sub(1);
        }
        if p.tabs.is_empty() && self.panes.len() > 1 {
            self.close_pane(pane);
        }
        Some(tab)
    }

    fn close_pane(&mut self, pane: PaneId) {
        if self.panes.len() <= 1 || !remove_leaf(&mut self.root, pane) {
            return;
        }
        self.panes.remove(&pane);
        if self.maximized == Some(pane) {
            self.maximized = None;
        }
        if self.focus == pane {
            self.focus = *self.panes.keys().next().expect("one pane left");
        }
    }

    /// Moves tab `idx` of `from` to `to`: into it at the middle, or into a new pane split off
    /// at an edge. Splitting a pane by its only tab changes nothing and is refused.
    pub fn move_tab(&mut self, from: PaneId, idx: usize, to: PaneId, edge: Edge) -> bool {
        let Some(src) = self.panes.get(&from) else {
            return false;
        };
        if idx >= src.tabs.len() || !self.panes.contains_key(&to) {
            return false;
        }
        if from == to && (edge == Edge::Center || src.tabs.len() == 1) {
            if edge == Edge::Center {
                self.panes.get_mut(&from).expect("exists").active = idx;
                self.focus = from;
            }
            return false;
        }
        let tab = self.take_tab(from, idx).expect("checked");
        self.split(to, edge, tab);
        true
    }

    /// Sets the share of the split at `path`, kept between [`MIN_RATIO`] and its complement.
    pub fn set_ratio(&mut self, path: &[bool], ratio: f64) {
        if let Some(Node::Split { ratio: r, .. }) = node_at(&mut self.root, path) {
            *r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }

    /// The ratio a divider dragged to `p` gives.
    pub fn ratio_for(div: &Divider, p: Point) -> f64 {
        match div.dir {
            Dir::Row => (p.x - div.span.x) / (div.span.width - DIVIDER).max(1.0),
            Dir::Column => (p.y - div.span.y) / (div.span.height - DIVIDER).max(1.0),
        }
    }

    /// Moves the focus to the nearest pane towards `edge`; returns whether it moved.
    pub fn focus_towards(&mut self, area: Rect, edge: Edge) -> bool {
        let (panes, _) = self.layout(area);
        let Some(&(_, cur)) = panes.iter().find(|(id, _)| *id == self.focus) else {
            return false;
        };
        let overlap = |a0: f64, a1: f64, b0: f64, b1: f64| (a1.min(b1) - a0.max(b0)).max(0.0);
        let mut best: Option<(PaneId, f64, f64)> = None;
        for &(id, r) in &panes {
            if id == self.focus {
                continue;
            }
            let (gap, ov) = match edge {
                Edge::Right => (
                    r.x - (cur.x + cur.width),
                    overlap(cur.y, cur.y + cur.height, r.y, r.y + r.height),
                ),
                Edge::Left => (
                    cur.x - (r.x + r.width),
                    overlap(cur.y, cur.y + cur.height, r.y, r.y + r.height),
                ),
                Edge::Bottom => (
                    r.y - (cur.y + cur.height),
                    overlap(cur.x, cur.x + cur.width, r.x, r.x + r.width),
                ),
                Edge::Top => (
                    cur.y - (r.y + r.height),
                    overlap(cur.x, cur.x + cur.width, r.x, r.x + r.width),
                ),
                Edge::Center => return false,
            };
            if gap < -0.5 || ov <= 0.0 {
                continue;
            }
            let better = match best {
                None => true,
                Some((_, bg, bo)) => gap < bg - 0.5 || (gap <= bg + 0.5 && ov > bo),
            };
            if better {
                best = Some((id, gap, ov));
            }
        }
        match best {
            Some((id, _, _)) => {
                self.focus = id;
                if self.maximized.is_some() {
                    self.maximized = Some(id);
                }
                true
            }
            None => false,
        }
    }

    pub fn toggle_maximize(&mut self, pane: PaneId) {
        if self.panes.len() < 2 {
            self.maximized = None;
            return;
        }
        self.maximized = if self.maximized == Some(pane) {
            None
        } else {
            Some(pane)
        };
        self.focus = pane;
    }

    /// Closes tab `idx` of `pane`.
    pub fn close_tab(&mut self, pane: PaneId, idx: usize) {
        self.take_tab(pane, idx);
    }

    /// Removes every tab showing `tab` everywhere (the window went away).
    #[cfg(test)]
    pub fn forget(&mut self, tab: usize) {
        while let Some((id, i)) = self.find(tab) {
            self.take_tab(id, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1001.0,
        height: 801.0,
    };

    fn ids(ws: &Workspace) -> Vec<(PaneId, Vec<usize>)> {
        ws.layout(AREA)
            .0
            .iter()
            .map(|(id, _)| (*id, ws.panes[id].tabs.clone()))
            .collect()
    }

    /// Four panes in a 2 x 2 grid: tabs 10 11 on top, 12 13 below.
    fn grid() -> Workspace {
        let mut ws = Workspace::new(Some(10));
        let right = ws.split(1, Edge::Right, 11);
        ws.split(1, Edge::Bottom, 12);
        ws.split(right, Edge::Bottom, 13);
        ws
    }

    #[test]
    fn a_split_puts_the_new_pane_on_its_side() {
        let mut ws = Workspace::new(Some(10));
        let id = ws.split(1, Edge::Right, 11);
        assert_eq!(ws.focus, id);
        let (panes, divs) = ws.layout(AREA);
        assert_eq!(
            panes[0],
            (
                1,
                Rect {
                    width: 500.0,
                    ..AREA
                }
            )
        );
        assert_eq!(panes[1].0, id);
        assert_eq!(panes[1].1.x, 501.0);
        assert_eq!(divs.len(), 1);
        assert_eq!(divs[0].line.x, 500.0);
        ws.split(1, Edge::Top, 12);
        assert_eq!(ids(&ws), vec![(3, vec![12]), (1, vec![10]), (2, vec![11])]);
    }

    #[test]
    fn moving_the_last_tab_away_closes_its_pane() {
        let mut ws = Workspace::new(Some(10));
        let b = ws.split(1, Edge::Right, 11);
        assert!(ws.move_tab(b, 0, 1, Edge::Center));
        assert_eq!(ids(&ws), vec![(1, vec![10, 11])]);
        assert_eq!(ws.root, Node::Leaf(1));
        // A pane cannot be split by its only tab.
        let mut one = Workspace::new(Some(10));
        assert!(!one.move_tab(1, 0, 1, Edge::Left));
        assert_eq!(ids(&one), vec![(1, vec![10])]);
        // But with two tabs it can.
        ws.panes.get_mut(&1).unwrap().active = 1;
        assert!(ws.move_tab(1, 0, 1, Edge::Bottom));
        assert_eq!(ids(&ws), vec![(1, vec![11]), (3, vec![10])]);
    }

    #[test]
    fn dividers_drag_within_limits() {
        let mut ws = Workspace::new(Some(10));
        ws.split(1, Edge::Right, 11);
        let d = ws
            .divider_at(AREA, Point { x: 503.0, y: 300.0 })
            .expect("near");
        let r = Workspace::ratio_for(&d, Point { x: 250.0, y: 0.0 });
        ws.set_ratio(&d.path, r);
        assert_eq!(ws.layout(AREA).0[0].1.width, 250.0);
        ws.set_ratio(&d.path, 0.0);
        assert_eq!(ws.layout(AREA).0[0].1.width, 120.0);
        assert!(ws.divider_at(AREA, Point { x: 400.0, y: 300.0 }).is_none());
        // Where a stacked split meets the side-by-side one, the line under the pointer wins.
        let right = ws.find(11).unwrap().0;
        ws.split(right, Edge::Bottom, 12);
        let divs = ws.layout(AREA).1;
        let col = divs.iter().find(|d| d.dir == Dir::Column).unwrap();
        let row = divs.iter().find(|d| d.dir == Dir::Row).unwrap();
        let p = Point {
            x: row.line.x + 2.0,
            y: col.line.y + 3.0,
        };
        assert_eq!(ws.divider_at(AREA, p).unwrap().dir, Dir::Row);
    }

    #[test]
    fn focus_moves_by_direction() {
        let mut ws = grid();
        ws.focus = 1;
        assert!(ws.focus_towards(AREA, Edge::Right));
        assert_eq!(ws.panes[&ws.focus].tabs, vec![11]);
        assert!(ws.focus_towards(AREA, Edge::Bottom));
        assert_eq!(ws.panes[&ws.focus].tabs, vec![13]);
        assert!(ws.focus_towards(AREA, Edge::Left));
        assert_eq!(ws.panes[&ws.focus].tabs, vec![12]);
        assert!(!ws.focus_towards(AREA, Edge::Left));
    }

    #[test]
    fn drop_edges_and_zones() {
        let r = Rect {
            x: 100.0,
            y: 100.0,
            width: 400.0,
            height: 200.0,
        };
        assert_eq!(drop_edge(r, Point { x: 110.0, y: 200.0 }), Edge::Left);
        assert_eq!(drop_edge(r, Point { x: 480.0, y: 210.0 }), Edge::Right);
        assert_eq!(drop_edge(r, Point { x: 300.0, y: 110.0 }), Edge::Top);
        assert_eq!(drop_edge(r, Point { x: 300.0, y: 290.0 }), Edge::Bottom);
        assert_eq!(drop_edge(r, Point { x: 300.0, y: 200.0 }), Edge::Center);
        assert_eq!(drop_rect(r, Edge::Right).x, 300.0);
        assert_eq!(drop_rect(r, Edge::Bottom).height, 100.0);
    }

    #[test]
    fn open_reuses_a_tab_or_replaces_the_current() {
        let mut ws = grid();
        ws.focus = 1;
        ws.open(13);
        assert_eq!(ws.panes[&ws.focus].tabs, vec![13]);
        ws.open(20);
        assert_eq!(ws.panes[&ws.focus].tabs, vec![20]);
        assert_eq!(ws.find(13), None);
    }

    #[test]
    fn maximize_shows_one_pane_and_toggles() {
        let mut ws = grid();
        ws.toggle_maximize(2);
        assert_eq!(ws.layout(AREA).0, vec![(2, AREA)]);
        assert!(ws.layout(AREA).1.is_empty());
        ws.toggle_maximize(2);
        assert_eq!(ws.layout(AREA).0.len(), 4);
        let mut one = Workspace::new(Some(1));
        one.toggle_maximize(1);
        assert_eq!(one.maximized, None);
    }

    #[test]
    fn closing_tabs_collapses_the_tree() {
        let mut ws = grid();
        ws.forget(11);
        ws.forget(13);
        assert_eq!(ids(&ws).len(), 2);
        assert_eq!(ws.layout(AREA).1.len(), 1);
        ws.forget(10);
        ws.forget(12);
        assert_eq!(ids(&ws).len(), 1);
        assert!(ws.focused().tabs.is_empty());
    }
}
