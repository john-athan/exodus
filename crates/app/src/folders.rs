//! Folders are workspaces: each folder of the project has its own panes and tabs, and the work
//! area shows the folder picked in the tree. This file derives a folder's first arrangement
//! from where Origin left its windows: one pane per window, in their reading order. Pure: no drawing, no model, no file system. The rules in
//! words are in `docs/folders.md`; keep the two in step.

use crate::layout::TAB_H;
use crate::split::{DIVIDER, Dir, Node, Pane, PaneId, Workspace};
use exodus_opj::opju_placement::{PlacedKind, WindowPlacement, WindowState};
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

/// Up to this many windows fill the area as a grid; more get panes of a readable least size in
/// a workspace that scrolls.
pub const GRID_MAX: usize = 9;
/// The least width of a pane in a scrolling workspace, in points. A graph's page is fitted into
/// the pane less a margin of 28 on each side, so 372 leaves a page about 338 wide: an Origin
/// page of 6.5 inches shows at three quarters of its size, its 22-point tick labels at about
/// 16 points and 10-point legend text at about 7. Narrower, the labels stop reading.
pub const MIN_PANE_W: f64 = 372.0;
/// The least height of a pane in a scrolling workspace, in points: the 32 of the tab bar, the
/// margins, and a page of about 230 points, the height a 4:3 page of the width above takes
/// when the pane is the wider way round, so both limits bind about equally.
pub const MIN_PANE_H: f64 = 405.0;
/// The body shape the grid aims for, width over height: square-ish panes waste the least of a
/// landscape page fitted with margins, and make two windows sit side by side, four 2 x 2.
const TARGET_ASPECT: f64 = 1.0;
/// What one empty grid cell costs against the aspect, so nine windows make 3 x 3 rather than
/// 4 + 4 + 1.
const HOLE_COST: f64 = 0.15;
/// Two windows are in one row of the reading order when their top edges differ by less than
/// this share of the height of the row's first window.
pub const ROW_TOLERANCE: f64 = 0.5;

/// An axis-aligned box, corners `x0 <= x1`, `y0 <= y1`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bx {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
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

/// Windows (any key) with their boxes in reading order: rows by top edge, a window joining the
/// row whose first window's top is within [`ROW_TOLERANCE`] of that window's height, rows top
/// to bottom, each row left to right. Ties keep the given order.
fn reading_order<K: Copy>(items: &[(K, Bx)]) -> Vec<K> {
    let mut by_top: Vec<usize> = (0..items.len()).collect();
    by_top.sort_by(|&a, &b| items[a].1.y0.total_cmp(&items[b].1.y0).then(a.cmp(&b)));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in by_top {
        let b = items[i].1;
        let joins = rows.last().is_some_and(|r| {
            let first = items[r[0]].1;
            b.y0 - first.y0 < ROW_TOLERANCE * (first.y1 - first.y0)
        });
        if joins {
            rows.last_mut().expect("a row").push(i);
        } else {
            rows.push(vec![i]);
        }
    }
    rows.into_iter()
        .flat_map(|mut r| {
            r.sort_by(|&a, &b| items[a].1.x0.total_cmp(&items[b].1.x0).then(a.cmp(&b)));
            r
        })
        .map(|i| items[i].0)
        .collect()
}

/// A narrow phone still needs a useful thumbnail and a readable title.
fn minimum(n: usize, width: f64, height: f64) -> Option<(f64, f64)> {
    if n > GRID_MAX {
        Some((MIN_PANE_W, MIN_PANE_H))
    } else if n > 1 && (width < 760. || height < 390.) {
        Some((300., 298.))
    } else {
        None
    }
}

