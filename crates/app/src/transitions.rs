//! Movement belongs to the viewer. Hit tests and document output always
//! see the target immediately, even when the controls are still moving.
use crate::animate::{PANEL_CURVE, PaneMove, ROW_CURVE, Slide};
use crate::layout::{self, Chrome, Drawer, PaneParts, Panels};
use crate::studio::Page;
use crate::trace::Key;
use crate::view::Viewer;
use exodus_model::WindowId;
use exodus_scene::Rect;

pub struct State {
    sidebar: f64,
    graph: Option<WindowId>,
    plot: Option<Key>,
    view: Page,
}

pub fn index(page: Page) -> f64 {
    match page {
        Page::Figure => 0.,
        Page::Source => 1.,
        Page::Compare => 2.,
    }
}

impl Viewer {
    pub fn transition_state(&self) -> State {
        let ch = self.chrome();
        let row = self
            .focused_graph()
            .filter(|_| self.single() && !self.show_warnings);
        State {
            sidebar: ch.sidebar.map_or(0., |s| s.x + s.width),
            graph: row.map(|i| self.window_id(i)),
            plot: row.and_then(|i| self.active_trace(i).map(|t| t.key)),
            view: self.page_mode(),
        }
    }

    pub fn slide_controls(&mut self, before: State, how: PaneMove, now: f64) {
        use Slide::*;
        let after = self.transition_state();
        if how == PaneMove::Instant {
            if before.sidebar != after.sidebar {
                self.motion.slides.finish(&Sidebar)
            }
            return;
        }
        let slides = &mut self.motion.slides;
        if before.sidebar != after.sidebar {
            slides.go(Sidebar, before.sidebar, after.sidebar, now, PANEL_CURVE);
        }
        if after.graph.is_none() || before.graph != after.graph {
            for k in [Plot, Source, View] {
                slides.finish(&k);
            }
            return;
        }
        if before.view != after.view {
            slides.go(View, index(before.view), index(after.view), now, ROW_CURVE);
            if [before.view, after.view].contains(&Page::Compare) {
                slides.finish(&Source);
            } else {
                slides.go(
                    Source,
                    index(before.view),
                    index(after.view),
                    now,
                    PANEL_CURVE,
                );
            }
        }
        if before.plot != after.plot {
            let at = |key| {
                self.studio
                    .traces
                    .items
                    .iter()
                    .position(|t| Some(t.key) == key)
            };
            if let (Some(a), Some(b)) = (at(before.plot), at(after.plot))
                && self.chrome().inspector.is_some()
            {
                self.motion
                    .slides
                    .go(Plot, a as f64, b as f64, now, ROW_CURVE);
            }
        }
    }

    /// Keep a full-width sidebar during a slide; shortening a window name
    /// mid-transition makes it look as though a row has changed.
    pub fn drawn_sidebar(&self, mut ch: Chrome) -> Chrome {
        let Some(width) = self.motion.slides.shown(&Slide::Sidebar) else {
            return ch;
        };
        if ch.sidebar.is_none() {
            let panels = Panels {
                project: true,
                inspector: false,
                drawer: Some(Drawer::Project),
            };
            ch = self.search_chrome(layout::chrome(self.size.width, self.size.height, panels));
        }
        if let Some(side) = ch.sidebar.as_mut() {
            let dx = width - side.x - side.width;
            for r in [side, &mut ch.search, &mut ch.tree, &mut ch.status] {
                r.x += dx;
            }
            if let Some(r) = &mut ch.results {
                r.x += dx
            }
        }
        ch
    }

    /// Move the dock and the bottom of the fitted page together. At either
    /// end the result is the same rectangle used by mouse and touch input.
    pub fn drawn_figure_parts(&self, area: Rect, tabs: bool, source: bool) -> PaneParts {
        let mut parts = layout::pane_parts(area, tabs, source);
        self.frame_figure(area, &mut parts);
        if let Some(t) = self.motion.slides.shown(&Slide::Source) {
            let mut closed = layout::pane_parts(area, tabs, false);
            self.frame_figure(area, &mut closed);
            let mut open = layout::pane_parts(area, tabs, true);
            self.frame_figure(area, &mut open);
            let t = t.clamp(0., 1.);
            parts.body.height = closed.body.height + (open.body.height - closed.body.height) * t;
            parts.body.width = closed.body.width + (open.body.width - closed.body.width) * t;
            parts.body.x = closed.body.x + (open.body.x - closed.body.x) * t;
            if let Some(mut dock) = open.sheet {
                if self.side_dock(area) {
                    dock.x += (area.x + area.width - dock.x) * (1. - t);
                } else {
                    dock.y += (area.y + area.height - dock.y) * (1. - t);
                }
                parts.sheet = Some(dock);
            }
        }
        parts
    }
}
