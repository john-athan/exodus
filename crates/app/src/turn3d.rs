//! Turning a 3D graph by dragging it. The turned view is a setting of this window: Save does
//! not write it, so the file keeps Origin's angles. A double click goes back to them.

use crate::view::{Drag, Viewer};
use exodus_model::{Graph, Window};
use exodus_scene::Point;

/// Degrees of turn per point of drag.
const PER_POINT: f64 = 0.5;

impl Viewer {
    /// `g` with its box turned as dragged here; `None` when it is as the file has it.
    pub(crate) fn turned(&self, g: &Graph) -> Option<Graph> {
        let &(azimuth, elevation) = self.turns.get(&g.id)?;
        let mut g = g.clone();
        for s in g.layers.iter_mut().filter_map(|l| l.space.as_mut()) {
            // Seen from higher up the box is taller on the page: keep it as tall as it was.
            let tall = |e: f64| {
                let (sin, cos) = e.to_radians().sin_cos();
                cos * s.view.height + sin * std::f64::consts::SQRT_2
            };
            s.view.zoom *= (tall(s.view.elevation) / tall(elevation)).min(1.0);
            s.view.azimuth = azimuth;
            s.view.elevation = elevation;
        }
        Some(g)
    }

    /// The angles of the first 3D layer of the graph in tree row `row`, as shown now.
    fn angles(&self, row: usize) -> Option<(f64, f64)> {
        let Some(Window::Graph(g)) = self.window(row) else {
            return None;
        };
        let s = g.layers.iter().find_map(|l| l.space.as_ref())?;
        let file = (s.view.azimuth, s.view.elevation);
        Some(self.turns.get(&g.id).copied().unwrap_or(file))
    }

    /// A press on the drawing of a 3D graph: starts a turn, or with a second click goes back to
    /// the file's view. False for any other graph.
    pub(crate) fn press_turn(&mut self, row: usize, pos: Point, clicks: u32) -> bool {
        // Origin's own picture, when shown, has no box to turn.
        let id = self.window_id(row);
        let Some(from) = self.angles(row).filter(|_| !self.origin_shown(id)) else {
            return false;
        };
        if clicks >= 2 {
            let was = self.turns.remove(&id).is_some();
            self.graphs.remove(&row);
            self.flash = Some(if was {
                "Back to the file's view".into()
            } else {
                "This is the file's view".into()
            });
        } else {
            self.drag = Drag::Turn {
                graph: row,
                at: pos,
                from,
            };
        }
        true
    }

    pub(crate) fn drag_turn(&mut self, row: usize, start: Point, from: (f64, f64), pos: Point) {
        let (dx, dy) = (pos.x - start.x, pos.y - start.y);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let azimuth = (from.0 - dx * PER_POINT).rem_euclid(360.0);
        // From the floor's height to straight above: the floor is never seen from below.
        let elevation = (from.1 + dy * PER_POINT).clamp(0.0, 90.0);
        self.turns.insert(self.window_id(row), (azimuth, elevation));
        self.graphs.remove(&row);
        self.flash = Some(format!(
            "Turned to {azimuth:.0}\u{b0}, {elevation:.0}\u{b0}. Save keeps the file's view; \
             double-click goes back to it."
        ));
    }
}