/// How `n` panes sit in an area of `width` by `height` points: the number of panes in each
/// row, top to bottom, every row full but the last. Up to [`GRID_MAX`] the rows fill the
/// height; past it a row is at least [`MIN_PANE_H`] high and a pane at least [`MIN_PANE_W`]
/// wide (one column if even that is too wide). The columns are the ones whose pane body (below
/// its tab bar) comes nearest to [`TARGET_ASPECT`], an empty cell costing [`HOLE_COST`]; of
/// equally good ones the one with more columns.
pub fn grid_rows(n: usize, width: f64, height: f64) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let (min_w, min_h) = minimum(n, width, height).unwrap_or_default();
    let mut best: Option<(f64, usize)> = None;
    for c in 1..=n {
        let r = n.div_ceil(c);
        let holes = r * c - n;
        // A shape with an empty row is the same as one with fewer rows.
        if holes >= c {
            continue;
        }
        let pane_w = (width - (c - 1) as f64 * DIVIDER) / c as f64;
        if c > 1 && pane_w < min_w {
            continue;
        }
        let mut pane_h = (height - (r - 1) as f64 * DIVIDER) / r as f64;
        pane_h = pane_h.max(min_h);
        let body_h = (pane_h - TAB_H).max(1.0);
        let aspect = pane_w.max(1.0) / body_h;
        let score = (aspect / TARGET_ASPECT).ln().abs() + HOLE_COST * holes as f64;
        if best.is_none_or(|(s, _)| score <= s + 1e-9) {
            best = Some((score, c));
        }
    }
    let c = best.map_or(1, |b| b.1);
    let mut rows = vec![c; n / c];
    if !n.is_multiple_of(c) {
        rows.push(n % c);
    }
    rows
}

/// `ids` side by side (`Dir::Row`) or stacked, each an equal share.
fn equal(dir: Dir, ids: &[Node]) -> Node {
    match ids {
        [] => Node::Leaf(1),
        [one] => one.clone(),
        [first, rest @ ..] => Node::Split {
            dir,
            ratio: 1.0 / ids.len() as f64,
            a: Box::new(first.clone()),
            b: Box::new(equal(dir, rest)),
        },
    }
}

pub(crate) fn grid_tree(ids: &[PaneId], width: f64, height: f64) -> Node {
    let mut rows = vec![];
    let mut k = 0;
    for c in grid_rows(ids.len(), width, height) {
        let row: Vec<_> = ids[k..k + c].iter().copied().map(Node::Leaf).collect();
        rows.push(equal(Dir::Row, &row));
        k += c;
    }
    equal(Dir::Column, &rows)
}

/// Adjust only the shape of an automatic overview. Keep the actual panes,
/// including replacement windows, extra tabs and selections in each pane.
pub fn reflow(ws: &mut Workspace, area: exodus_scene::Rect) {
    if !ws.cards || ws.panes.len() < 2 {
        return;
    }
    let ids = ws.leaves();
    let tree = grid_tree(&ids, area.width, area.height);
    let minimum = minimum(ids.len(), area.width, area.height).map(|p| p.1);
    if ws.root != tree || ws.row_min != minimum {
        ws.row_min = minimum;
        ws.root = tree;
        ws.reveal(area, ws.focus);
    }
}

/// The windows that get a pane, by index, in the order the panes are numbered: those with a
/// rectangle in reading order, then those without one. Minimized and hidden ones are left out.
pub(crate) fn order(members: &[Member]) -> Vec<usize> {
    let mut placed: Vec<(usize, Bx)> = Vec::new();
    let mut unplaced: Vec<usize> = Vec::new();
    for (i, m) in members.iter().enumerate() {
        match &m.placement {
            Some(p) if matches!(p.state, Shown::Hidden | Shown::Minimized) => {}
            p => match p.as_ref().and_then(tile_box) {
                Some(b) => placed.push((i, b)),
                None => unplaced.push(i),
            },
        }
    }
    let mut order = reading_order(&placed);
    order.extend(unplaced);
    order
}

