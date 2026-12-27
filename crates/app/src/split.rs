//! The tiled workspace: panes in a binary split tree, tabs in each pane.
//!
//! A tab is a tree row index (a window of the project). Pure data and geometry: no drawing.
//!
//! A workspace normally fills the work area. One with a least row height ([`Workspace::row_min`],
//! set for folders of many windows) is laid out in a taller area, as many least rows high as its
//! deepest stack of panes, and scrolls vertically through the work area; the split tree, its
//! ratios, dividers and drops work the same, in the scrolled coordinates.

use exodus_scene::{Point, Rect};
use std::collections::{BTreeMap, BTreeSet};

pub type PaneId = u32;

/// Width of the line between two panes, in points.
pub const DIVIDER: f64 = 1.0;
/// How far from a divider a press still grabs it.
pub const DIVIDER_GRAB: f64 = 4.0;
/// Smallest share of a split either side keeps when a divider is dragged.
pub const MIN_RATIO: f64 = 0.12;
/// The narrowest and the shortest pane a split may make, in points: room for a tab bar, a few
/// grid columns or rows, a readable graph.
pub const MIN_PANE_W: f64 = 220.0;
pub const MIN_PANE_H: f64 = 160.0;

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
    /// Panes split off the maximized one while it was maximized: shown with it, in their own
    /// part of the tree, while the rest stays hidden.
    pub max_group: BTreeSet<PaneId>,
    /// The least height of one row of panes, in points. `None` (the usual case) fits the tree
    /// into the area; with a value the tree gets at least this much per pane in its deepest
    /// stack and the workspace scrolls.
    pub row_min: Option<f64>,
    /// How far the workspace is scrolled down, in points; kept within what the area allows.
    pub scroll: f64,
    /// Whether the user changed the arrangement (split, moved, closed or added a tab, dragged a
    /// divider, maximized a pane) since it was made automatically. Only such workspaces are
    /// saved, so a folder left alone gets the current automatic arrangement next time.
    pub rearranged: bool,
    /// Folder overview mode survives a round trip through a single figure.
    /// A hand-made split keeps showing all its panes when navigating the tree.
    pub cards: bool,
    /// The folder's desktop, when its windows lie where Origin left them (`desk.rs`). The split
    /// tree stays valid beside it and is what shows while a window fills the area.
    pub desk: Option<crate::desk::Desk>,
    next: PaneId,
}

