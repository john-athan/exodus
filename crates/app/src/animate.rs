//! The window's animations: one [`Timeline`] per kind of thing that moves or fades, and the
//! rules for when each starts. Pure: times are passed in, nothing here draws or reads a clock.
//! The viewer (`animview.rs`) starts transitions from its handlers and reads the shown values
//! while drawing; `docs/motion.md` has the table of curves and durations.
//!
//! Every timeline holds only what is still running, so at rest each `shown` is `None` and the
//! window draws its targets: the panes as the workspace lays them out, the axes as the project
//! has them. Nothing here is state the app could lose.

use crate::edit::{AxisId, End};
use crate::figure::Hit;
use crate::motion::{Curve, FAST, NORMAL, Opacity, SLOW, Timeline};
use crate::overlay::Look;
use crate::split::PaneId;
use exodus_scene::Rect;
use std::collections::{BTreeSet, HashMap};

pub use crate::motion::{AxisRange, Warp};

/// How long an undo highlight stays at full strength before it fades.
pub const HOLD: f64 = 0.4;
/// The longest a graph may take to lay out for one frame of an axis glide, in milliseconds.
/// A frame at 120 Hz has 8.3 ms; past this the glide would drop frames, so the range jumps.
pub const GLIDE_BUDGET_MS: f64 = 6.0;

pub const PANEL_CURVE: Curve = Curve::EaseOut { duration: 0.190 };
pub const ROW_CURVE: Curve = Curve::EaseOut { duration: 0.185 };

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slide {
    Sidebar,
    Source,
    Plot,
    View,
}

pub const PANE_CURVE: Curve = Curve::Spring { settle: NORMAL };
pub const TAB_CURVE: Curve = Curve::Spring { settle: FAST };
pub const AXIS_CURVE: Curve = Curve::EaseOut { duration: SLOW };
pub const FOLDER_CURVE: Curve = Curve::Linear { duration: FAST };
pub const MARK_CURVE: Curve = Curve::EaseOut { duration: SLOW };
pub const HOVER_IN: Curve = Curve::Linear { duration: FAST };
pub const HOVER_OUT: Curve = Curve::Linear { duration: NORMAL };
pub const SELECT_CURVE: Curve = Curve::EaseOut { duration: FAST };

/// A sheet, menu or panel that fades in and out, or the inspector's tab crossfade.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Overlay {
    Export,
    Import,
    Save,
    Strip,
    Menu,
    Warnings,
    Results,
    Flash,
    /// The bar over a book whose source file changed.
    Source,
    /// The old inspector content fading out over the new one after a tab switch.
    Inspector,
}

/// A sheet opens: the backdrop dims and the sheet fades in and slides down.
pub const SHEET_IN: Curve = Curve::EaseOut { duration: 0.18 };
/// And closes: the reverse, a little quicker.
pub const SHEET_OUT: Curve = Curve::EaseIn { duration: 0.14 };
/// A context menu pops in.
pub const MENU_IN: Curve = Curve::EaseOut { duration: 0.10 };
/// A dismissed context menu fades out (a chosen one is gone at once).
pub const MENU_OUT: Curve = Curve::Linear { duration: 0.08 };
/// The warnings panel and the search results panel.
pub const PANEL_IN: Curve = Curve::EaseOut { duration: 0.15 };
pub const PANEL_OUT: Curve = Curve::Linear { duration: 0.15 };
/// A status message.
pub const FLASH_IN: Curve = Curve::Linear { duration: FAST };
pub const FLASH_OUT: Curve = Curve::Linear { duration: NORMAL };
/// The inspector's Style and Fit tabs.
pub const TAB_FADE: Curve = Curve::Linear { duration: FAST };

impl Overlay {
    /// The curves it opens and closes with.
    pub fn curves(self) -> (Curve, Curve) {
        match self {
            Overlay::Export | Overlay::Import | Overlay::Save | Overlay::Strip => {
                (SHEET_IN, SHEET_OUT)
            }
            Overlay::Menu => (MENU_IN, MENU_OUT),
            Overlay::Warnings | Overlay::Results => (PANEL_IN, PANEL_OUT),
            Overlay::Flash => (FLASH_IN, FLASH_OUT),
            Overlay::Source => (PANEL_IN, PANEL_OUT),
            Overlay::Inspector => (TAB_FADE, TAB_FADE),
        }
    }
}

/// The last frame of an overlay, kept to fade out after the model closed it.
#[derive(Clone, Debug)]
pub struct Ghost {
    pub items: Vec<exodus_scene::Item>,
    pub look: Look,
}

/// Something an undo or redo changed, tinted for a moment so the eye finds it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    Axis(AxisId),
    /// The fitted curve whose values live in this workbook.
    Curve(String),
    /// Rows `from..to` of column `col` of a worksheet (tree row of the book, sheet index); a
    /// whole column when `to` is `usize::MAX`.
    Cells {
        book: usize,
        sheet: usize,
        col: usize,
        from: usize,
        to: usize,
    },
}

/// A thing under the pointer whose hover look fades in and out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoverKey {
    Tree(usize),
    Tab(PaneId, usize),
    Badge(PaneId),
    Row(PaneId, bool, usize),
    Handle(PaneId, End),
    Figure(PaneId, Hit),
}

/// How an event moves the panes: with the hand (no animation), as a step to animate, or a
/// window resize (which animates only a re-arrangement of the folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneMove {
    Instant,
    Animate,
}

