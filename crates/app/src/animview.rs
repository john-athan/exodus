//! Where the viewer starts its animations and what it draws while they run. The rules and
//! timelines are in `animate.rs`; curves in `motion.rs`; the plan in `docs/motion.md`.
//!
//! Input always acts on the target: hit testing, undo, saving and the layout file use the
//! workspace and the project as they are. Only drawing asks the timelines what to show.

use crate::animate::{Ghost, HoverKey, Mark, Overlay, PaneMove, Snapshot, warp_of};
use crate::edit::{AxisId, Change, Command};
use crate::figure::{self, AxisKind, FigureGeom};
use crate::folderview::FolderId;
use crate::motion::{self, AxisRange};
use crate::overlay::{self, Look};
use crate::paint::{Painter, with_alpha};
use crate::platform::{Event, Redraw, media_time};
use crate::plotstyleview::PlotTab;
use crate::rows::Kind;
use crate::selection::Selection;
use crate::sheetedit::Op;
use crate::split::PaneId;
use crate::view::{Hover, Viewer};
use exodus_model::{Axis, ColumnData, Window};
use exodus_plot::ProjectData;
use exodus_scene::{Color, Item, Rect, Scene};

/// What the window looked like before an event, for the transitions it starts.
pub struct Before {
    panes: Vec<(PaneId, Rect)>,
    desk: bool,
    inspector: f64,
    studio: Option<crate::transitions::State>,
    folder: FolderId,
    hover: Hover,
    /// The selection, for pointer events only (a selection made with the pointer appears).
    sel: Option<Selection>,
    how: PaneMove,
    /// Panes on the panel ground (worksheets), so a closing one collapses in its own colour.
    panels: Vec<PaneId>,
    /// The inspector's tab, for the crossfade of a switch.
    tab: PlotTab,
    /// The event picks an item of the open context menu (a click on it, Return): the menu is
    /// gone at once instead of fading out.
    choose: bool,
}

/// The hover look a [`Hover`] has, if it fades.
pub fn hover_key(h: Hover) -> Option<HoverKey> {
    Some(match h {
        Hover::Tree(r) => HoverKey::Tree(r),
        Hover::Tab(p, i) => HoverKey::Tab(p, i),
        Hover::Badge(p) => HoverKey::Badge(p),
        Hover::Row(p, l, r) => HoverKey::Row(p, l, r),
        Hover::Handle(p, e) => HoverKey::Handle(p, e),
        Hover::Figure(p, hit) => HoverKey::Figure(p, hit),
        _ => return None,
    })
}