/// The first arrangement of a folder: its windows as panes, from where Origin left them, in an
/// area of `width` by `height` points. `members` are the folder's windows in folder order.
///
/// - No window has a placement (the reader does not know them yet): the first graph opens
///   alone, else the first window, else an empty pane. The tree lists the rest.
/// - Hidden windows stay in the tree only.
/// - Every normal and maximized window gets a pane of its own, however much it overlaps
///   others. The panes follow the windows' reading order on Origin's canvas (rows by top edge,
///   then left to right, [`reading_order`]); windows without a placement or with an empty
///   rectangle come after, in folder order.
/// - Up to [`GRID_MAX`] panes fill the area as a balanced grid ([`grid_rows`]); past it the
///   panes keep a readable least size and the workspace scrolls ([`Workspace::row_min`]).
/// - Minimized windows become tabs of the last pane, behind its own window.
/// - The frontmost window has the focus; a scrolling workspace starts scrolled to show it. A
///   maximized window's pane fills the area alone.
pub fn arrange(members: &[Member], width: f64, height: f64) -> Workspace {
    if members.iter().all(|m| m.placement.is_none()) {
        let first = members.iter().find(|m| m.graph).or(members.first());
        return Workspace::new(first.map(|m| m.tab));
    }
    let z = |i: usize| members[i].placement.map_or(u32::MAX, |p| p.z);
    let frontmost = |v: &[usize]| v.iter().copied().min_by_key(|&i| (z(i), i));
    let minimized: Vec<usize> = (0..members.len())
        .filter(|&i| {
            members[i]
                .placement
                .is_some_and(|p| p.state == Shown::Minimized)
        })
        .collect();
    let tabs_of = |v: &[usize]| v.iter().map(|&i| members[i].tab).collect::<Vec<_>>();
    let order = order(members);
    if order.is_empty() {
        let mut ws = Workspace::new(None);
        if let Some(f) = frontmost(&minimized) {
            let p = ws.panes.get_mut(&ws.focus).expect("one pane");
            p.tabs = tabs_of(&minimized);
            p.active = minimized.iter().position(|&i| i == f).unwrap_or(0);
        }
        return ws;
    }

    // One pane per window, numbered in reading order from 1; the grid fills row by row.
    let n = order.len();
    let tree = grid_tree(&(1..=n as PaneId).collect::<Vec<_>>(), width, height);
    let mut panes = BTreeMap::new();
    for (k, &i) in order.iter().enumerate() {
        panes.insert(
            k as PaneId + 1,
            Pane {
                tabs: vec![members[i].tab],
                active: 0,
            },
        );
    }
    // Minimized windows: tabs of the last pane, behind the window it shows.
    if let Some(p) = panes.get_mut(&(n as PaneId)) {
        p.tabs.extend(tabs_of(&minimized));
    }
    let pane_of = |i: usize| order.iter().position(|&o| o == i).map(|k| k as PaneId + 1);
    let mut focus = frontmost(&order).and_then(pane_of).unwrap_or(1);
    let maxed: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&i| {
            members[i]
                .placement
                .is_some_and(|p| p.state == Shown::Maximized)
        })
        .collect();
    let mut maximized = None;
    if let Some(id) = frontmost(&maxed).and_then(pane_of) {
        focus = id;
        maximized = Some(id);
    }
    let mut ws =
        Workspace::restore(tree, panes, focus, maximized).unwrap_or_else(|| Workspace::new(None));
    if let Some((_, min_h)) = minimum(n, width, height) {
        ws.row_min = Some(min_h);
        // The focused pane in view, wherever the front window landed in the grid.
        let area = exodus_scene::Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        ws.reveal(area, ws.focus);
    }
    ws
}

