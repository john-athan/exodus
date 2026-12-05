//! Folders are workspaces: each folder of the project has its own panes and tabs, and the work
//! area shows the folder picked in the tree. This file derives a folder's first arrangement
//! from where Origin left its windows. Pure: no drawing, no model, no file system. The rules in
//! words are in `docs/folders.md`; keep the two in step.

use crate::split::{Dir, MIN_RATIO, Node, Pane, PaneId, Workspace};
use ordinate_opj::opju_placement::{WindowPlacement, WindowState};
use std::collections::{BTreeMap, HashMap};

/// How Origin showed a window in its multiple-document area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Normal,
    Minimized,
    Maximized,
    Hidden,
}

/// Where Origin left one window: its rectangle in the multiple-document area, how it was shown
/// and its place in the stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Left, top, width, height in any one unit; y grows downwards. For a maximized window this
    /// is the rectangle it returns to.
    pub rect: (f64, f64, f64, f64),
    pub state: Shown,
    /// Stacking order: 0 is the front (the active window), larger is further back.
    pub z: u32,
}

/// One window of a folder, in folder order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Member {
    /// The tab it becomes (its tree row).
    pub tab: usize,
    pub graph: bool,
    /// Where Origin left it; `None` while the reader does not know.
    pub placement: Option<Placement>,
}

/// Two windows share a pane when they overlap by at least this share of the smaller one.
pub const SAME_PANE: f64 = 0.5;
/// At most this many panes; past it the smallest pane joins its nearest neighbour as tabs.
pub const MAX_PANES: usize = 6;