fn len(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

/// `a` and `b` mixed in linear light: `t` 0 is `a`, 1 is `b`.
pub fn mix(a: Color, b: Color, t: f64) -> Color {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let ch = |x: u8, y: u8| {
        motion::linear_to_srgb(
            motion::srgb_to_linear(x) * (1.0 - t) + motion::srgb_to_linear(y) * t,
        )
    };
    Color {
        r: ch(a.r, b.r),
        g: ch(a.g, b.g),
        b: ch(a.b, b.b),
        a: (f64::from(a.a) * (1.0 - t) + f64::from(b.a) * t).round() as u8,
    }
}

/// `item` with every colour's alpha scaled by `o`.
fn faded(item: &Item, o: f64) -> Item {
    let mut it = item.clone();
    match &mut it {
        Item::Path { stroke, fill, .. } => {
            if let Some(s) = stroke {
                s.color = with_alpha(s.color, o);
            }
            if let Some(f) = fill {
                *f = with_alpha(*f, o);
            }
        }
        Item::Text { runs, .. } => {
            for r in runs {
                r.color = with_alpha(r.color, o);
            }
        }
        Item::PushClip(_) | Item::PopClip | Item::Image { .. } => {}
    }
    it
}

/// The range an axis shows, in the space it glides in.
fn range(a: &Axis) -> Option<AxisRange> {
    Some(AxisRange {
        from: a.from,
        to: a.to,
        warp: warp_of(a.scale)?,
    })
}

impl Viewer {
    /// Now on the display clock (or the fixed time of an offscreen render).
    pub fn now(&self) -> f64 {
        self.motion.fixed.unwrap_or_else(media_time)
    }

    /// Where the workspace puts each pane now, before any animation.
    pub fn pane_targets(&self) -> Vec<(PaneId, Rect)> {
        self.ws.layout(self.chrome().center).0
    }

    fn inspector_target(&self) -> f64 {
        self.chrome().inspector.map_or(0.0, |r| r.width)
    }

    /// Takes note of what the window looks like before `event` is handled.
    pub fn motion_before(&self, event: &Event) -> Before {
        let how = match event {
            Event::MouseDrag { .. } | Event::Scroll { .. } | Event::Magnify { .. } => {
                PaneMove::Instant
            }
            _ => PaneMove::Animate,
        };
        let (panes, inspector) = match event {
            // A resize moves the panes with the window's edge; only a new arrangement of the
            // folder (a different grid for the new shape) animates, from where the panes would
            // be at the new size.
            Event::Resize(s) => {
                let ch = self.chrome_at(*s);
                (
                    self.ws.layout(ch.center).0,
                    ch.inspector.map_or(0.0, |r| r.width),
                )
            }
            _ => (self.pane_targets(), self.inspector_target()),
        };
        let pointer = matches!(event, Event::MouseDown { .. } | Event::MouseUp { .. });
        Before {
            panes,
            desk: self.ws.desk_on(),
            inspector,
            studio: (!matches!(event, Event::Resize(_)) && !self.motion.off)
                .then(|| self.transition_state()),
            folder: self.folder.clone(),
            hover: self.hover,
            sel: pointer.then(|| self.sel.clone()),
            how,
            panels: self.panel_panes(),
            tab: self.style.tab,
            choose: self.menu_choice(event),
        }
    }

    /// Before an action from the menu bar: a step like a key.
    pub fn motion_before_action(&self) -> Before {
        Before {
            panes: self.pane_targets(),
            desk: self.ws.desk_on(),
            inspector: self.inspector_target(),
            studio: (!self.motion.off).then(|| self.transition_state()),
            folder: self.folder.clone(),
            hover: self.hover,
            sel: None,
            how: PaneMove::Animate,
            panels: self.panel_panes(),
            tab: self.style.tab,
            choose: true,
        }
    }

    /// Starts what the handled event changed: panes, the inspector, hover, the selection.
    pub fn motion_after(&mut self, mut before: Before) {
        // The grid of panes moved by its bar or a page key follows the hand, like a scroll.
        if std::mem::take(&mut self.grid_jumped) {
            before.how = PaneMove::Instant;
        }
        if self.motion.off {
            return;
        }
        let now = self.now();
        self.overlay_sync(&before, now);
        if before.folder == self.folder && self.motion.drawn {
            let after = self.pane_targets();
            let panels = &before.panels;
            let is_panel = |id: PaneId| panels.contains(&id);
            if before.desk || self.ws.desk_on() {
                let chips: Vec<(PaneId, Rect)> = before
                    .panes
                    .iter()
                    .chain(&after)
                    .filter_map(|&(id, _)| Some((id, self.chip_of(id)?)))
                    .collect();
                self.motion
                    .move_windows(&before.panes, &after, before.how, &chips, &is_panel, now);
            } else {
                self.motion
                    .move_panes(&before.panes, &after, before.how, &is_panel, now);
            }
            let ins = self.inspector_target();
            self.motion
                .move_inspector(before.inspector, ins, before.how, now);
        }
        if before.folder == self.folder
            && self.motion.drawn
            && let Some(state) = before.studio
        {
            self.slide_controls(state, before.how, now);
        } else {
            self.motion.slides.finish_all();
        }
        if before.hover != self.hover {
            self.motion
                .hover(hover_key(before.hover), hover_key(self.hover), now);
        }
        if let Some(sel) = before.sel
            && sel != self.sel
            && self.sel != Selection::None
        {
            self.motion.select(now);
        }
    }

    /// Whether `event` chooses an item of the open context menu.
    fn menu_choice(&self, event: &Event) -> bool {
        use crate::textedit::{KEY_ENTER, KEY_RETURN};
        let Some(m) = &self.context_menu else {
            return false;
        };
        let (w, h) = (self.size.width, self.size.height);
        match event {
            Event::KeyDown { key, .. } => *key == KEY_RETURN || *key == KEY_ENTER,
            Event::MouseDown { pos, .. } | Event::MouseUp { pos, .. } => {
                crate::layout::contains(m.rects(w, h).0, *pos)
                    || m.sub_rects(w, h)
                        .is_some_and(|(_, f, _)| crate::layout::contains(f, *pos))
            }
            _ => false,
        }
    }

    /// The overlays the model has open now.
    fn overlay_states(&self) -> [(Overlay, bool); 8] {
        [
            (Overlay::Export, self.export_open()),
            (Overlay::Import, self.import_open()),
            (Overlay::Save, self.save.sheet.is_some()),
            (
                Overlay::Strip,
                (self.newgraph.strip.is_some() || self.newgraph.figure.is_some()),
            ),
            (Overlay::Menu, self.context_menu.is_some()),
            (Overlay::Warnings, self.show_warnings),
            (Overlay::Results, self.chrome().results.is_some()),
            (Overlay::Source, self.source_bar_open()),
        ]
    }

    /// Starts the fades of what the event opened or closed: sheets, menus, panels, the status
    /// message, the inspector's tab. The model has already changed; only drawing follows.
    fn overlay_sync(&mut self, before: &Before, now: f64) {
        let first = !self.motion.drawn;
        for (o, open) in self.overlay_states() {
            let was = self.motion.open.contains(&o);
            if open == was {
                continue;
            }
            if first {
                // Nothing animates into the first frame.
                if open {
                    self.motion.open.insert(o);
                } else {
                    self.motion.open.remove(&o);
                }
                continue;
            }
            let instant = o == Overlay::Menu && before.choose;
            self.motion.overlay(o, open, instant, now);
        }
        if self.flash != self.motion.flash_now {
            let old = self.motion.flash_now.take();
            if !first && !self.motion.off {
                if self.flash.is_some() {
                    self.motion.overlays.finish(&Overlay::Flash);
                    self.motion.flash_gone = None;
                    self.motion.overlay(Overlay::Flash, true, false, now);
                } else if old.is_some() {
                    self.motion.flash_gone = old;
                    self.motion.overlay(Overlay::Flash, false, false, now);
                }
            }
            self.motion.flash_now = self.flash.clone();
        }
        if before.tab != self.style.tab {
            self.motion.crossfade_inspector(now);
        }
    }

    /// Draws one overlay through `draw`, as far along its fade as it is. Open and settled it is
    /// exactly what `draw` makes; while it fades in the items are dimmed (and slid or grown by
    /// `look`); once the model closed it, a copy of its last frame fades out in its place.
    pub fn overlay<F>(&mut self, p: &mut Painter<'_>, which: Overlay, look: Look, draw: F)
    where
        F: FnOnce(&mut Viewer, &mut Painter<'_>),
    {
        let begin = p.items.len();
        draw(self, p);
        if self.motion.off {
            return;
        }
        let drawn = p.items.len() > begin;
        let reduce = self.motion.overlays.reduce_motion();
        let amount = self.motion.overlay_amount(which);
        if drawn {
            let items = p.items[begin..].to_vec();
            if let Some(a) = amount {
                overlay::apply(&mut p.items[begin..], look, a, reduce);
            }
            self.motion.ghosts.insert(which, Ghost { items, look });
        } else if let Some(a) = amount
            && let Some(g) = self.motion.ghosts.get(&which)
        {
            let mut items = g.items.clone();
            overlay::apply(&mut items, g.look, a, reduce);
            p.items.extend(items);
        }
    }

    /// The old content of the inspector fading out over the new after a tab switch. `begin` is
    /// where the inspector's items start in the painter. Between switches the last frame is
    /// kept; while one fades it is not replaced.
    pub fn inspector_crossfade(&mut self, p: &mut Painter<'_>, begin: usize) {
        if self.motion.off {
            return;
        }
        match self.motion.overlay_amount(Overlay::Inspector) {
            Some(a) => {
                let reduce = self.motion.overlays.reduce_motion();
                if let Some(g) = self.motion.ghosts.get(&Overlay::Inspector) {
                    let mut items = g.items.clone();
                    overlay::apply(&mut items, Look::Fade, a, reduce);
                    p.items.extend(items);
                }
            }
            None => {
                let items = p.items[begin..].to_vec();
                self.motion.ghosts.insert(
                    Overlay::Inspector,
                    Ghost {
                        items,
                        look: Look::Fade,
                    },
                );
            }
        }
    }

    /// The status message and how much of it shows: it fades in, and out after it is gone.
    pub fn flash_shown(&self) -> Option<(&str, f64)> {
        let a = self.motion.overlay_amount(Overlay::Flash);
        match (&self.flash, &self.motion.flash_gone) {
            (Some(f), _) => Some((f, a.unwrap_or(1.0))),
            (None, Some(g)) => Some((g, a?)),
            _ => None,
        }
    }

    /// The panes that show a worksheet or matrix, drawn on the panel ground.
    fn panel_panes(&self) -> Vec<PaneId> {
        self.ws
            .panes
            .iter()
            .filter(|(_, p)| {
                p.current()
                    .is_some_and(|t| matches!(self.rows[t].kind, Kind::Workbook | Kind::Matrix))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// Handles `event` and starts the transitions it causes.
    pub fn handle(&mut self, event: Event) -> Redraw {
        if let Event::DisplayOptionsChanged(options) = event {
            if self.studio.display == options {
                return Redraw::No;
            }
            self.studio.display = options;
            self.studio.frost = None;
            return Redraw::Yes;
        }
        if let Event::ReduceMotionChanged(on) = event {
            let moving = self.motion.animating();
            self.motion.set_reduce_motion(on);
            return if on && moving {
                Redraw::Yes
            } else {
                Redraw::No
            };
        }
        // Back from another application, where a source file is most likely to have changed.
        if let Event::Activated = event {
            return if self.check_sources_now() {
                Redraw::Yes
            } else {
                Redraw::No
            };
        }
        let before = self.motion_before(&event);
        let r = self.handle_event(event);
        self.recovery_flush();
        self.ws.settle();
        self.search_sync();
        self.motion_after(before);
        // A file that changed while the window was elsewhere is seen with the first event back.
        if self.watch_tick(self.now(), crate::reimport::EVENT_EVERY) && r == Redraw::No {
            return Redraw::Yes;
        }
        r
    }

    /// The axis ranges of `changes` glide from their old to their new values (`forward`: from
    /// `before` to `after`, as a step or a redo; otherwise back, as an undo). Graphs not on
    /// show, scales that change, and graphs too heavy to lay out every frame jump.
    pub fn glide_changes(&mut self, changes: &[Change], forward: bool) {
        if self.motion.off {
            return;
        }
        let now = self.now();
        for c in changes {
            let (from, to) = if forward {
                (&c.before, &c.after)
            } else {
                (&c.after, &c.before)
            };
            let shown = self
                .ws
                .panes
                .values()
                .any(|p| p.current() == Some(c.axis.graph));
            match (range(from), range(to)) {
                (Some(a), Some(b))
                    if shown
                        && from.scale == to.scale
                        && from.breaks.is_empty()
                        && to.breaks.is_empty() =>
                {
                    self.motion.glide(c.axis, a, b, now);
                }
                _ => self.motion.axes.finish(&c.axis),
            }
        }
    }

    /// Tints what an undo or redo changed: its axes, the curves of the fits it changed, the
    /// cells of the worksheet it changed (`forward`: as the step left them).
    pub fn mark_command(&mut self, cmd: &Command, forward: bool) {
        if self.motion.off {
            return;
        }
        let mut marks: Vec<Mark> = cmd.changes.iter().map(|c| Mark::Axis(c.axis)).collect();
        if let Some(swap) = &cmd.fit {
            let (now, other) = if forward {
                (&swap.after, &swap.before)
            } else {
                (&swap.before, &swap.after)
            };
            for r in &now.book.records {
                let same = other
                    .book
                    .records
                    .iter()
                    .any(|o| o.curve_book == r.curve_book && o == r);
                if !same {
                    marks.push(Mark::Curve(r.curve_book.clone()));
                }
            }
        }
        if let Some(s) = &cmd.sheet {
            let whole = |col: usize| Mark::Cells {
                book: s.book_row,
                sheet: s.sheet,
                col,
                from: 0,
                to: usize::MAX,
            };
            for op in &s.ops {
                marks.push(match op {
                    Op::MoveColumn { from, to } => whole(if forward { *to } else { *from }),
                    Op::Splice {
                        col,
                        start,
                        old,
                        new,
                        ..
                    } => {
                        let n = len(if forward { new } else { old });
                        if n == 0 {
                            // Rows went: the column is marked where they were.
                            Mark::Cells {
                                book: s.book_row,
                                sheet: s.sheet,
                                col: *col,
                                from: *start,
                                to: start + 1,
                            }
                        } else {
                            Mark::Cells {
                                book: s.book_row,
                                sheet: s.sheet,
                                col: *col,
                                from: *start,
                                to: start + n,
                            }
                        }
                    }
                    Op::Retype { col, .. } | Op::Meta { col, .. } | Op::Formula { col, .. } => {
                        whole(*col)
                    }
                    Op::InsertColumn { at, .. } | Op::RemoveColumn { at, .. } => whole(*at),
                });
            }
        }
        marks.sort();
        marks.dedup();
        let now = self.now();
        self.motion.mark(marks, now);
    }

    /// The folder shown now, drawn as it is, for fading out after a switch.
    pub fn capture_center(&mut self) -> Option<Snapshot> {
        if self.motion.off {
            return None;
        }
        let th = self.theme();
        let metrics = self.ui;
        let mut p = Painter::new(th, &metrics);
        let center = self.drawn_center();
        p.clip(center);
        self.paint_center(&mut p, center);
        p.unclip();
        Some(Snapshot {
            items: p.items,
            doc: p.doc,
            clip: center,
        })
    }

    /// Draws the folder shown before a switch over the new one, fading.
    pub fn draw_old_folder(&self, p: &mut Painter<'_>) {
        let Some((snap, o)) = self.motion.old_folder() else {
            return;
        };
        if o <= 0.0 {
            return;
        }
        p.clip(snap.clip);
        let base = p.items.len();
        p.items.extend(snap.items.iter().map(|i| faded(i, o)));
        p.doc
            .extend(snap.doc.iter().map(|r| r.start + base..r.end + base));
        p.unclip();
    }

    /// The work area as drawn: narrower or wider than the target while the inspector slides.
    pub fn drawn_center(&self) -> Rect {
        let ch = self.chrome();
        let mut r = ch.center;
        if self.size.width >= crate::layout::INSPECTOR_BREAK {
            let target = ch.inspector.map_or(0.0, |r| r.width);
            r.width = (self.size.width - self.motion.inspector_width(target) - r.x).max(0.);
        }
        if self.size.width >= crate::layout::SIDEBAR_BREAK
            && let Some(width) = self.motion.slides.shown(&crate::animate::Slide::Sidebar)
        {
            r.width = (r.x + r.width - width).max(0.);
            r.x = width;
        }
        r
    }

    /// The inspector as drawn: sliding in or out from the window's right edge, at its full
    /// width, so its contents do not squeeze.
    pub fn drawn_inspector(&self) -> Option<Rect> {
        let ch = self.chrome();
        let target = ch.inspector.map_or(0.0, |r| r.width);
        let w = self.motion.inspector_width(target);
        if w <= 0.0 {
            return None;
        }
        Some(Rect {
            x: self.size.width - w,
            y: ch.center.y,
            width: ch
                .inspector
                .map_or(crate::layout::INSPECTOR_W.max(w), |r| r.width),
            height: ch.center.height,
        })
    }

    /// Graph `t` laid out at the axis ranges shown this frame, while any of its axes glides:
    /// the scene and the geometry for drawing (hit testing keeps the target's). Measures the
    /// build; a graph over the budget stops gliding.
    pub fn glide_view(&mut self, t: usize) -> Option<(Scene, FigureGeom)> {
        if !self.motion.graph_gliding(t) {
            return None;
        }
        let Some(Window::Graph(g)) = self.window(t) else {
            return None;
        };
        let mut g = g.clone();
        for (li, l) in g.layers.iter_mut().enumerate() {
            for (kind, ax) in [(AxisKind::X, &mut l.x), (AxisKind::Y, &mut l.y)] {
                let id = AxisId {
                    graph: t,
                    layer: li,
                    kind,
                };
                if let Some(r) = self.motion.axis_shown(&id) {
                    ax.from = r.from;
                    ax.to = r.to;
                }
            }
        }
        let t0 = exodus_model::host::Instant::now();
        let built = self.build_graph(&g);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.motion.frame_cost(t, ms);
        built
    }

    /// The scene and geometry of `g` over the open project, fitted curves not selectable.
    pub fn build_graph(&self, g: &exodus_model::Graph) -> Option<(Scene, FigureGeom)> {
        let data = ProjectData::from_project(&self.project);
        let (laid, mut geom) = figure::layout(g, &data, &self.metrics);
        let scene = laid.ok()?.scene;
        let curves = self.fit_curve_books();
        geom.points.retain(|q| {
            !g.layers[q.layer]
                .plots
                .get(q.plot)
                .is_some_and(|p| curves.contains(&p.y.book))
        });
        Some((scene, geom))
    }

    /// How strongly the hover look of `h` shows now.
    pub fn hover_amount(&self, h: Hover) -> f64 {
        match hover_key(h) {
            Some(k) => self.motion.hover_amount(k, self.hover == h),
            None => f64::from(u8::from(self.hover == h)),
        }
    }

    /// The marks of cells of sheet `sheet` of book `book`: column, rows, strength.
    pub fn cell_marks(&self, book: usize, sheet: usize) -> Vec<(usize, usize, usize, f64)> {
        self.motion
            .marks()
            .filter_map(|(m, o)| match *m {
                Mark::Cells {
                    book: b,
                    sheet: s,
                    col,
                    from,
                    to,
                } if b == book && s == sheet => Some((col, from, to, o)),
                _ => None,
            })
            .collect()
    }

    /// Tints on graph `t` for what an undo or redo changed: an axis (its line and the band of
    /// its labels), a refitted curve.
    pub fn draw_marks(
        &self,
        p: &mut Painter<'_>,
        t: usize,
        graph: &exodus_model::Graph,
        geom: &FigureGeom,
        pl: &figure::Placement,
    ) {
        let th = p.th;
        let marks: Vec<(Mark, f64)> = self.motion.marks().map(|(m, o)| (m.clone(), o)).collect();
        for (m, o) in marks {
            match m {
                Mark::Axis(id) if id.graph == t => {
                    let Some(ax) = geom
                        .axes
                        .iter()
                        .find(|a| a.layer == id.layer && a.kind == id.kind)
                    else {
                        continue;
                    };
                    // The labels sit on the side of the line away from the plot frame.
                    let band = geom.frames.get(id.layer).map(|f| label_band(ax, *f));
                    if let Some(b) = band {
                        let (a, c) = (
                            pl.to_screen(exodus_scene::Point { x: b.x, y: b.y }),
                            pl.to_screen(exodus_scene::Point {
                                x: b.x + b.width,
                                y: b.y + b.height,
                            }),
                        );
                        let r = Rect {
                            x: a.x.min(c.x),
                            y: a.y.min(c.y),
                            width: (c.x - a.x).abs(),
                            height: (c.y - a.y).abs(),
                        };
                        p.round(r, 4.0, Some(with_alpha(th.accent, 0.14 * o)), None);
                    }
                    p.line(
                        pl.to_screen(ax.a),
                        pl.to_screen(ax.b),
                        crate::paint::stroke(with_alpha(th.accent, 0.7 * o), 3.0),
                    );
                }
                Mark::Curve(book) => {
                    for c in &geom.curves {
                        let ours = graph
                            .layers
                            .get(c.layer)
                            .and_then(|l| l.plots.get(c.plot))
                            .is_some_and(|pt| pt.y.book == book);
                        if !ours || c.at.len() < 2 {
                            continue;
                        }
                        let mut cmds = Vec::with_capacity(c.at.len());
                        for (i, q) in c.at.iter().enumerate() {
                            let s = pl.to_screen(*q);
                            cmds.push(if i == 0 {
                                exodus_scene::PathCommand::MoveTo(s)
                            } else {
                                exodus_scene::PathCommand::LineTo(s)
                            });
                        }
                        p.path(
                            cmds,
                            None,
                            Some(crate::paint::stroke(with_alpha(th.accent, 0.5 * o), 5.0)),
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// The page band where an axis's tick labels are: beside its line, on the side away from the
/// plot frame, as deep as labels usually reach.
fn label_band(ax: &figure::AxisGeom, frame: Rect) -> Rect {
    const DEPTH_X: f64 = 30.0;
    const DEPTH_Y: f64 = 52.0;
    let (x0, x1) = (ax.a.x.min(ax.b.x), ax.a.x.max(ax.b.x));
    let (y0, y1) = (ax.a.y.min(ax.b.y), ax.a.y.max(ax.b.y));
    let (cx, cy) = (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    match ax.kind {
        AxisKind::X => {
            let y = ax.a.y;
            let top = if y >= cy { y } else { y - DEPTH_X };
            Rect {
                x: x0,
                y: top,
                width: x1 - x0,
                height: DEPTH_X,
            }
        }
        AxisKind::Y => {
            let x = ax.a.x;
            let left = if x <= cx { x - DEPTH_Y } else { x };
            Rect {
                x: left,
                y: y0,
                width: DEPTH_Y,
                height: y1 - y0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Field;
    use crate::layout::Slot;
    use crate::platform::{App, Modifiers, Size};

    const KEY_BACKSLASH: u16 = 42;
    const KEY_I: u16 = 34;

    /// A window over the sample project (a workbook and a graph), drawn once at time 0.
    fn window() -> Viewer {
        let (project, _) = crate::figure::tests::sample();
        let mut v = Viewer::from_project(project, "motion.opj");
        v.motion.fixed = Some(0.0);
        // Debug builds lay out slowly, and tests run side by side: no graph is too heavy here.
        v.motion.budget_ms = Some(f64::INFINITY);
        v.handle(Event::Resize(Size {
            width: 1440.0,
            height: 900.0,
        }));
        v.paint();
        v
    }

    fn at(v: &mut Viewer, t: f64) {
        v.motion.fixed = Some(t);
        v.advance(t);
    }

    fn key(v: &mut Viewer, key: u16, mods: Modifiers) {
        v.handle(Event::KeyDown {
            text: String::new(),
            key,
            mods,
            repeat: false,
        });
    }

    fn cmd() -> Modifiers {
        Modifiers {
            cmd: true,
            ..Modifiers::default()
        }
    }

    fn drawn(v: &mut Viewer) -> Vec<(PaneId, Rect)> {
        v.pane_views_at(true)
            .iter()
            .map(|p| (p.id, p.rect))
            .collect()
    }

    fn targets(v: &mut Viewer) -> Vec<(PaneId, Rect)> {
        v.pane_views().iter().map(|p| (p.id, p.rect)).collect()
    }

    fn graph_row(v: &Viewer) -> usize {
        (0..v.rows.len())
            .find(|&r| v.rows[r].kind == Kind::Graph)
            .expect("a graph")
    }

    fn x_of(v: &Viewer) -> AxisId {
        AxisId {
            graph: graph_row(v),
            layer: 0,
            kind: AxisKind::X,
        }
    }

    #[test]
    fn a_window_at_rest_does_not_animate() {
        let mut v = window();
        assert!(!v.animating());
        assert_eq!(drawn(&mut v), targets(&mut v));
        // Moving the pointer over nothing that hovers starts nothing.
        v.handle(Event::MouseMove {
            pos: exodus_scene::Point { x: 2.0, y: 2.0 },
            mods: Modifiers::default(),
        });
        assert!(!v.animating());
    }

    #[test]
    fn a_split_starts_on_the_key_and_settles_on_the_layout() {
        let mut v = window();
        let before = drawn(&mut v);
        key(&mut v, KEY_BACKSLASH, cmd());
        // Input already sees the new panes; the screen still shows the old ones.
        assert_eq!(targets(&mut v).len(), before.len() + 1);
        assert!(v.animating());
        for (id, r) in &before {
            let now = drawn(&mut v);
            assert_eq!(now.iter().find(|(i, _)| i == id).map(|p| p.1), Some(*r));
        }
        at(&mut v, 0.08);
        assert_ne!(drawn(&mut v), targets(&mut v));
        at(&mut v, 0.17);
        assert!(!v.animating());
        assert_eq!(drawn(&mut v), targets(&mut v));
    }

    #[test]
    fn the_inspector_slides_and_the_panes_follow() {
        let mut v = window();
        let open = v.drawn_inspector().expect("inspector shown");
        key(
            &mut v,
            KEY_I,
            Modifiers {
                cmd: true,
                alt: true,
                ..Modifiers::default()
            },
        );
        assert!(v.chrome().inspector.is_none());
        assert_eq!(v.drawn_inspector(), Some(open));
        at(&mut v, 0.06);
        let going = v.drawn_inspector().expect("still sliding");
        assert!(going.x > open.x);
        let center = v.drawn_center();
        let right = drawn(&mut v)
            .iter()
            .map(|(_, r)| r.x + r.width)
            .fold(0.0, f64::max);
        assert!(
            (right - (center.x + center.width)).abs() < 1.0,
            "{right} {center:?}"
        );
        at(&mut v, 0.2);
        assert!(!v.animating());
        assert_eq!(v.drawn_inspector(), None);
        assert_eq!(v.drawn_center(), v.chrome().center);
    }

    #[test]
    fn a_range_glides_with_real_frames_and_rests_on_the_target_layout() {
        let mut v = window();
        let id = x_of(&v);
        let t = id.graph;
        let axis = v.axis_of(id).cloned().expect("axis");
        let after = Axis {
            from: 2.0,
            to: 4.0,
            ..axis.clone()
        };
        assert!(v.run_axis(id, after.clone(), "range", Slot::Field(Field::From)));
        // The project holds the target at once.
        assert_eq!(v.axis_of(id), Some(&after));
        assert!(v.animating());
        at(&mut v, 0.1);
        let mid = v.motion.axis_shown(&id).expect("gliding");
        assert!(mid.from > 0.0 && mid.from < 2.0 && mid.to > 4.0 && mid.to < 10.0);
        let (scene, _) = v.glide_view(t).expect("an in-between layout");
        assert!(!scene.items.is_empty());
        at(&mut v, 0.2);
        assert!(!v.animating());
        assert!(v.glide_view(t).is_none());
        // At rest the graph is the layout of the target, nothing in between.
        v.ensure_graph(t);
        let Some(Window::Graph(g)) = v.window(t) else {
            panic!("graph")
        };
        let target = v.build_graph(&g.clone()).expect("layout").0;
        assert_eq!(v.graphs[&t].scene.as_ref(), Some(&target));
    }

    #[test]
    fn undo_glides_back_and_marks_the_axis() {
        let mut v = window();
        let id = x_of(&v);
        let axis = v.axis_of(id).cloned().expect("axis");
        let after = Axis {
            from: 2.0,
            to: 4.0,
            ..axis.clone()
        };
        v.run_axis(id, after, "range", Slot::Field(Field::From));
        at(&mut v, 1.0);
        assert!(!v.animating());
        v.motion.fixed = Some(1.0);
        key(&mut v, crate::view::KEY_Z, cmd());
        assert_eq!(v.axis_of(id), Some(&axis));
        at(&mut v, 1.05);
        let back = v.motion.axis_shown(&id).expect("gliding back");
        assert!(back.from < 2.0 && back.from > 0.0);
        let mark = Mark::Axis(id);
        assert_eq!(v.motion.mark_amount(&mark), 1.0);
        at(&mut v, 1.0 + crate::animate::HOLD);
        assert_eq!(v.motion.mark_amount(&mark), 1.0);
        at(&mut v, 1.0 + crate::animate::HOLD + 0.1);
        let fading = v.motion.mark_amount(&mark);
        assert!(fading > 0.0 && fading < 1.0);
        at(&mut v, 1.0 + crate::animate::HOLD + 0.2);
        assert_eq!(v.motion.mark_amount(&mark), 0.0);
        assert!(!v.animating());
    }

    #[test]
    fn reduce_motion_moves_at_once() {
        let mut v = window();
        v.handle(Event::ReduceMotionChanged(true));
        key(&mut v, KEY_BACKSLASH, cmd());
        assert!(!v.animating());
        assert_eq!(drawn(&mut v), targets(&mut v));
        let id = x_of(&v);
        let axis = v.axis_of(id).cloned().expect("axis");
        v.run_axis(
            id,
            Axis { from: 1.0, ..axis },
            "range",
            Slot::Field(Field::From),
        );
        assert!(v.motion.axis_shown(&id).is_none());
        assert!(!v.animating());
    }

    #[test]
    fn switched_off_nothing_moves() {
        let mut v = window();
        v.motion.off = true;
        key(&mut v, KEY_BACKSLASH, cmd());
        assert!(!v.animating());
        assert_eq!(drawn(&mut v), targets(&mut v));
    }

    #[test]
    fn colours_mix_in_linear_light_with_exact_ends() {
        let a = Color::BLACK;
        let b = Color::WHITE;
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        assert_eq!(mix(a, b, 0.5).r, 188);
    }
}