/// A first arrangement made again for another area size (`fresh`), keeping what the user saw
/// in `old`: the focused window keeps the focus, and every pane shows the tab it showed before
/// where that tab is still in it. The scroll follows the focused pane.
pub fn refit(old: &Workspace, mut fresh: Workspace, width: f64, height: f64) -> Workspace {
    let shown: Vec<usize> = old.panes.values().filter_map(|p| p.current()).collect();
    for p in fresh.panes.values_mut() {
        if let Some(i) = p.tabs.iter().position(|t| shown.contains(t)) {
            p.active = i;
        }
    }
    if let Some((id, _)) = old.focused().current().and_then(|t| fresh.find(t)) {
        fresh.focus = id;
        if fresh.maximized.is_some() {
            fresh.maximized = Some(id);
        }
    }
    let area = exodus_scene::Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    fresh.scroll = 0.0;
    fresh.reveal(area, fresh.focus);
    fresh
}

/// Origin's stored placements as `arrange` takes them, by window id (two windows of one name
/// each keep their own). The file lists its windows from the back of Origin's stack to the front
/// (`docs/format/opju.md`, "Window placement"), so the last is z 0. Notes are a list of their
/// own with no place in the stack: they count as behind, the one modified last in front. A hidden window is hidden whatever
/// its state. A maximized window's rectangle is the one it returns to, as `Placement` wants.
pub fn from_origin(ps: &[WindowPlacement]) -> HashMap<exodus_model::WindowId, Placement> {
    let mut order: Vec<usize> = (0..ps.len()).collect();
    order.sort_by(|&a, &b| {
        let note = |i: usize| ps[i].kind == PlacedKind::Note;
        let date = |i: usize| match note(i) {
            true => ps[i].modified.unwrap_or(f64::NEG_INFINITY),
            false => 0.0,
        };
        (note(a).cmp(&note(b)))
            .then(date(b).total_cmp(&date(a)))
            .then(b.cmp(&a))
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
        out.entry(p.id).or_insert(placement);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::Rect;

    /// The work area of a 1440 x 900 window with tree and inspector.
    const AREA: Rect = Rect {
        x: 241.0,
        y: 40.0,
        width: 898.0,
        height: 834.0,
    };

    fn arr(m: &[Member]) -> Workspace {
        arrange(m, AREA.width, AREA.height)
    }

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

    fn unplaced(tab: usize) -> Member {
        Member {
            tab,
            graph: true,
            placement: None,
        }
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

    /// The window shown in each pane, in tree order.
    fn shown_tabs(ws: &Workspace) -> Vec<usize> {
        panes(ws).into_iter().map(|p| p.1).collect()
    }

    fn rects(ws: &Workspace) -> Vec<Rect> {
        ws.layout(AREA).0.into_iter().map(|p| p.1).collect()
    }

    /// A cascade as Origin makes it: `n` windows of 1376 x 562 pixels, each 32 down and right
    /// of the one before, the last made in front.
    fn cascade(n: usize) -> Vec<Member> {
        (0..n)
            .map(|k| {
                let o = 32.0 * k as f64;
                at(k, o, o, 1376.0, 562.0, (n - 1 - k) as u32)
            })
            .collect()
    }

    #[test]
    fn reading_order_is_rows_by_top_then_left_to_right() {
        let b = |x: f64, y: f64, w: f64, h: f64| Bx {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
        };
        // Tops a few pixels apart are one row; a window half its height lower starts the next.
        let items = [
            ('c', b(600.0, 5.0, 300.0, 400.0)),
            ('a', b(0.0, 0.0, 300.0, 400.0)),
            ('b', b(300.0, -8.0, 300.0, 400.0)),
            ('e', b(310.0, 420.0, 300.0, 400.0)),
            ('d', b(0.0, 410.0, 300.0, 400.0)),
            // The row starts with the highest top, b's -8. 198 below it, under half of b's 400:
            // still the first row.
            ('f', b(900.0, 190.0, 100.0, 100.0)),
            // 208 below: a row of its own, above d and e.
            ('g', b(950.0, 200.0, 100.0, 100.0)),
        ];
        assert_eq!(
            reading_order(&items),
            vec!['a', 'b', 'c', 'f', 'g', 'd', 'e']
        );
        // A cascade reads in the order it was cascaded, whatever the folder order.
        let casc: Vec<(usize, Bx)> = (0..6)
            .rev()
            .map(|k| (k, b(32.0 * k as f64, 32.0 * k as f64, 1376.0, 562.0)))
            .collect();
        assert_eq!(reading_order(&casc), vec![0, 1, 2, 3, 4, 5]);
        // Equal boxes keep the given order.
        let same = [(7, b(0.0, 0.0, 9.0, 9.0)), (3, b(0.0, 0.0, 9.0, 9.0))];
        assert_eq!(reading_order(&same), vec![7, 3]);
    }

    #[test]
    fn up_to_nine_windows_fill_the_area_as_a_balanced_grid() {
        let (w, h) = (AREA.width, AREA.height);
        let shapes: Vec<Vec<usize>> = (1..=9).map(|n| grid_rows(n, w, h)).collect();
        assert_eq!(
            shapes,
            vec![
                vec![1],
                vec![2],
                vec![2, 1],
                vec![2, 2],
                vec![3, 2],
                vec![3, 3],
                vec![3, 3, 1],
                vec![3, 3, 2],
                vec![3, 3, 3],
            ]
        );
        // The columns follow the area's shape: a tall area stacks two, a wide one rows up six.
        assert_eq!(grid_rows(2, 600.0, 1200.0), vec![1, 1]);
        assert_eq!(grid_rows(6, 1600.0, 500.0), vec![6]);
        assert_eq!(grid_rows(0, w, h), Vec::<usize>::new());
        // As panes: one per window, filling the area exactly, no scrolling.
        for n in 1..=9 {
            let ws = arr(&cascade(n));
            assert_eq!(ws.panes.len(), n);
            assert_eq!(ws.row_min, None);
            assert_eq!(ws.max_scroll(AREA), 0.0);
            let r = rects(&ws);
            let covered: f64 = r.iter().map(|q| q.width * q.height).sum();
            assert!(covered <= AREA.width * AREA.height, "{n}");
            assert!(covered > 0.98 * AREA.width * AREA.height, "{n}: {covered}");
            for q in &r {
                assert!(q.y >= AREA.y && q.y + q.height <= AREA.y + AREA.height + 0.5);
            }
        }
        // Panes of one row are equally wide, rows equally high.
        let r = rects(&arr(&cascade(9)));
        for q in &r {
            assert!((q.width - r[0].width).abs() <= 1.0, "{r:?}");
            assert!((q.height - r[0].height).abs() <= 1.0, "{r:?}");
        }
        // A last row with fewer panes shares out the whole width.
        let r = rects(&arr(&cascade(3)));
        assert!((r[2].width - AREA.width).abs() < 0.5, "{r:?}");
    }

    #[test]
    fn a_phone_reflows_the_overview_without_losing_tabs_or_manual_dividers() {
        let mut ws = arr(&cascade(7));
        ws.cards = true;
        ws.add_tab(2, 1234);
        let panes = ws.panes.clone();
        let phone = Rect {
            x: 0.,
            y: 64.,
            width: 390.,
            height: 780.,
        };
        reflow(&mut ws, phone);
        assert!(ws.max_scroll(phone) > 0.);
        assert_eq!(ws.panes, panes);
        assert_eq!(ws.focused().current(), Some(1234));
        for (_, r) in ws.layout(phone).0 {
            assert!(r.height >= 297. && r.width >= 389.);
        }
        reflow(&mut ws, AREA);
        assert_eq!(ws.max_scroll(AREA), 0.);
        assert_eq!(ws.panes, panes);
        ws.split(2, crate::split::Edge::Bottom, 1235);
        let manual = ws.clone();
        reflow(&mut ws, phone);
        assert_eq!(ws, manual);
    }

    #[test]
    fn overlapping_windows_each_get_a_pane_in_reading_order() {
        // The old rule made this cascade one pane of five tabs.
        let m = cascade(5);
        let ws = arr(&m);
        assert_eq!(
            panes(&ws),
            vec![
                (vec![0], 0),
                (vec![1], 1),
                (vec![2], 2),
                (vec![3], 3),
                (vec![4], 4)
            ]
        );
        // The last cascaded is in front, so it has the focus.
        assert_eq!(ws.focused().current(), Some(4));
        assert_eq!(ws.maximized, None);
        // Scattered windows of 600 to 1500 pixels, heavily overlapping, folder order shuffled:
        // two rows on Origin's canvas.
        let m = [
            at(10, 700.0, 40.0, 1500.0, 900.0, 3),
            at(11, 0.0, 600.0, 800.0, 600.0, 0),
            at(12, 20.0, 0.0, 1200.0, 700.0, 1),
            at(13, 500.0, 630.0, 600.0, 650.0, 2),
        ];
        let ws = arr(&m);
        assert_eq!(shown_tabs(&ws), vec![12, 10, 11, 13]);
        assert_eq!(ws.focused().current(), Some(11));
        let r = rects(&ws);
        assert!(r[0].y == r[1].y && r[0].x < r[1].x, "{r:?}");
        assert!(r[2].y > r[0].y, "{r:?}");
    }

    #[test]
    fn more_than_nine_windows_keep_a_readable_size_and_scroll() {
        let m = cascade(15);
        let ws = arr(&m);
        assert_eq!(ws.panes.len(), 15);
        assert_eq!(ws.row_min, Some(MIN_PANE_H));
        assert_eq!(
            grid_rows(15, AREA.width, AREA.height),
            vec![2, 2, 2, 2, 2, 2, 2, 1]
        );
        // Eight rows and seven dividers.
        assert_eq!(
            ws.max_scroll(AREA),
            8.0 * MIN_PANE_H + 7.0 * DIVIDER - AREA.height
        );
        let r = rects(&ws);
        for q in &r {
            assert!(
                q.width >= MIN_PANE_W && q.height >= MIN_PANE_H - 1.0,
                "{q:?}"
            );
        }
        assert_eq!(shown_tabs(&ws), (0..15).collect::<Vec<_>>());
        // The front window (the last cascaded) sits in the last row: the workspace starts there.
        assert_eq!(ws.focused().current(), Some(14));
        let f = ws
            .layout(AREA)
            .0
            .into_iter()
            .find(|p| p.0 == ws.focus)
            .unwrap()
            .1;
        assert!(
            f.y >= AREA.y && f.y + f.height <= AREA.y + AREA.height + 0.5,
            "{f:?}"
        );
        // Seen from the top, every pane keeps the least size.
        let mut ws = ws;
        ws.scroll = 0.0;
        // Scrolled to the end, the last pane's bottom is the area's bottom.
        assert!(ws.scroll_by(AREA, 1.0e6));
        let last = *rects(&ws).last().expect("panes");
        assert!(
            (last.y + last.height - (AREA.y + AREA.height)).abs() < 1.0,
            "{last:?}"
        );
        assert!(!ws.scroll_by(AREA, 10.0), "already at the end");
        // A wide area takes more columns, each still at least the least width.
        assert_eq!(grid_rows(15, 1800.0, 1000.0), vec![4, 4, 4, 3]);
        // Ten windows in a big area that holds their rows do not scroll.
        let ws = arrange(&cascade(10), 2400.0, 1400.0);
        let big = Rect {
            x: 0.0,
            y: 0.0,
            width: 2400.0,
            height: 1400.0,
        };
        assert_eq!(ws.max_scroll(big), 0.0);
        // An area narrower than the least width: one column.
        assert_eq!(grid_rows(12, 400.0, 800.0), vec![1; 12]);
    }

    #[test]
    fn minimized_windows_are_tabs_of_the_last_pane_and_hidden_ones_stay_in_the_tree() {
        let m = [
            at(0, 0.0, 0.0, 300.0, 400.0, 1),
            shown(at(1, 0.0, 0.0, 100.0, 30.0, 0), Shown::Minimized),
            at(2, 310.0, 0.0, 690.0, 400.0, 2),
            shown(at(3, 500.0, 0.0, 400.0, 300.0, 3), Shown::Hidden),
            shown(at(4, 0.0, 30.0, 100.0, 30.0, 4), Shown::Minimized),
        ];
        let ws = arr(&m);
        assert_eq!(panes(&ws), vec![(vec![0], 0), (vec![2, 1, 4], 2)]);
        // The minimized window was in front, but a minimized window is not on show.
        assert_eq!(ws.focused().current(), Some(0));
        // All minimized: one pane of tabs, the frontmost shown.
        let m = [
            shown(at(5, 0.0, 0.0, 100.0, 30.0, 2), Shown::Minimized),
            shown(at(6, 100.0, 0.0, 100.0, 30.0, 0), Shown::Minimized),
            shown(at(7, 200.0, 0.0, 100.0, 30.0, 1), Shown::Minimized),
        ];
        assert_eq!(panes(&arr(&m)), vec![(vec![5, 6, 7], 6)]);
        // All hidden: an empty pane.
        let ws = arr(&[shown(at(1, 0.0, 0.0, 9.0, 9.0, 0), Shown::Hidden)]);
        assert_eq!(panes(&ws), vec![(vec![], usize::MAX)]);
    }

    #[test]
    fn windows_without_a_rectangle_come_after_in_folder_order() {
        let m = [
            unplaced(9),
            at(0, 0.0, 0.0, 0.0, 0.0, 0),
            at(1, 400.0, 0.0, 300.0, 300.0, 2),
            at(2, f64::NAN, 0.0, 400.0, 300.0, 3),
            at(3, 0.0, 0.0, 300.0, 300.0, 1),
        ];
        let ws = arr(&m);
        assert_eq!(shown_tabs(&ws), vec![3, 1, 9, 0, 2]);
        // The empty rectangle was in front.
        assert_eq!(ws.focused().current(), Some(0));
    }

    #[test]
    fn the_frontmost_window_has_the_focus_and_a_maximized_one_fills_the_area() {
        let m = [
            at(1, 0.0, 0.0, 500.0, 400.0, 1),
            shown(at(2, 500.0, 0.0, 500.0, 400.0, 0), Shown::Maximized),
            at(3, 0.0, 400.0, 500.0, 400.0, 2),
        ];
        let ws = arr(&m);
        assert_eq!(shown_tabs(&ws), vec![1, 2, 3]);
        assert_eq!(ws.maximized, Some(2));
        assert_eq!(ws.focused().current(), Some(2));
        assert_eq!(ws.layout(AREA).0, vec![(2, AREA)]);
        // One maximized window alone: one pane, nothing to maximize over.
        let ws = arr(&[shown(at(4, 10.0, 10.0, 300.0, 200.0, 0), Shown::Maximized)]);
        assert_eq!(panes(&ws), vec![(vec![4], 4)]);
        assert_eq!(ws.maximized, None);
        // The front window in the middle of a grid.
        let m: Vec<Member> = (0..4)
            .map(|k| {
                at(
                    k,
                    500.0 * (k % 2) as f64,
                    400.0 * (k / 2) as f64,
                    490.0,
                    390.0,
                    (k + 2) as u32 % 4,
                )
            })
            .collect();
        assert_eq!(arr(&m).focused().current(), Some(2));
    }

    #[test]
    fn without_placements_the_first_graph_opens_alone() {
        let none = |tab, graph| Member {
            tab,
            graph,
            placement: None,
        };
        let ws = arr(&[none(3, false), none(4, true), none(5, true)]);
        assert_eq!(panes(&ws), vec![(vec![4], 4)]);
        let ws = arr(&[none(3, false), none(8, false)]);
        assert_eq!(panes(&ws), vec![(vec![3], 3)]);
        let ws = arr(&[]);
        assert_eq!(panes(&ws), vec![(vec![], usize::MAX)]);
    }

    #[test]
    fn the_same_placements_give_the_same_arrangement_in_any_unit() {
        let m = cascade(7);
        assert_eq!(arr(&m), arr(&m));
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
        assert_eq!(arr(&m), arr(&twips));
        assert!(!arr(&m).rearranged, "a first arrangement is not the user's");
    }

    #[test]
    fn a_first_arrangement_refits_to_a_new_size_keeping_focus_and_tabs() {
        // Seven windows and a minimized one, arranged first for the default size.
        let mut m = cascade(7);
        m.push(shown(at(20, 0.0, 0.0, 100.0, 30.0, 9), Shown::Minimized));
        let old = arrange(&m, 898.0, 834.0);
        assert_eq!(grid_rows(7, 898.0, 834.0), vec![3, 3, 1]);
        // The user looked: focus on the first pane, the minimized tab shown in the last.
        let mut old = old;
        old.focus = old.find(0).unwrap().0;
        let last = *old.leaves().last().unwrap();
        old.panes.get_mut(&last).unwrap().active = 1;
        assert!(!old.rearranged);
        // A wide window: one row more columns, the same windows and what was shown.
        let (w, h) = (2019.0, 1374.0);
        let new = refit(&old, arrange(&m, w, h), w, h);
        assert_ne!(new.root, old.root);
        assert_eq!(new.leaves().len(), 7);
        assert_eq!(new.focused().current(), Some(0));
        let shown_now: Vec<usize> = new.panes.values().filter_map(|p| p.current()).collect();
        assert!(shown_now.contains(&20), "{shown_now:?}");
        assert!(!new.rearranged);
        // Fifteen windows: the focused pane stays in view after the refit.
        let m = cascade(15);
        let mut old = arrange(&m, 898.0, 834.0);
        old.focus = old.find(1).unwrap().0;
        let new = refit(&old, arrange(&m, 600.0, 500.0), 600.0, 500.0);
        assert_eq!(new.focused().current(), Some(1));
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 500.0,
        };
        let f = new
            .layout(area)
            .0
            .into_iter()
            .find(|p| p.0 == new.focus)
            .unwrap()
            .1;
        assert!(f.y >= 0.0 && f.y + f.height <= 500.5, "{f:?}");
    }

    #[test]
    fn origin_placements_are_read_with_the_last_window_listed_in_front() {
        use exodus_opj::opju_placement::PixelRect;
        let id = |name: &str| {
            exodus_model::WindowId(match name {
                "Book1" => 1,
                "Graph1" => 2,
                "Graph2" => 3,
                _ => 4,
            })
        };
        let wp = |name: &str, state, hidden, modified| WindowPlacement {
            id: id(name),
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
        let m = |n: &str| m[&id(n)];
        assert_eq!(m("Book1").rect, (10.0, 20.0, 100.0, 50.0));
        assert_eq!(m("Book1").state, Shown::Normal);
        assert_eq!(m("Graph1").state, Shown::Minimized);
        assert_eq!(
            m("Graph2").state,
            Shown::Hidden,
            "hidden wins over maximized"
        );
        assert_eq!(m("Note").state, Shown::Maximized);
        let z = |n: &str| m(n).z;
        assert_eq!(
            (z("Note"), z("Graph2"), z("Graph1"), z("Book1")),
            (0, 1, 2, 3)
        );
        // Notes lie behind, whatever their date.
        let mut note = wp("Note", WindowState::Normal, false, Some(9.0));
        note.kind = PlacedKind::Note;
        let m = from_origin(&[wp("Book1", WindowState::Normal, false, Some(2.0)), note]);
        assert_eq!((m[&id("Book1")].z, m[&id("Note")].z), (0, 1));
    }
}