/// The number of panes in the deepest stack of `n`: what its height must hold.
fn stack_depth(n: &Node) -> usize {
    match n {
        Node::Leaf(_) => 1,
        Node::Split {
            dir: Dir::Column,
            a,
            b,
            ..
        } => stack_depth(a) + stack_depth(b),
        Node::Split { a, b, .. } => stack_depth(a).max(stack_depth(b)),
    }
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

/// The smallest subtree of `n` whose leaves include every pane of `want`, and the path to it.
fn least_holding<'a>(
    n: &'a Node,
    want: &BTreeSet<PaneId>,
    path: &mut Vec<bool>,
) -> Option<(&'a Node, Vec<bool>)> {
    let mut ids = Vec::new();
    leaf_ids(n, &mut ids);
    if !want.iter().all(|w| ids.contains(w)) {
        return None;
    }
    if let Node::Split { a, b, .. } = n {
        for (side, child) in [(false, a), (true, b)] {
            path.push(side);
            let found = least_holding(child, want, path);
            path.pop();
            if found.is_some() {
                return found;
            }
        }
    }
    Some((n, path.clone()))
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
            max_group: BTreeSet::new(),
            row_min: None,
            scroll: 0.0,
            rearranged: false,
            cards: false,
            desk: None,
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
            max_group: BTreeSet::new(),
            panes,
            focus,
            row_min: None,
            scroll: 0.0,
            rearranged: false,
            cards: false,
            desk: None,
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

    /// The height the tree is laid out in: the area's, or more for a workspace with a least
    /// row height whose deepest stack needs more.
    fn content_height(&self, area: Rect) -> f64 {
        match (self.row_min, self.maximized) {
            (Some(h), None) => {
                let k = stack_depth(&self.root) as f64;
                area.height.max(k * h + (k - 1.0) * DIVIDER)
            }
            _ => area.height,
        }
    }

    /// How far the workspace can scroll in `area`: zero unless its content is taller.
    pub fn max_scroll(&self, area: Rect) -> f64 {
        (self.content_height(area) - area.height).max(0.0)
    }

    /// The rectangle the tree is laid out in: `area`, or a taller one moved up by the scroll.
    pub fn content(&self, area: Rect) -> Rect {
        let s = self.scroll.clamp(0.0, self.max_scroll(area));
        Rect {
            y: area.y - s,
            height: self.content_height(area),
            ..area
        }
    }

    /// Scrolls down by `dy` points (up when negative), within limits. Returns whether it moved.
    pub fn scroll_by(&mut self, area: Rect, dy: f64) -> bool {
        let max = self.max_scroll(area);
        let before = self.scroll.clamp(0.0, max);
        self.scroll = (before + dy).clamp(0.0, max);
        self.scroll != before
    }

    /// Scrolls the least so that `pane` is in view: its top if it is taller than the area.
    pub fn reveal(&mut self, area: Rect, pane: PaneId) {
        let Some(&(_, r)) = self.layout(area).0.iter().find(|(id, _)| *id == pane) else {
            return;
        };
        let max = self.max_scroll(area);
        let s = self.scroll.clamp(0.0, max);
        let top = r.y - area.y + s;
        let bottom = top + r.height;
        self.scroll = if top < s || r.height > area.height {
            top
        } else if bottom > s + area.height {
            bottom - area.height
        } else {
            s
        }
        .clamp(0.0, max);
    }

    /// Pane rectangles in tree order (on a desk: from the back to the front), and the dividers
    /// between them, in screen coordinates: a scrolled workspace's panes may lie partly or
    /// wholly outside `area`. A maximized pane
    /// takes the whole area alone, or shares it with the panes split off it since
    /// ([`Workspace::max_group`]): the part of the tree that holds them is laid out in it.
    pub fn layout(&self, area: Rect) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        if self.desk_on()
            && let Some(d) = &self.desk
        {
            return (d.rects(area, self.focus), Vec::new());
        }
        let (mut panes, mut divs) = (Vec::new(), Vec::new());
        if let Some(m) = self.maximized {
            if self.max_group.is_empty() {
                return (vec![(m, area)], Vec::new());
            }
            let mut want = self.max_group.clone();
            want.insert(m);
            if let Some((node, mut path)) = least_holding(&self.root, &want, &mut Vec::new()) {
                walk(node, area, &mut path, &mut panes, &mut divs);
                return (panes, divs);
            }
            return (vec![(m, area)], Vec::new());
        }
        walk(
            &self.root,
            self.content(area),
            &mut Vec::new(),
            &mut panes,
            &mut divs,
        );
        (panes, divs)
    }

    /// Whether window `tab` is on screen: the tab shown by one of the panes on screen.
    pub fn on_screen(&self, tab: usize) -> bool {
        self.shown()
            .iter()
            .any(|id| self.panes.get(id).and_then(Pane::current) == Some(tab))
    }

    /// The panes on screen: all, or the maximized one and those split off it. What lies on a
    /// desk's shelf is not.
    pub fn shown(&self) -> BTreeSet<PaneId> {
        if self.desk_on()
            && let Some(d) = &self.desk
        {
            return d.stack(self.focus).into_iter().collect();
        }
        match self.maximized {
            Some(m) => {
                let mut s = self.max_group.clone();
                s.insert(m);
                s
            }
            None => self.panes.keys().copied().collect(),
        }
    }

    /// Maximizes `id` (or nothing), forgetting the panes split off the one maximized before.
    fn set_maximized(&mut self, id: Option<PaneId>) {
        self.maximized = id;
        self.max_group.clear();
    }

    /// Fills the area with `id`, if there is another pane to hide.
    pub(crate) fn fill(&mut self, id: Option<PaneId>) {
        self.set_maximized(id.filter(|_| self.panes.len() > 1));
    }

    /// Numbers the panes as `like` numbers the ones showing the same windows; the others get
    /// numbers `like` does not use.
    pub fn adopt_ids(&mut self, like: &Workspace) {
        let mut taken: BTreeSet<PaneId> = BTreeSet::new();
        let mut map: BTreeMap<PaneId, PaneId> = BTreeMap::new();
        for (&id, p) in &self.panes {
            if let Some((to, _)) = p.current().and_then(|t| like.find(t))
                && taken.insert(to)
            {
                map.insert(id, to);
            }
        }
        let mut next = like.next.max(self.next);
        for &id in self.panes.keys() {
            map.entry(id).or_insert_with(|| {
                next += 1;
                next - 1
            });
        }
        fn rename(n: &mut Node, map: &BTreeMap<PaneId, PaneId>) {
            match n {
                Node::Leaf(id) => *id = map[id],
                Node::Split { a, b, .. } => {
                    rename(a, map);
                    rename(b, map);
                }
            }
        }
        rename(&mut self.root, &map);
        self.panes = std::mem::take(&mut self.panes)
            .into_iter()
            .map(|(id, p)| (map[&id], p))
            .collect();
        self.focus = map[&self.focus];
        self.maximized = self.maximized.map(|m| map[&m]);
        self.max_group = self.max_group.iter().map(|g| map[g]).collect();
        if let Some(d) = &mut self.desk {
            d.rename(&map);
        }
        self.next = next;
    }

    /// Brings `id` on screen while a pane is maximized: it already is when it is one of the
    /// maximized group, else it becomes the one maximized.
    fn show_maximized(&mut self, id: PaneId) {
        if self.maximized.is_some() && !self.shown().contains(&id) {
            self.set_maximized(Some(id));
        }
    }

    /// Why `pane` cannot be split at `edge` in `area`, or `None`: each half must keep at least
    /// [`MIN_PANE_W`] by [`MIN_PANE_H`]. A workspace with a least row height grows downwards,
    /// so only its widths are checked.
    pub fn split_refusal(&self, area: Rect, pane: PaneId, edge: Edge) -> Option<String> {
        if edge == Edge::Center || self.desk_on() {
            return None;
        }
        let (panes, _) = self.layout(area);
        let r = panes.iter().find(|(id, _)| *id == pane)?.1;
        let wide = matches!(edge, Edge::Left | Edge::Right);
        let (have, least, what) = if wide {
            (r.width, MIN_PANE_W, "wide")
        } else {
            (r.height, MIN_PANE_H, "tall")
        };
        if !wide && self.row_min.is_some() && self.maximized.is_none() {
            return None;
        }
        let half = ((have - DIVIDER) / 2.0).floor();
        (half < least).then(|| {
            format!(
                "Not split: the halves would be {half:.0} pt {what}, a view needs at least {least:.0} pt. Close a view or widen the window."
            )
        })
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

    /// Shows `tab`: where it is already open, or in place of the focused pane's current tab. On
    /// a desk it comes to the front, in a window of its own if it has none.
    pub fn open(&mut self, tab: usize) {
        if let Some((id, i)) = self.find(tab) {
            self.unshelve(id);
            self.panes.get_mut(&id).expect("found").active = i;
            self.show_maximized(id);
            return;
        }
        if self.desk.is_some() {
            self.open_on_desk(tab, None);
            return;
        }
        self.rearranged = true;
        let p = self.panes.get_mut(&self.focus).expect("focus exists");
        if p.tabs.is_empty() {
            p.tabs.push(tab);
            p.active = 0;
        } else {
            p.tabs[p.active] = tab;
        }
    }

    /// Shows `tab` as one more tab of `pane` and leaves the focus where it is.
    pub fn tab_behind(&mut self, pane: PaneId, tab: usize) {
        let Some(p) = self.panes.get_mut(&pane) else {
            return;
        };
        let i = p.tabs.iter().position(|&t| t == tab).unwrap_or_else(|| {
            p.tabs.push(tab);
            p.tabs.len() - 1
        });
        p.active = i;
        self.rearranged = true;
    }

    /// Adds `tab` to `pane` (or activates it there) and focuses the pane.
    pub fn add_tab(&mut self, pane: PaneId, tab: usize) {
        if self.desk.is_some() {
            return self.open(tab);
        }
        let Some(p) = self.panes.get_mut(&pane) else {
            return;
        };
        match p.tabs.iter().position(|&t| t == tab) {
            Some(i) => p.active = i,
            None => {
                p.tabs.push(tab);
                p.active = p.tabs.len() - 1;
                self.rearranged = true;
            }
        }
        self.focus = pane;
    }

    /// Splits `pane` at `edge` with a new pane holding `tab`; the middle adds a tab instead.
    /// Returns the pane `tab` ends up in.
    pub fn split(&mut self, pane: PaneId, edge: Edge, tab: usize) -> PaneId {
        if edge == Edge::Center || !self.panes.contains_key(&pane) {
            self.add_tab(pane, tab);
            return if self.desk.is_some() {
                self.focus
            } else {
                pane
            };
        }
        // A lone window of a desk fills the area: split, the two share it.
        if self.desk.is_some() && self.panes.len() == 1 {
            self.maximized = Some(pane);
        }
        let id = self.next;
        self.next += 1;
        self.cards = self.desk.is_some();
        self.rearranged = true;
        if let Some(d) = &mut self.desk {
            d.add(id, pane, None);
        }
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
        // Splitting what is maximized splits only what is on screen; elsewhere it shows all.
        match self.maximized {
            Some(_) if self.shown().contains(&pane) => {
                self.max_group.insert(id);
            }
            _ => self.set_maximized(None),
        }
        id
    }

    /// A new pane holding `tab`, beside `pane` in the tree. The desk places it.
    pub(crate) fn insert_leaf(&mut self, pane: PaneId, tab: usize) -> PaneId {
        let id = self.next;
        self.next += 1;
        replace_leaf(&mut self.root, pane, &mut |old| Node::Split {
            dir: Dir::Row,
            ratio: 0.5,
            a: Box::new(old),
            b: Box::new(Node::Leaf(id)),
        });
        self.panes.insert(
            id,
            Pane {
                tabs: vec![tab],
                active: 0,
            },
        );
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
        self.rearranged = true;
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
        self.max_group.remove(&pane);
        if self.maximized == Some(pane) {
            self.maximized = self.max_group.pop_first();
        }
        if let Some(d) = &mut self.desk {
            d.remove(pane);
        }
        if self.focus == pane {
            let front = self.desk.as_ref().and_then(|d| d.front());
            let first = || *self.panes.keys().next().expect("one pane left");
            self.focus = self.maximized.or(front).unwrap_or_else(first);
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
            self.cards = self.desk.is_some();
            self.rearranged = true;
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
        if self.desk_on() {
            let (dx, dy) = match edge {
                Edge::Left => (-1.0, 0.0),
                Edge::Right => (1.0, 0.0),
                Edge::Top => (0.0, -1.0),
                Edge::Bottom => (0.0, 1.0),
                Edge::Center => return false,
            };
            return self.desk_towards(area, dx, dy);
        }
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
                self.show_maximized(id);
                self.reveal(area, id);
                true
            }
            None => false,
        }
    }

    pub fn toggle_maximize(&mut self, pane: PaneId) {
        if self.panes.len() < 2 {
            self.set_maximized(None);
            return;
        }
        // A double click in the maximized group shows every pane again.
        let again = self.maximized.is_some() && self.shown().contains(&pane);
        self.set_maximized(if again { None } else { Some(pane) });
        self.unshelve(pane);
        self.rearranged = true;
    }

    /// Shows every pane again, if one was maximized (the tests; no key does it).
    #[cfg(test)]
    pub fn unmaximize(&mut self) {
        if self.maximized.take().is_some() {
            self.rearranged = true;
        }
        self.max_group.clear();
    }

    /// Closes tab `idx` of `pane`.
    pub fn close_tab(&mut self, pane: PaneId, idx: usize) {
        self.take_tab(pane, idx);
    }

    /// Removes every tab showing `tab` everywhere (the window went away).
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
    fn a_split_of_a_maximized_pane_shows_only_its_halves() {
        let mut ws = grid();
        ws.toggle_maximize(2);
        let new = ws.split(2, Edge::Right, 9);
        let (panes, divs) = ws.layout(AREA);
        let ids: Vec<PaneId> = panes.iter().map(|p| p.0).collect();
        assert_eq!(ids, vec![2, new], "the other panes stay hidden");
        assert_eq!(divs.len(), 1);
        // The divider drags the split it draws, found from the root.
        let before = ws.layout(AREA).0[0].1.width;
        ws.set_ratio(&divs[0].path.clone(), 0.3);
        assert!(ws.layout(AREA).0[0].1.width < before);
        // Closing the new pane leaves the maximized one alone again; a double click shows all.
        ws.close_tab(new, 0);
        assert_eq!(ws.layout(AREA).0.len(), 1);
        ws.toggle_maximize(2);
        assert_eq!(ws.layout(AREA).0.len(), 4);
    }

    #[test]
    fn a_split_that_would_make_a_pane_too_small_is_refused() {
        let ws = Workspace::new(Some(1));
        let narrow = Rect {
            width: 2.0 * MIN_PANE_W,
            ..AREA
        };
        assert!(ws.split_refusal(narrow, 1, Edge::Right).is_some());
        assert!(ws.split_refusal(AREA, 1, Edge::Right).is_none());
        let short = Rect {
            height: 2.0 * MIN_PANE_H,
            ..AREA
        };
        assert!(ws.split_refusal(short, 1, Edge::Bottom).is_some());
        assert!(ws.split_refusal(short, 1, Edge::Center).is_none());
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

    /// Five panes stacked, each needing at least 300: a workspace that scrolls in `AREA`.
    fn tall() -> Workspace {
        let mut ws = Workspace::new(Some(10));
        for t in 11..15 {
            let last = *ws.leaves().last().unwrap();
            ws.split(last, Edge::Bottom, t);
        }
        ws.row_min = Some(300.0);
        ws
    }

    #[test]
    fn a_workspace_with_a_least_row_height_scrolls_within_limits() {
        let mut ws = tall();
        // Five rows of 300 and four dividers.
        assert_eq!(ws.max_scroll(AREA), 1504.0 - AREA.height);
        assert!(ws.scroll_by(AREA, 100.0));
        assert_eq!(ws.layout(AREA).0[0].1.y, -100.0);
        assert!(ws.scroll_by(AREA, 1.0e9));
        assert_eq!(ws.scroll, ws.max_scroll(AREA));
        assert!(!ws.scroll_by(AREA, 1.0));
        assert!(ws.scroll_by(AREA, -1.0e9));
        assert_eq!(ws.scroll, 0.0);
        // Dividers move with the content and still turn a drag into a ratio.
        ws.scroll_by(AREA, 200.0);
        let d = ws.layout(AREA).1;
        let first = d.iter().find(|d| d.path.is_empty()).unwrap();
        let r = Workspace::ratio_for(
            first,
            Point {
                x: 0.0,
                y: first.line.y,
            },
        );
        assert!((r - first_ratio(&ws)).abs() < 0.01, "{r}");
        // Maximized, a pane fills the area and nothing scrolls.
        ws.toggle_maximize(1);
        assert_eq!(ws.max_scroll(AREA), 0.0);
        assert_eq!(ws.layout(AREA).0, vec![(1, AREA)]);
        // Without a least row height nothing scrolls.
        let mut flat = tall();
        flat.row_min = None;
        assert!(!flat.scroll_by(AREA, 50.0));
        // Fewer panes than fill the area: no scrolling either.
        let mut few = Workspace::new(Some(1));
        few.row_min = Some(300.0);
        assert_eq!(few.max_scroll(AREA), 0.0);
    }

    fn first_ratio(ws: &Workspace) -> f64 {
        match ws.root {
            Node::Split { ratio, .. } => ratio,
            Node::Leaf(_) => f64::NAN,
        }
    }

    #[test]
    fn focus_moved_by_keyboard_is_scrolled_into_view() {
        let mut ws = tall();
        ws.focus = ws.find(10).unwrap().0;
        for _ in 0..4 {
            assert!(ws.focus_towards(AREA, Edge::Bottom));
        }
        assert_eq!(ws.focused().tabs, vec![14]);
        let r = ws
            .layout(AREA)
            .0
            .into_iter()
            .find(|p| p.0 == ws.focus)
            .unwrap()
            .1;
        assert!(
            r.y >= AREA.y && r.y + r.height <= AREA.y + AREA.height + 0.5,
            "{r:?}"
        );
        let top = ws.find(10).unwrap().0;
        ws.reveal(AREA, top);
        assert_eq!(ws.scroll, 0.0);
    }

    #[test]
    fn only_changes_to_the_arrangement_count_as_rearranged() {
        let mut ws = grid();
        ws.rearranged = false;
        // Focus, tab choice, scrolling: not a rearrangement.
        ws.focus_towards(AREA, Edge::Right);
        ws.add_tab(1, 10);
        ws.open(13);
        ws.scroll_by(AREA, 10.0);
        assert!(!ws.rearranged);
        for change in [
            |w: &mut Workspace| w.set_ratio(&[], 0.3),
            |w: &mut Workspace| w.toggle_maximize(1),
            |w: &mut Workspace| {
                w.split(1, Edge::Right, 20);
            },
            |w: &mut Workspace| w.close_tab(1, 0),
            |w: &mut Workspace| w.add_tab(1, 21),
            |w: &mut Workspace| {
                w.move_tab(1, 0, 2, Edge::Center);
            },
            |w: &mut Workspace| w.open(22),
        ] {
            let mut w = grid();
            w.rearranged = false;
            change(&mut w);
            assert!(w.rearranged);
        }
        let mut w = grid();
        w.toggle_maximize(2);
        w.rearranged = false;
        w.unmaximize();
        assert!(w.rearranged);
        w.rearranged = false;
        w.unmaximize();
        assert!(!w.rearranged, "nothing was maximized");
    }
}