/// An axis-aligned box, corners `x0 <= x1`, `y0 <= y1`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bx {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Bx {
    fn area(&self) -> f64 {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }
    fn overlap(&self, o: &Bx) -> f64 {
        let w = (self.x1.min(o.x1) - self.x0.max(o.x0)).max(0.0);
        let h = (self.y1.min(o.y1) - self.y0.max(o.y0)).max(0.0);
        w * h
    }
    fn union(&self, o: &Bx) -> Bx {
        Bx {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    fn lo(&self, d: Dir) -> f64 {
        match d {
            Dir::Row => self.x0,
            Dir::Column => self.y0,
        }
    }
    fn hi(&self, d: Dir) -> f64 {
        match d {
            Dir::Row => self.x1,
            Dir::Column => self.y1,
        }
    }
    fn mid(&self, d: Dir) -> f64 {
        (self.lo(d) + self.hi(d)) / 2.0
    }
    fn distance(&self, o: &Bx) -> f64 {
        (self.mid(Dir::Row) - o.mid(Dir::Row)).hypot(self.mid(Dir::Column) - o.mid(Dir::Column))
    }
}

/// The box a window takes as a pane: shown normal or maximized, with a finite rectangle of
/// some area. Minimized windows and empty rectangles get none.
fn tile_box(p: &Placement) -> Option<Bx> {
    if !matches!(p.state, Shown::Normal | Shown::Maximized) {
        return None;
    }
    let (x, y, w, h) = p.rect;
    let b = Bx {
        x0: x,
        y0: y,
        x1: x + w,
        y1: y + h,
    };
    let ok = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0;
    ok.then_some(b)
}

/// Windows that become one pane: indices into the members, and the box around them.
#[derive(Clone, Debug)]
struct Group {
    members: Vec<usize>,
    b: Bx,
}

/// Splits `groups` into a tree by cutting where they separate best, recursively. Leaves are
/// numbered in tree order from 1; `order` receives the group of each leaf.
fn cut(groups: &[Group], mut idx: Vec<usize>, order: &mut Vec<usize>) -> Node {
    if idx.len() == 1 {
        order.push(idx[0]);
        return Node::Leaf(order.len() as PaneId);
    }
    // (score, dir, sorted indices, cut position, ratio)
    let mut best: Option<(f64, Dir, Vec<usize>, usize, f64)> = None;
    for dir in [Dir::Row, Dir::Column] {
        idx.sort_by(|&a, &b| {
            groups[a]
                .b
                .mid(dir)
                .total_cmp(&groups[b].b.mid(dir))
                .then(a.cmp(&b))
        });
        let lo = idx
            .iter()
            .map(|&i| groups[i].b.lo(dir))
            .fold(f64::INFINITY, f64::min);
        let hi = idx
            .iter()
            .map(|&i| groups[i].b.hi(dir))
            .fold(f64::NEG_INFINITY, f64::max);
        let ext = (hi - lo).max(f64::MIN_POSITIVE);
        for k in 1..idx.len() {
            let a_hi = idx[..k]
                .iter()
                .map(|&i| groups[i].b.hi(dir))
                .fold(f64::NEG_INFINITY, f64::max);
            let b_lo = idx[k..]
                .iter()
                .map(|&i| groups[i].b.lo(dir))
                .fold(f64::INFINITY, f64::min);
            // The gap between the two sides, negative where they overlap, as a share of the
            // whole: the cut that leaves the widest gap (or the least overlap) wins.
            let score = (b_lo - a_hi) / ext;
            let ratio = (((a_hi + b_lo) / 2.0 - lo) / ext).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            if best.as_ref().is_none_or(|b| score > b.0 + 1e-9) {
                best = Some((score, dir, idx.clone(), k, ratio));
            }
        }
    }
    let (_, dir, sorted, k, ratio) = best.expect("two or more groups give a cut");
    let a = cut(groups, sorted[..k].to_vec(), order);
    let b = cut(groups, sorted[k..].to_vec(), order);
    Node::Split {
        dir,
        ratio,
        a: Box::new(a),
        b: Box::new(b),
    }
}

/// The first arrangement of a folder: its windows as panes and tabs, from where Origin left
/// them. `members` are the folder's windows in folder order.
///
/// - No window has a placement (the reader does not know them yet): the first graph opens
///   alone, else the first window, else an empty pane. The tree lists the rest.
/// - Hidden windows, and windows without a placement, stay in the tree only.
/// - Normal and maximized windows tile by their rectangles. Two that overlap by half the
///   smaller one or more share a pane as tabs (cascades); the rest are cut apart where the gap
///   between them is widest, and each split keeps the share the rectangles had.
/// - Minimized windows and windows with an empty rectangle become tabs of the largest pane.
/// - In each pane the frontmost window is the tab shown; the frontmost window overall has the
///   focus. A maximized window is shown in its pane, and that pane alone fills the area.
pub fn arrange(members: &[Member]) -> Workspace {
    if members.iter().all(|m| m.placement.is_none()) {
        let first = members.iter().find(|m| m.graph).or(members.first());
        return Workspace::new(first.map(|m| m.tab));
    }
    let z = |i: usize| members[i].placement.map_or(u32::MAX, |p| p.z);
    let frontmost = |v: &[usize]| v.iter().copied().min_by_key(|&i| (z(i), i));
    let mut tiled: Vec<(usize, Bx)> = Vec::new();
    let mut aside: Vec<usize> = Vec::new();
    for (i, m) in members.iter().enumerate() {
        let Some(p) = m.placement else { continue };
        if p.state == Shown::Hidden {
            continue;
        }
        match tile_box(&p) {
            Some(b) => tiled.push((i, b)),
            None => aside.push(i),
        }
    }
    let tabs_of = |v: &[usize]| v.iter().map(|&i| members[i].tab).collect::<Vec<_>>();
    if tiled.is_empty() {
        let mut ws = Workspace::new(None);
        if let Some(f) = frontmost(&aside) {
            let p = ws.panes.get_mut(&ws.focus).expect("one pane");
            p.tabs = tabs_of(&aside);
            p.active = aside.iter().position(|&i| i == f).unwrap_or(0);
        }
        return ws;
    }

    // Windows that overlap heavily share a pane: union-find over the pairs.
    let n = tiled.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for a in 0..n {
        for b in a + 1..n {
            let (ba, bb) = (tiled[a].1, tiled[b].1);
            if ba.overlap(&bb) >= SAME_PANE * ba.area().min(bb.area()) {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra.max(rb)] = ra.min(rb);
            }
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut group_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (k, &(i, b)) in tiled.iter().enumerate() {
        let r = root(&mut parent, k);
        match group_of.get(&r) {
            Some(&g) => {
                groups[g].members.push(i);
                groups[g].b = groups[g].b.union(&b);
            }
            None => {
                group_of.insert(r, groups.len());
                groups.push(Group {
                    members: vec![i],
                    b,
                });
            }
        }
    }
    // Too many panes: the smallest joins the one it overlaps most, else the nearest.
    while groups.len() > MAX_PANES {
        let s = (0..groups.len())
            .min_by(|&a, &b| groups[a].b.area().total_cmp(&groups[b].b.area()))
            .expect("more than one group");
        let small = groups.remove(s);
        let t = (0..groups.len())
            .min_by(|&a, &b| {
                let (ga, gb) = (&groups[a].b, &groups[b].b);
                gb.overlap(&small.b)
                    .total_cmp(&ga.overlap(&small.b))
                    .then(ga.distance(&small.b).total_cmp(&gb.distance(&small.b)))
            })
            .expect("groups remain");
        let g = &mut groups[t];
        g.members.extend(small.members);
        g.members.sort_unstable();
        g.b = g.b.union(&small.b);
    }

    let mut order = Vec::new();
    let tree = cut(&groups, (0..groups.len()).collect(), &mut order);
    let mut panes = BTreeMap::new();
    for (k, &g) in order.iter().enumerate() {
        let m = &groups[g].members;
        let f = frontmost(m).expect("a group has members");
        panes.insert(
            k as PaneId + 1,
            Pane {
                tabs: tabs_of(m),
                active: m.iter().position(|&i| i == f).unwrap_or(0),
            },
        );
    }
    let pane_of = |i: usize| {
        order
            .iter()
            .position(|&g| groups[g].members.contains(&i))
            .map(|k| k as PaneId + 1)
    };
    // Minimized windows: tabs behind the largest pane's shown one.
    if !aside.is_empty() {
        let area = |k: usize| groups[order[k]].b.area();
        // The first of equally large panes.
        let largest = (0..order.len())
            .max_by(|&a, &b| area(a).total_cmp(&area(b)).then(b.cmp(&a)))
            .map_or(1, |k| k as PaneId + 1);
        if let Some(p) = panes.get_mut(&largest) {
            p.tabs.extend(tabs_of(&aside));
        }
    }
    let tiled_ids: Vec<usize> = tiled.iter().map(|t| t.0).collect();
    let mut focus = frontmost(&tiled_ids).and_then(pane_of).unwrap_or(1);
    let maxed: Vec<usize> = tiled_ids
        .iter()
        .copied()
        .filter(|&i| {
            members[i]
                .placement
                .is_some_and(|p| p.state == Shown::Maximized)
        })
        .collect();
    let mut maximized = None;
    if let Some(m) = frontmost(&maxed)
        && let Some(id) = pane_of(m)
    {
        if let Some(p) = panes.get_mut(&id) {
            p.active = p
                .tabs
                .iter()
                .position(|&t| t == members[m].tab)
                .unwrap_or(0);
        }
        focus = id;
        maximized = Some(id);
    }
    Workspace::restore(tree, panes, focus, maximized).unwrap_or_else(|| Workspace::new(None))
}

/// Origin's stored placements as `arrange` takes them, by window name. Origin keeps no
/// stacking order, so the window modified last counts as the front (z 0), then the next, ties in
/// file order; one without a date counts as furthest back. A hidden window is hidden whatever
/// its state. A maximized window's rectangle is the one it returns to, as `Placement` wants.
pub fn from_origin(ps: &[WindowPlacement]) -> HashMap<String, Placement> {
    let mut order: Vec<usize> = (0..ps.len()).collect();
    order.sort_by(|&a, &b| {
        let m = |i: usize| ps[i].modified.unwrap_or(f64::NEG_INFINITY);
        m(b).total_cmp(&m(a)).then(a.cmp(&b))
    });
    let mut out = HashMap::new();
    for (z, &i) in order.iter().enumerate() {
        let p = &ps[i];
        let r = p.rect;
        let state = match (p.hidden, p.state) {
            (true, _) => Shown::Hidden,
            (false, WindowState::Normal) => Shown::Normal,
            (false, WindowState::Minimized) => Shown::Minimized,
            (false, WindowState::Maximized) => Shown::Maximized,
        };
        let placement = Placement {
            rect: (
                f64::from(r.left),
                f64::from(r.top),
                f64::from(r.right) - f64::from(r.left),
                f64::from(r.bottom) - f64::from(r.top),
            ),
            state,
            z: z as u32,
        };
        // The first of two windows of one name wins.
        out.entry(p.name.clone()).or_insert(placement);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ordinate_scene::Rect;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1001.0,
        height: 801.0,
    };

    fn at(tab: usize, x: f64, y: f64, w: f64, h: f64, z: u32) -> Member {
        Member {
            tab,
            graph: true,
            placement: Some(Placement {
                rect: (x, y, w, h),
                state: Shown::Normal,
                z,
            }),
        }
    }

    fn shown(mut m: Member, s: Shown) -> Member {
        if let Some(p) = &mut m.placement {
            p.state = s;
        }
        m
    }

    /// Panes in tree order: their tabs and the one shown.
    fn panes(ws: &Workspace) -> Vec<(Vec<usize>, usize)> {
        ws.leaves()
            .iter()
            .map(|id| {
                let p = &ws.panes[id];
                (p.tabs.clone(), p.current().unwrap_or(usize::MAX))
            })
            .collect()
    }

    fn rects(ws: &Workspace) -> Vec<Rect> {
        ws.layout(AREA).0.into_iter().map(|p| p.1).collect()
    }

    /// Every window not hidden and with a placement is in exactly one pane.
    fn each_once(ws: &Workspace, members: &[Member]) {
        let mut all: Vec<usize> = ws.panes.values().flat_map(|p| p.tabs.clone()).collect();
        all.sort_unstable();
        let mut want: Vec<usize> = members
            .iter()
            .filter(|m| m.placement.is_some_and(|p| p.state != Shown::Hidden))
            .map(|m| m.tab)
            .collect();
        want.sort_unstable();
        assert_eq!(all, want);
    }

    #[test]
    fn one_maximized_window_is_one_pane() {
        let m = [shown(at(4, 10.0, 10.0, 300.0, 200.0, 0), Shown::Maximized)];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![4], 4)]);
        assert_eq!(ws.maximized, None, "one pane fills the area anyway");
    }

    #[test]
    fn a_maximized_window_among_others_is_shown_alone_and_the_tiling_kept() {
        let m = [
            at(1, 0.0, 0.0, 500.0, 400.0, 1),
            shown(at(2, 500.0, 0.0, 500.0, 400.0, 0), Shown::Maximized),
        ];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![1], 1), (vec![2], 2)]);
        assert_eq!(ws.maximized, Some(2));
        assert_eq!(ws.focus, 2);
        assert_eq!(ws.layout(AREA).0, vec![(2, AREA)]);
        each_once(&ws, &m);
    }

    #[test]
    fn two_windows_side_by_side_are_two_panes_in_a_row() {
        let m = [
            at(7, 0.0, 0.0, 600.0, 400.0, 1),
            at(3, 610.0, 0.0, 400.0, 400.0, 0),
        ];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![7], 7), (vec![3], 3)]);
        let Node::Split { dir, ratio, .. } = ws.root else {
            panic!("a split")
        };
        assert_eq!(dir, Dir::Row);
        // The cut sits in the middle of the gap: 605 of 1010.
        assert!((ratio - 605.0 / 1010.0).abs() < 1e-12, "{ratio}");
        // The right window is in front, so its pane has the focus.
        assert_eq!(ws.focused().current(), Some(3));
        let r = rects(&ws);
        assert!(
            r[0].width > r[1].width,
            "the wider window gets the wider pane"
        );
    }

    #[test]
    fn stacked_windows_are_a_column() {
        let m = [
            at(1, 0.0, 300.0, 500.0, 300.0, 0),
            at(2, 0.0, 0.0, 500.0, 290.0, 1),
        ];
        let ws = arrange(&m);
        // Top first, whatever the folder order.
        assert_eq!(panes(&ws), vec![(vec![2], 2), (vec![1], 1)]);
        assert!(matches!(
            ws.root,
            Node::Split {
                dir: Dir::Column,
                ..
            }
        ));
    }

    #[test]
    fn a_two_by_two_grid_stays_a_grid() {
        // Slight overlaps and offsets, as hand-placed windows have.
        let m = [
            at(0, 0.0, 0.0, 505.0, 402.0, 3),
            at(1, 500.0, 2.0, 500.0, 400.0, 2),
            at(2, 3.0, 400.0, 498.0, 400.0, 1),
            at(3, 500.0, 398.0, 500.0, 402.0, 0),
        ];
        let ws = arrange(&m);
        assert_eq!(ws.panes.len(), 4);
        // A row of two columns: left column 0 over 2, right column 1 over 3.
        assert_eq!(
            panes(&ws).iter().map(|p| p.1).collect::<Vec<_>>(),
            vec![0, 2, 1, 3]
        );
        let r = rects(&ws);
        for q in &r {
            assert!((q.width - 500.0).abs() < 5.0 && (q.height - 400.0).abs() < 5.0);
        }
        assert_eq!(ws.focused().current(), Some(3));
        each_once(&ws, &m);
    }

    #[test]
    fn cascaded_windows_become_tabs_of_one_pane() {
        let m: Vec<Member> = (0..5)
            .map(|k| {
                let o = 30.0 * k as f64;
                at(10 + k, o, o, 600.0, 450.0, (4 - k) as u32)
            })
            .collect();
        let ws = arrange(&m);
        // Folder order, the frontmost (last cascaded) shown.
        assert_eq!(panes(&ws), vec![(vec![10, 11, 12, 13, 14], 14)]);
        assert_eq!(ws.maximized, None);
    }

    #[test]
    fn a_dominant_window_keeps_most_of_the_area() {
        let m = [
            at(0, 0.0, 0.0, 800.0, 600.0, 3),
            at(1, 810.0, 0.0, 190.0, 195.0, 0),
            at(2, 810.0, 200.0, 190.0, 195.0, 1),
            at(3, 810.0, 400.0, 190.0, 200.0, 2),
            // A small window floating on the big one: a tab behind it, unless in front.
            at(4, 100.0, 100.0, 200.0, 150.0, 4),
        ];
        let ws = arrange(&m);
        assert_eq!(
            panes(&ws),
            vec![(vec![0, 4], 0), (vec![1], 1), (vec![2], 2), (vec![3], 3)]
        );
        let r = rects(&ws);
        assert!(r[0].width > 3.5 * r[1].width, "{:?}", r);
        assert!((r[0].height - AREA.height).abs() < 1.0);
        // The three small ones stack in about equal thirds.
        assert!((r[1].height - r[3].height).abs() < 20.0, "{:?}", r);
        each_once(&ws, &m);
    }

    #[test]
    fn a_tiny_window_beside_a_big_one_still_gets_a_usable_pane() {
        let m = [
            at(0, 0.0, 0.0, 1000.0, 600.0, 0),
            at(1, 1000.0, 0.0, 20.0, 20.0, 1),
        ];
        let ws = arrange(&m);
        let Node::Split { ratio, .. } = ws.root else {
            panic!("a split")
        };
        assert!(ratio <= 1.0 - MIN_RATIO + 1e-12);
    }

    #[test]
    fn all_minimized_windows_are_tabs_of_one_pane() {
        let m = [
            shown(at(5, 0.0, 0.0, 100.0, 30.0, 2), Shown::Minimized),
            shown(at(6, 100.0, 0.0, 100.0, 30.0, 0), Shown::Minimized),
            shown(at(7, 200.0, 0.0, 100.0, 30.0, 1), Shown::Minimized),
        ];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![5, 6, 7], 6)]);
    }

    #[test]
    fn minimized_windows_join_the_largest_pane_behind_its_tab() {
        let m = [
            at(0, 0.0, 0.0, 300.0, 400.0, 1),
            at(1, 310.0, 0.0, 690.0, 400.0, 2),
            shown(at(2, 0.0, 0.0, 100.0, 30.0, 0), Shown::Minimized),
        ];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![0], 0), (vec![1, 2], 1)]);
        // The minimized window was in front, but a minimized window is not on show.
        assert_eq!(ws.focused().current(), Some(0));
    }

    #[test]
    fn empty_rectangles_are_tabs_not_panes() {
        let m = [
            at(0, 0.0, 0.0, 0.0, 0.0, 0),
            at(1, 50.0, 50.0, 400.0, 0.0, 1),
            at(2, f64::NAN, 0.0, 400.0, 300.0, 2),
        ];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![0, 1, 2], 0)]);
        // With one real window they line up behind it.
        let mut m2 = m.to_vec();
        m2.push(at(3, 0.0, 0.0, 400.0, 300.0, 3));
        let ws = arrange(&m2);
        assert_eq!(panes(&ws), vec![(vec![3, 0, 1, 2], 3)]);
    }

    #[test]
    fn hidden_windows_stay_in_the_tree_only() {
        let m = [
            at(0, 0.0, 0.0, 400.0, 300.0, 1),
            shown(at(1, 500.0, 0.0, 400.0, 300.0, 0), Shown::Hidden),
            Member {
                tab: 2,
                graph: true,
                placement: None,
            },
        ];
        let ws = arrange(&m);
        assert_eq!(panes(&ws), vec![(vec![0], 0)]);
        // All hidden: an empty pane.
        let ws = arrange(&[shown(at(1, 0.0, 0.0, 9.0, 9.0, 0), Shown::Hidden)]);
        assert_eq!(panes(&ws), vec![(vec![], usize::MAX)]);
    }

    #[test]
    fn without_placements_the_first_graph_opens_alone() {
        let none = |tab, graph| Member {
            tab,
            graph,
            placement: None,
        };
        let ws = arrange(&[none(3, false), none(4, true), none(5, true)]);
        assert_eq!(panes(&ws), vec![(vec![4], 4)]);
        let ws = arrange(&[none(3, false), none(8, false)]);
        assert_eq!(panes(&ws), vec![(vec![3], 3)]);
        let ws = arrange(&[]);
        assert_eq!(panes(&ws), vec![(vec![], usize::MAX)]);
    }

    #[test]
    fn many_windows_are_capped_at_six_panes_none_lost() {
        let m: Vec<Member> = (0..10)
            .map(|k| at(k, 110.0 * k as f64, 0.0, 100.0 + k as f64, 300.0, k as u32))
            .collect();
        let ws = arrange(&m);
        assert_eq!(ws.panes.len(), MAX_PANES);
        each_once(&ws, &m);
        // The cut keeps folder order left to right.
        let firsts: Vec<usize> = panes(&ws).iter().map(|p| p.0[0]).collect();
        let mut sorted = firsts.clone();
        sorted.sort_unstable();
        assert_eq!(firsts, sorted);
    }

    #[test]
    fn the_same_placements_give_the_same_arrangement() {
        let m = [
            at(0, 0.0, 0.0, 505.0, 402.0, 3),
            at(1, 500.0, 2.0, 500.0, 400.0, 2),
            at(2, 3.0, 400.0, 498.0, 400.0, 1),
        ];
        assert_eq!(arrange(&m), arrange(&m));
        // Units do not matter: the same windows in twips arrange alike.
        let twips: Vec<Member> = m
            .iter()
            .map(|x| {
                let mut x = *x;
                if let Some(p) = &mut x.placement {
                    let (a, b, c, d) = p.rect;
                    p.rect = (a * 15.0, b * 15.0, c * 15.0, d * 15.0);
                }
                x
            })
            .collect();
        assert_eq!(rects(&arrange(&m)), rects(&arrange(&twips)));
    }

    #[test]
    fn origin_placements_are_read_with_the_latest_window_in_front() {
        use ordinate_opj::opju_placement::{PixelRect, PlacedKind};
        let wp = |name: &str, state, hidden, modified| WindowPlacement {
            name: name.into(),
            kind: PlacedKind::Window,
            folder: Vec::new(),
            rect: PixelRect {
                left: 10,
                top: 20,
                right: 110,
                bottom: 70,
            },
            state,
            hidden,
            title: Default::default(),
            created: None,
            modified,
        };
        let m = from_origin(&[
            wp("Book1", WindowState::Normal, false, Some(2.0)),
            wp("Graph1", WindowState::Minimized, false, Some(3.0)),
            wp("Graph2", WindowState::Maximized, true, Some(5.0)),
            wp("Note", WindowState::Maximized, false, None),
        ]);
        assert_eq!(m["Book1"].rect, (10.0, 20.0, 100.0, 50.0));
        assert_eq!(m["Book1"].state, Shown::Normal);
        assert_eq!(m["Graph1"].state, Shown::Minimized);
        assert_eq!(
            m["Graph2"].state,
            Shown::Hidden,
            "hidden wins over maximized"
        );
        assert_eq!(m["Note"].state, Shown::Maximized);
        let z = |n: &str| m[n].z;
        assert_eq!(
            (z("Graph2"), z("Graph1"), z("Book1"), z("Note")),
            (0, 1, 2, 3)
        );
    }
}