/// The center items of the folder shown before a switch, drawn fading out over the new one.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub items: Vec<exodus_scene::Item>,
    /// Ranges of `items` in the document's fonts.
    pub doc: Vec<std::ops::Range<usize>>,
    pub clip: Rect,
}

#[derive(Debug, Default)]
pub struct Motion {
    /// Nothing animates: offscreen renders and exports show targets only.
    pub off: bool,
    /// A fixed time instead of the display clock (offscreen renders of a moment of a
    /// transition, tests).
    pub fixed: Option<f64>,
    /// Whether the window has drawn a frame: nothing animates into the first one.
    pub drawn: bool,
    pub panes: Timeline<PaneId, Rect>,
    /// Panes that closed, collapsing into the pane that takes their place. Drawn blank.
    pub leaving: Timeline<PaneId, Rect>,
    /// Whether a leaving pane's ground is a panel (worksheets) rather than the backdrop.
    pub leaving_panel: HashMap<PaneId, bool>,
    /// The inspector's width as shown.
    pub inspector: Timeline<(), f64>,
    pub slides: Timeline<Slide, f64>,
    /// Tab offsets within their strip, by pane and tree row.
    pub tabs: Timeline<(PaneId, usize), f64>,
    /// Each tab's offset as last drawn, so a change can start from it.
    pub tab_at: HashMap<(PaneId, usize), f64>,
    pub axes: Timeline<AxisId, AxisRange>,
    /// The fading out of the folder shown before a switch.
    pub folder: Timeline<(), Opacity>,
    pub old_folder: Option<Snapshot>,
    pub marks: Timeline<Mark, Opacity>,
    pub hover: Timeline<HoverKey, Opacity>,
    pub select: Timeline<(), Opacity>,
    /// Sheets, menus and panels opening (to 1) and closing (to 0).
    pub overlays: Timeline<Overlay, Opacity>,
    /// Which overlays the model has open, as of the last event.
    pub open: BTreeSet<Overlay>,
    /// The last frame drawn of each overlay that can fade out.
    pub ghosts: HashMap<Overlay, Ghost>,
    /// The status message as of the last event, and the one that is fading out.
    pub flash_now: Option<String>,
    pub flash_gone: Option<String>,
    /// Graphs (tree rows) whose frame took longer than the budget: their ranges jump.
    pub heavy: HashMap<usize, f64>,
    /// The budget of one frame of a glide, in milliseconds; [`GLIDE_BUDGET_MS`] when `None`.
    pub budget_ms: Option<f64>,
}

impl Motion {
    pub fn set_reduce_motion(&mut self, on: bool) {
        self.panes.set_reduce_motion(on);
        self.leaving.set_reduce_motion(on);
        self.inspector.set_reduce_motion(on);
        self.slides.set_reduce_motion(on);
        self.tabs.set_reduce_motion(on);
        self.axes.set_reduce_motion(on);
        self.folder.set_reduce_motion(on);
        self.marks.set_reduce_motion(on);
        self.hover.set_reduce_motion(on);
        self.select.set_reduce_motion(on);
        self.overlays.set_reduce_motion(on);
    }

    /// Whether anything is still on its way: the window keeps its clock running while true.
    pub fn animating(&self) -> bool {
        !self.off
            && !(self.panes.is_idle()
                && self.leaving.is_idle()
                && self.inspector.is_idle()
                && self.slides.is_idle()
                && self.tabs.is_idle()
                && self.axes.is_idle()
                && self.folder.is_idle()
                && self.marks.is_idle()
                && self.hover.is_idle()
                && self.select.is_idle()
                && self.overlays.is_idle())
    }

    /// Advances every timeline to `now`; true when the frame looks different (something moves,
    /// or something just arrived and must be drawn at its target).
    pub fn tick(&mut self, now: f64) -> bool {
        let before = self.running();
        self.panes.tick(now);
        self.leaving.tick(now);
        self.inspector.tick(now);
        self.slides.tick(now);
        self.tabs.tick(now);
        self.axes.tick(now);
        self.folder.tick(now);
        self.marks.tick(now);
        self.hover.tick(now);
        self.select.tick(now);
        self.overlays.tick(now);
        let (open, overlays) = (&self.open, &self.overlays);
        self.ghosts.retain(|o, _| {
            *o == Overlay::Inspector || open.contains(o) || overlays.shown(o).is_some()
        });
        if overlays.shown(&Overlay::Flash).is_none() {
            self.flash_gone = None;
        }
        if self.folder.is_idle() {
            self.old_folder = None;
        }
        self.leaving_panel
            .retain(|id, _| self.leaving.shown(id).is_some());
        self.moving() || self.running() != before
    }

    /// How many animations run or wait: a change means one arrived (or started).
    fn running(&self) -> usize {
        self.panes.keys().count()
            + self.leaving.keys().count()
            + self.inspector.keys().count()
            + self.slides.keys().count()
            + self.tabs.keys().count()
            + self.axes.keys().count()
            + self.folder.keys().count()
            + self.marks.keys().count()
            + self.hover.keys().count()
            + self.select.keys().count()
            + self.overlays.keys().count()
    }

    fn moving(&self) -> bool {
        self.panes.moving()
            || self.leaving.moving()
            || self.inspector.moving()
            || self.slides.moving()
            || self.tabs.moving()
            || self.axes.moving()
            || self.folder.moving()
            || self.marks.moving()
            || self.hover.moving()
            || self.select.moving()
            || self.overlays.moving()
    }

    /// Every animation at its end at once (a folder switch, a drag that takes over).
    pub fn finish_panes(&mut self) {
        self.panes.finish_all();
        self.leaving.finish_all();
        self.leaving_panel.clear();
        self.inspector.finish_all();
        self.slides.finish_all();
    }

    /// The panes go from where they were shown to where the workspace now lays them out.
    /// `before` are the targets before the step; panes it did not have grow from the edge they
    /// share with the pane they came out of, and panes that went collapse into the pane that
    /// took their space.
    pub fn move_panes(
        &mut self,
        before: &[(PaneId, Rect)],
        after: &[(PaneId, Rect)],
        how: PaneMove,
        panel: &dyn Fn(PaneId) -> bool,
        now: f64,
    ) {
        if self.off {
            return;
        }
        if before == after {
            return;
        }
        if how == PaneMove::Instant {
            self.finish_panes();
            return;
        }
        // Keep a moving panel edge and the workspace sharing that edge together.
        let bounds = |panes: &[(PaneId, Rect)]| {
            panes
                .iter()
                .fold((f64::INFINITY, 0.0_f64), |(l, r), (_, p)| {
                    (l.min(p.x), r.max(p.x + p.width))
                })
        };
        let curve = if before.len() == after.len() && bounds(before) != bounds(after) {
            PANEL_CURVE
        } else {
            PANE_CURVE
        };
        let shown_before: Vec<(PaneId, Rect)> = before
            .iter()
            .map(|&(id, r)| (id, self.panes.shown_or(&id, r)))
            .collect();
        for &(id, target) in after {
            self.leaving.finish(&id);
            match shown_before.iter().find(|(b, _)| *b == id) {
                Some(&(_, shown)) => self.panes.go(id, shown, target, now, curve),
                None => {
                    let from = container(&shown_before, target).and_then(|o| collapse(target, o));
                    if let Some(from) = from {
                        self.panes.go(id, from, target, now, PANE_CURVE);
                    }
                }
            }
        }
        for &(id, shown) in &shown_before {
            if after.iter().any(|(a, _)| *a == id) {
                continue;
            }
            self.panes.finish(&id);
            if let Some(to) = container(after, shown).and_then(|c| collapse(shown, c)) {
                self.leaving.go(id, shown, to, now, PANE_CURVE);
                self.leaving_panel.insert(id, panel(id));
            }
        }
    }

    /// The same on a desk, where windows overlap and share no edges: each goes from where it
    /// was shown to where it lies now, one that is new grows into its place, and one that was
    /// minimized shrinks into its chip on the shelf (`chips`).
    pub fn move_windows(
        &mut self,
        before: &[(PaneId, Rect)],
        after: &[(PaneId, Rect)],
        how: PaneMove,
        chips: &[(PaneId, Rect)],
        panel: &dyn Fn(PaneId) -> bool,
        now: f64,
    ) {
        if self.off || before == after {
            return;
        }
        if how == PaneMove::Instant {
            self.finish_panes();
            return;
        }
        let find = |v: &[(PaneId, Rect)], id| v.iter().find(|p| p.0 == id).map(|p| p.1);
        for &(id, target) in after {
            let leaving = self.leaving.shown(&id);
            self.leaving.finish(&id);
            let from = match find(before, id) {
                Some(r) => self.panes.shown_or(&id, r),
                None => leaving.unwrap_or_else(|| {
                    crate::paint::inset(target, target.width.min(target.height) * 0.04)
                }),
            };
            self.panes.go(id, from, target, now, PANE_CURVE);
        }
        for &(id, r) in before {
            if find(after, id).is_some() {
                continue;
            }
            let shown = self.panes.shown_or(&id, r);
            self.panes.finish(&id);
            if let Some(chip) = find(chips, id) {
                self.leaving.go(id, shown, chip, now, PANE_CURVE);
                self.leaving_panel.insert(id, panel(id));
            }
        }
    }

    /// The inspector's width heads for `target` from where it is shown.
    pub fn move_inspector(&mut self, before: f64, target: f64, how: PaneMove, now: f64) {
        if self.off || before == target {
            return;
        }
        if how == PaneMove::Instant {
            self.inspector.finish_all();
            return;
        }
        let shown = self.inspector.shown_or(&(), before);
        self.inspector.go((), shown, target, now, PANEL_CURVE);
    }

    /// The inspector's width to draw: its target at rest.
    pub fn inspector_width(&self, target: f64) -> f64 {
        self.inspector.shown_or(&(), target)
    }

    /// The offset to draw tab `key` at, given where its strip puts it now. A tab whose offset
    /// changed since the last frame slides there from where it was drawn; a new tab is placed
    /// at once.
    pub fn tab_offset(&mut self, key: (PaneId, usize), target: f64, now: f64) -> f64 {
        if self.off {
            return target;
        }
        if let Some(&last) = self.tab_at.get(&key)
            && last != target
        {
            let shown = self.tabs.shown_or(&key, last);
            self.tabs.go(key, shown, target, now, TAB_CURVE);
        }
        self.tab_at.insert(key, target);
        self.tabs.shown_or(&key, target)
    }

    /// Forgets tab offsets that were not drawn this frame (tabs closed, panes gone).
    pub fn keep_tabs(&mut self, drawn: &[(PaneId, usize)]) {
        self.tab_at.retain(|k, _| drawn.contains(k));
        let gone: Vec<(PaneId, usize)> = self
            .tabs
            .keys()
            .filter(|k| !drawn.contains(k))
            .copied()
            .collect();
        for k in gone {
            self.tabs.finish(&k);
        }
    }

    /// An axis range glides from where it is shown to `to`; a change that cannot glide (a
    /// change of scale, a bound a log axis cannot show) is shown at once.
    pub fn glide(&mut self, id: AxisId, from: AxisRange, to: AxisRange, now: f64) {
        if self.off || self.heavy.contains_key(&id.graph) {
            self.axes.finish(&id);
            return;
        }
        let shown = self.axes.shown_or(&id, from);
        self.axes.go(id, shown, to, now, AXIS_CURVE);
    }

    /// The range axis `id` is drawn with now, when it is on its way.
    pub fn axis_shown(&self, id: &AxisId) -> Option<AxisRange> {
        self.axes.shown(id)
    }

    /// Whether any axis of graph `graph` is on its way.
    pub fn graph_gliding(&self, graph: usize) -> bool {
        self.axes.keys().any(|k| k.graph == graph)
    }

    /// Graph `graph` took `ms` to lay out: over the budget its glides end now and the next
    /// ones jump, until a layout of it comes in under the budget again (the first layout of a
    /// window can be slow for reasons of its own, such as fonts loading).
    pub fn frame_cost(&mut self, graph: usize, ms: f64) {
        if ms <= self.budget_ms.unwrap_or(GLIDE_BUDGET_MS) {
            self.heavy.remove(&graph);
            return;
        }
        self.heavy.insert(graph, ms);
        let ids: Vec<AxisId> = self
            .axes
            .keys()
            .filter(|k| k.graph == graph)
            .copied()
            .collect();
        for id in ids {
            self.axes.finish(&id);
        }
    }

    /// The folder shown so far fades out over the one now shown.
    pub fn cross_fade(&mut self, old: Snapshot, now: f64) {
        if self.off {
            return;
        }
        self.finish_panes();
        self.tabs.finish_all();
        self.tab_at.clear();
        self.axes.finish_all();
        self.folder.finish_all();
        self.old_folder = Some(old);
        self.folder
            .go((), Opacity(1.0), Opacity(0.0), now, FOLDER_CURVE);
    }

    /// How strongly the old folder still shows, with its items, or `None` at rest.
    pub fn old_folder(&self) -> Option<(&Snapshot, f64)> {
        let o = self.folder.shown(&())?;
        Some((self.old_folder.as_ref()?, o.0))
    }

    /// What an undo or redo changed: shown at once, held, then faded. A new step replaces the
    /// marks of the last one.
    pub fn mark(&mut self, marks: Vec<Mark>, now: f64) {
        if self.off {
            return;
        }
        self.marks.finish_all();
        for m in marks {
            self.marks
                .go(m, Opacity(1.0), Opacity(0.0), now + HOLD, MARK_CURVE);
        }
    }

    /// How strongly `m` is tinted now: 0 when it is not marked.
    #[cfg(test)]
    pub fn mark_amount(&self, m: &Mark) -> f64 {
        self.marks.shown(m).map_or(0.0, |o| o.0)
    }

    /// The marks with any strength left.
    pub fn marks(&self) -> impl Iterator<Item = (&Mark, f64)> {
        self.marks
            .keys()
            .filter_map(|m| Some((m, self.marks.shown(m)?.0)))
    }

    /// The pointer left `old` (if any) and is over `new` (if any).
    pub fn hover(&mut self, old: Option<HoverKey>, new: Option<HoverKey>, now: f64) {
        if self.off || old == new {
            return;
        }
        if let Some(k) = old {
            let shown = self.hover.shown_or(&k, Opacity(1.0));
            self.hover.go(k, shown, Opacity(0.0), now, HOVER_OUT);
        }
        if let Some(k) = new {
            let shown = self.hover.shown_or(&k, Opacity(0.0));
            self.hover.go(k, shown, Opacity(1.0), now, HOVER_IN);
        }
    }

    /// How much of the hover look `key` shows; `current` says whether the pointer is over it.
    pub fn hover_amount(&self, key: HoverKey, current: bool) -> f64 {
        match self.hover.shown(&key) {
            Some(o) => o.0,
            None if current => 1.0,
            None => 0.0,
        }
    }

    /// Hover looks still fading, with their strength.
    pub fn hovers(&self) -> impl Iterator<Item = (HoverKey, f64)> + '_ {
        self.hover
            .keys()
            .filter_map(|k| Some((*k, self.hover.shown(k)?.0)))
    }

    /// `o` opens or closes (as the model has it now). A closing overlay fades out from where it
    /// is; with `instant` it is gone at once (a menu item chosen).
    pub fn overlay(&mut self, o: Overlay, open: bool, instant: bool, now: f64) {
        if open {
            self.open.insert(o);
        } else {
            self.open.remove(&o);
        }
        if self.off {
            return;
        }
        let (curve_in, curve_out) = o.curves();
        if open {
            let shown = self.overlays.shown_or(&o, Opacity(0.0));
            self.overlays.go(o, shown, Opacity(1.0), now, curve_in);
        } else if instant {
            self.overlays.finish(&o);
        } else {
            let shown = self.overlays.shown_or(&o, Opacity(1.0));
            self.overlays.go(o, shown, Opacity(0.0), now, curve_out);
        }
    }

    /// How much of `o` shows while it is on its way, or `None` at rest.
    pub fn overlay_amount(&self, o: Overlay) -> Option<f64> {
        self.overlays.shown(&o).map(|a| a.0)
    }

    /// The old inspector content fades out over the new, after a tab switch.
    pub fn crossfade_inspector(&mut self, now: f64) {
        if self.off || !self.ghosts.contains_key(&Overlay::Inspector) {
            return;
        }
        self.overlays.finish(&Overlay::Inspector);
        self.overlays.go(
            Overlay::Inspector,
            Opacity(1.0),
            Opacity(0.0),
            now,
            TAB_FADE,
        );
    }

    /// A selection made with the pointer appears.
    pub fn select(&mut self, now: f64) {
        if self.off {
            return;
        }
        self.select.finish_all();
        self.select
            .go((), Opacity(0.0), Opacity(1.0), now, SELECT_CURVE);
    }

    /// How much of the selection's look shows: all of it at rest.
    pub fn select_amount(&self) -> f64 {
        self.select.shown(&()).map_or(1.0, |o| o.0)
    }
}

/// The rectangle among `rects` that holds the centre of `r`.
fn container(rects: &[(PaneId, Rect)], r: Rect) -> Option<Rect> {
    let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    rects
        .iter()
        .map(|&(_, o)| o)
        .find(|o| cx >= o.x && cx <= o.x + o.width && cy >= o.y && cy <= o.y + o.height)
}

/// `inner` collapsed to nothing at the edge it shares with `outer` (and only that edge): where
/// a new pane grows from, or where a closing one goes. `None` when it shares no single edge.
pub fn collapse(inner: Rect, outer: Rect) -> Option<Rect> {
    let near = |a: f64, b: f64| (a - b).abs() <= 1.5;
    let (ir, ib) = (inner.x + inner.width, inner.y + inner.height);
    let (or, ob) = (outer.x + outer.width, outer.y + outer.height);
    let left = near(inner.x, outer.x);
    let right = near(ir, or);
    let top = near(inner.y, outer.y);
    let bottom = near(ib, ob);
    match (left, right, top, bottom) {
        (false, true, _, _) => Some(Rect {
            x: ir,
            width: 0.0,
            ..inner
        }),
        (true, false, _, _) => Some(Rect {
            width: 0.0,
            ..inner
        }),
        (true, true, false, true) => Some(Rect {
            y: ib,
            height: 0.0,
            ..inner
        }),
        (true, true, true, false) => Some(Rect {
            height: 0.0,
            ..inner
        }),
        _ => None,
    }
}

/// The space an axis of `scale` moves in, or `None` for a scale whose ranges do not glide.
pub fn warp_of(scale: exodus_model::Scale) -> Option<Warp> {
    use exodus_model::Scale;
    match scale {
        Scale::Linear => Some(Warp::Linear),
        Scale::Log10 | Scale::Ln | Scale::Log2 => Some(Warp::Log),
        Scale::Reciprocal => Some(Warp::Reciprocal),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::AxisKind;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    fn run_to_rest(m: &mut Motion, mut t: f64) -> (f64, usize) {
        let mut frames = 0;
        while m.animating() {
            t += 1.0 / 120.0;
            m.tick(t);
            frames += 1;
            assert!(frames < 400, "never came to rest");
        }
        (t, frames)
    }

    #[test]
    fn at_rest_nothing_animates() {
        let mut m = Motion::default();
        assert!(!m.animating());
        assert!(!m.tick(1.0));
        assert_eq!(m.select_amount(), 1.0);
        assert_eq!(m.inspector_width(260.0), 260.0);
        // A step that changes nothing starts nothing.
        let r = [(1, rect(0.0, 0.0, 100.0, 100.0))];
        m.move_panes(&r, &r, PaneMove::Animate, &|_| false, 1.0);
        assert!(!m.animating());
    }

    #[test]
    fn a_split_grows_the_new_pane_from_its_edge_and_settles_exactly() {
        let mut m = Motion::default();
        let full = rect(0.0, 0.0, 801.0, 600.0);
        let left = rect(0.0, 0.0, 400.0, 600.0);
        let right = rect(401.0, 0.0, 400.0, 600.0);
        m.move_panes(
            &[(1, full)],
            &[(1, left), (2, right)],
            PaneMove::Animate,
            &|_| false,
            10.0,
        );
        assert!(m.animating());
        // On the step's own frame the panes are where they were; the new one is a sliver at
        // the right edge.
        m.tick(10.0);
        assert_eq!(m.panes.shown(&1), Some(full));
        assert_eq!(
            m.panes.shown(&2).map(|r| (r.x, r.width)),
            Some((801.0, 0.0))
        );
        m.tick(10.08);
        let mid = m.panes.shown(&1).expect("moving");
        assert!(mid.width < 801.0 && mid.width > 400.0, "{mid:?}");
        let (_, frames) = run_to_rest(&mut m, 10.08);
        assert!(frames <= 12, "{frames}");
        assert_eq!(m.panes.shown_or(&1, left), left);
        assert_eq!(m.panes.shown_or(&2, right), right);
    }

    #[test]
    fn a_closed_pane_collapses_into_its_sibling() {
        let mut m = Motion::default();
        let full = rect(0.0, 0.0, 801.0, 600.0);
        let top = rect(0.0, 0.0, 801.0, 300.0);
        let bottom = rect(0.0, 301.0, 801.0, 299.0);
        m.move_panes(
            &[(1, top), (2, bottom)],
            &[(1, full)],
            PaneMove::Animate,
            &|id| id == 2,
            0.0,
        );
        assert_eq!(m.leaving.shown(&2), Some(bottom));
        assert_eq!(m.leaving_panel.get(&2), Some(&true));
        m.tick(0.05);
        let going = m.leaving.shown(&2).expect("collapsing");
        assert!(going.height < 299.0 && going.y > 301.0);
        run_to_rest(&mut m, 0.05);
        assert!(m.leaving_panel.is_empty());
        assert_eq!(m.panes.shown(&1), None);
    }

    #[test]
    fn moves_with_the_hand_are_not_animated_and_end_what_runs() {
        let mut m = Motion::default();
        let a = [(1, rect(0.0, 0.0, 400.0, 600.0))];
        let b = [(1, rect(0.0, 0.0, 300.0, 600.0))];
        m.move_panes(&a, &b, PaneMove::Animate, &|_| false, 0.0);
        assert!(m.animating());
        let c = [(1, rect(0.0, 0.0, 280.0, 600.0))];
        m.move_panes(&b, &c, PaneMove::Instant, &|_| false, 0.02);
        assert!(!m.animating());
        assert_eq!(m.panes.shown(&1), None);
    }

    #[test]
    fn a_second_step_bends_the_first_without_a_jump() {
        let mut m = Motion::default();
        let a = [(1, rect(0.0, 0.0, 800.0, 600.0))];
        let b = [(1, rect(0.0, 0.0, 400.0, 600.0))];
        let c = [(1, rect(0.0, 0.0, 600.0, 600.0))];
        m.move_panes(&a, &b, PaneMove::Animate, &|_| false, 0.0);
        m.tick(0.05);
        let here = m.panes.shown(&1).expect("moving");
        m.move_panes(&b, &c, PaneMove::Animate, &|_| false, 0.05);
        assert_eq!(m.panes.shown(&1), Some(here));
        run_to_rest(&mut m, 0.05);
        assert_eq!(m.panes.shown_or(&1, c[0].1), c[0].1);
    }

    fn x_axis() -> AxisId {
        AxisId {
            graph: 3,
            layer: 0,
            kind: AxisKind::X,
        }
    }

    fn lin(from: f64, to: f64) -> AxisRange {
        AxisRange {
            from,
            to,
            warp: Warp::Linear,
        }
    }

    #[test]
    fn an_axis_glides_from_before_to_after_and_rests_on_the_exact_range() {
        let mut m = Motion::default();
        let to = lin(0.1 + 0.2, 7.0 / 3.0);
        m.glide(x_axis(), lin(0.0, 10.0), to, 1.0);
        m.tick(1.0);
        assert_eq!(m.axis_shown(&x_axis()), Some(lin(0.0, 10.0)));
        m.tick(1.1);
        let mid = m.axis_shown(&x_axis()).expect("gliding");
        assert!(mid.to < 10.0 && mid.to > to.to);
        // Ease-out: past half way at half time.
        assert!(mid.to < (10.0 + to.to) / 2.0);
        let (t, frames) = run_to_rest(&mut m, 1.1);
        assert!(t >= 1.2 && frames <= 13);
        assert_eq!(m.axis_shown(&x_axis()), None);
        assert!(!m.graph_gliding(3));
    }

    #[test]
    fn a_new_zoom_mid_glide_retargets_from_the_shown_range() {
        let mut m = Motion::default();
        m.glide(x_axis(), lin(0.0, 10.0), lin(0.0, 5.0), 0.0);
        m.tick(0.06);
        let here = m.axis_shown(&x_axis()).expect("gliding");
        // The command's own before is the old target; the glide continues from the screen.
        m.glide(x_axis(), lin(0.0, 5.0), lin(0.0, 2.0), 0.06);
        assert_eq!(m.axis_shown(&x_axis()), Some(here));
        m.tick(0.07);
        assert!(m.axis_shown(&x_axis()).expect("gliding").to < here.to);
        run_to_rest(&mut m, 0.07);
        assert_eq!(m.axis_shown(&x_axis()), None);
    }

    #[test]
    fn a_heavy_graph_jumps() {
        let mut m = Motion::default();
        m.glide(x_axis(), lin(0.0, 10.0), lin(0.0, 5.0), 0.0);
        m.frame_cost(3, 2.0);
        assert!(m.graph_gliding(3));
        m.frame_cost(3, 9.5);
        assert!(!m.graph_gliding(3));
        m.glide(x_axis(), lin(0.0, 5.0), lin(0.0, 1.0), 0.1);
        assert!(!m.animating());
    }

    #[test]
    fn a_change_of_scale_is_shown_at_once() {
        let mut m = Motion::default();
        let log = AxisRange {
            from: 1.0,
            to: 100.0,
            warp: Warp::Log,
        };
        m.glide(x_axis(), lin(1.0, 100.0), log, 0.0);
        assert!(!m.animating());
    }

    #[test]
    fn undo_marks_show_hold_and_fade() {
        let mut m = Motion::default();
        let mk = Mark::Axis(x_axis());
        m.mark(vec![mk.clone()], 2.0);
        m.tick(2.0);
        assert_eq!(m.mark_amount(&mk), 1.0);
        // Held: still full, and nothing to redraw.
        assert!(!m.tick(2.0 + HOLD - 0.01));
        assert_eq!(m.mark_amount(&mk), 1.0);
        assert!(m.animating());
        // Fading.
        assert!(m.tick(2.0 + HOLD + 0.1));
        let mid = m.mark_amount(&mk);
        assert!(mid > 0.0 && mid < 0.5, "{mid}");
        // Gone exactly at hold plus fade, and the last frame is drawn without it.
        assert!(m.tick(2.0 + HOLD + 0.2));
        assert_eq!(m.mark_amount(&mk), 0.0);
        assert!(!m.animating());
    }

    #[test]
    fn a_new_undo_restarts_the_hold() {
        let mut m = Motion::default();
        let mk = Mark::Curve("Fit1".into());
        m.mark(vec![mk.clone()], 0.0);
        m.tick(0.5);
        assert!(m.mark_amount(&mk) < 1.0);
        m.mark(vec![mk.clone()], 0.5);
        m.tick(0.6);
        assert_eq!(m.mark_amount(&mk), 1.0);
    }

    #[test]
    fn reduce_motion_moves_at_once_and_fades_briefly() {
        let mut m = Motion::default();
        m.set_reduce_motion(true);
        let a = [(1, rect(0.0, 0.0, 800.0, 600.0))];
        let b = [(1, rect(0.0, 0.0, 400.0, 600.0))];
        m.move_panes(&a, &b, PaneMove::Animate, &|_| false, 0.0);
        m.glide(x_axis(), lin(0.0, 10.0), lin(0.0, 5.0), 0.0);
        m.move_inspector(0.0, 260.0, PaneMove::Animate, 0.0);
        assert!(!m.animating());
        // Fades still run, as a 100 ms dissolve.
        m.hover(None, Some(HoverKey::Tree(4)), 0.0);
        m.tick(0.05);
        assert!((m.hover_amount(HoverKey::Tree(4), true) - 0.5).abs() < 1e-9);
        m.tick(0.1);
        assert!(!m.animating());
        // The undo mark still holds, then dissolves in 100 ms.
        let mk = Mark::Axis(x_axis());
        m.mark(vec![mk.clone()], 1.0);
        m.tick(1.0 + HOLD + 0.05);
        assert!((m.mark_amount(&mk) - 0.5).abs() < 1e-9);
        m.tick(1.0 + HOLD + 0.1);
        assert!(!m.animating());
        // Turning it on mid-way ends movements at once.
        let mut n = Motion::default();
        n.move_panes(&a, &b, PaneMove::Animate, &|_| false, 0.0);
        n.tick(0.03);
        n.set_reduce_motion(true);
        assert!(!n.animating());
    }

    #[test]
    fn hover_fades_in_fast_and_out_slower() {
        let mut m = Motion::default();
        let a = HoverKey::Tab(1, 0);
        let b = HoverKey::Tab(1, 1);
        m.hover(None, Some(a), 0.0);
        m.tick(0.06);
        assert!((m.hover_amount(a, true) - 0.5).abs() < 1e-9);
        m.tick(0.12);
        assert_eq!(m.hover_amount(a, true), 1.0);
        assert!(!m.animating());
        m.hover(Some(a), Some(b), 0.2);
        m.tick(0.28);
        assert!((m.hover_amount(a, false) - 0.5).abs() < 1e-9);
        assert!((m.hover_amount(b, true) - 2.0 / 3.0).abs() < 1e-9);
        m.tick(0.36);
        assert_eq!(m.hover_amount(a, false), 0.0);
        assert_eq!(m.hover_amount(b, true), 1.0);
        assert!(!m.animating());
        // Back before it faded out: it turns round from where it is.
        m.hover(Some(b), Some(a), 0.4);
        m.tick(0.44);
        m.hover(Some(a), Some(b), 0.44);
        let b_now = m.hover_amount(b, true);
        assert!(b_now > 0.0 && b_now < 1.0);
    }

    #[test]
    fn a_selection_appears_with_an_ease_out() {
        let mut m = Motion::default();
        m.select(0.0);
        m.tick(0.0);
        assert_eq!(m.select_amount(), 0.0);
        m.tick(0.06);
        let mid = m.select_amount();
        assert!(mid > 0.5 && mid < 1.0, "{mid}");
        m.tick(0.12);
        assert_eq!(m.select_amount(), 1.0);
        assert!(!m.animating());
    }

    #[test]
    fn tabs_make_room_and_new_tabs_appear_in_place() {
        let mut m = Motion::default();
        assert_eq!(m.tab_offset((1, 7), 100.0, 0.0), 100.0);
        // The tab before it was lifted out: it slides left.
        assert_eq!(m.tab_offset((1, 7), 0.0, 0.0), 100.0);
        m.tick(0.06);
        let mid = m.tab_offset((1, 7), 0.0, 0.06);
        assert!(mid > 0.0 && mid < 100.0);
        m.tick(0.12);
        assert_eq!(m.tab_offset((1, 7), 0.0, 0.12), 0.0);
        assert!(!m.animating());
        m.keep_tabs(&[]);
        assert!(m.tab_at.is_empty());
    }

    #[test]
    fn a_folder_cross_fade_runs_once_then_lets_the_snapshot_go() {
        let mut m = Motion::default();
        m.cross_fade(
            Snapshot {
                items: Vec::new(),
                doc: Vec::new(),
                clip: rect(0.0, 0.0, 1.0, 1.0),
            },
            0.0,
        );
        m.tick(0.06);
        let (_, o) = m.old_folder().expect("fading");
        assert!((o - 0.5).abs() < 1e-9);
        m.tick(0.12);
        assert!(m.old_folder().is_none());
        assert!(m.old_folder.is_none());
        assert!(!m.animating());
    }

    #[test]
    fn a_sheet_fades_in_and_out_and_rests() {
        let mut m = Motion::default();
        m.overlay(Overlay::Export, true, false, 1.0);
        m.tick(1.09);
        let a = m.overlay_amount(Overlay::Export).unwrap();
        assert!(a > 0.0 && a < 1.0, "{a}");
        assert!(m.animating());
        m.tick(1.19);
        assert_eq!(m.overlay_amount(Overlay::Export), None);
        assert!(!m.animating());
        // Closing runs 140 ms, slow first (ease-in): less than half gone at the midpoint.
        m.overlay(Overlay::Export, false, false, 2.0);
        m.tick(2.07);
        let a = m.overlay_amount(Overlay::Export).unwrap();
        assert!(a > 0.5 && a < 1.0, "{a}");
        m.tick(2.15);
        assert_eq!(m.overlay_amount(Overlay::Export), None);
        assert!(!m.animating());
    }

    #[test]
    fn a_chosen_menu_item_closes_the_menu_at_once() {
        let mut m = Motion::default();
        m.overlay(Overlay::Menu, true, false, 0.0);
        m.tick(0.2);
        m.overlay(Overlay::Menu, false, true, 0.3);
        assert_eq!(m.overlay_amount(Overlay::Menu), None);
        assert!(!m.animating());
        // Dismissed, it fades for 80 ms.
        m.overlay(Overlay::Menu, true, false, 1.0);
        m.tick(1.2);
        m.overlay(Overlay::Menu, false, false, 1.3);
        m.tick(1.34);
        assert!(m.overlay_amount(Overlay::Menu).is_some());
        m.tick(1.39);
        assert_eq!(m.overlay_amount(Overlay::Menu), None);
    }

    #[test]
    fn a_reopened_sheet_turns_around_from_where_it_is() {
        let mut m = Motion::default();
        m.overlay(Overlay::Save, true, false, 0.0);
        m.tick(0.05);
        m.overlay(Overlay::Save, false, false, 0.05);
        let a = m.overlay_amount(Overlay::Save).unwrap();
        m.overlay(Overlay::Save, true, false, 0.06);
        m.tick(0.061);
        let b = m.overlay_amount(Overlay::Save).unwrap();
        assert!((a - b).abs() < 0.05, "{a} {b}");
    }

    #[test]
    fn reduce_motion_dissolves_a_sheet_in_100_ms() {
        let mut m = Motion::default();
        m.set_reduce_motion(true);
        m.overlay(Overlay::Export, true, false, 0.0);
        m.tick(0.05);
        let a = m.overlay_amount(Overlay::Export).unwrap();
        assert!((a - 0.5).abs() < 1e-9, "{a}");
        m.tick(0.11);
        assert_eq!(m.overlay_amount(Overlay::Export), None);
    }

    #[test]
    fn a_ghost_goes_when_its_overlay_is_gone() {
        let mut m = Motion::default();
        let g = Ghost {
            items: Vec::new(),
            look: Look::Sheet,
        };
        m.ghosts.insert(Overlay::Export, g.clone());
        m.ghosts.insert(Overlay::Inspector, g);
        m.tick(1.0);
        assert!(!m.ghosts.contains_key(&Overlay::Export));
        assert!(m.ghosts.contains_key(&Overlay::Inspector));
    }

    #[test]
    fn switched_off_nothing_starts() {
        let mut m = Motion {
            off: true,
            ..Motion::default()
        };
        m.glide(x_axis(), lin(0.0, 10.0), lin(0.0, 5.0), 0.0);
        m.mark(vec![Mark::Axis(x_axis())], 0.0);
        m.hover(None, Some(HoverKey::Tree(1)), 0.0);
        m.select(0.0);
        m.cross_fade(
            Snapshot {
                items: Vec::new(),
                doc: Vec::new(),
                clip: rect(0.0, 0.0, 1.0, 1.0),
            },
            0.0,
        );
        assert!(!m.animating());
        assert_eq!(m.tab_offset((1, 1), 5.0, 0.0), 5.0);
    }

    #[test]
    fn collapse_needs_one_shared_edge() {
        let outer = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(
            collapse(rect(50.0, 0.0, 50.0, 100.0), outer),
            Some(rect(100.0, 0.0, 0.0, 100.0))
        );
        assert_eq!(
            collapse(rect(0.0, 0.0, 50.0, 100.0), outer),
            Some(rect(0.0, 0.0, 0.0, 100.0))
        );
        assert_eq!(
            collapse(rect(0.0, 60.0, 100.0, 40.0), outer),
            Some(rect(0.0, 100.0, 100.0, 0.0))
        );
        assert_eq!(collapse(rect(10.0, 10.0, 20.0, 20.0), outer), None);
        assert_eq!(collapse(outer, outer), None);
    }
}
