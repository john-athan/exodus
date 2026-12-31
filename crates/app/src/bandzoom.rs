//! Zooming the axes with a rectangle (Option-drag over a figure) and back to the file's
//! ranges (a double click on the empty plot area). Both are one undoable command over the X
//! and Y axis of the layer, the X range carried to linked graphs. The arithmetic is in
//! `edit.rs` (`zoom_range`, `command_xy`); this file finds the layer and runs the command.

use crate::edit::{self, AxisId};
use crate::figure::{AxisGeom, AxisKind, FigureGeom};
use crate::interact::{ProjectAxes, ReadAxes};
use crate::rows::{self, Kind, Row};
use crate::split::PaneId;
use crate::view::Viewer;
use exodus_model::{Axis, Project, Window};
use exodus_scene::Point;
use std::collections::HashMap;

/// Every axis range of every graph as the project has it now (as read from the file).
pub fn file_ranges(project: &Project, rows: &[Row]) -> HashMap<AxisId, (f64, f64)> {
    let mut out = HashMap::new();
    for (graph, row) in rows.iter().enumerate() {
        if row.kind != Kind::Graph {
            continue;
        }
        let Some(Window::Graph(g)) = rows::window(project, row) else {
            continue;
        };
        for (layer, l) in g.layers.iter().enumerate() {
            for (kind, a) in [(AxisKind::X, &l.x), (AxisKind::Y, &l.y)] {
                out.insert(AxisId { graph, layer, kind }, (a.from, a.to));
            }
        }
    }
    out
}

/// The layer whose plot frame holds page point `q` (the smallest one, so an inset before the
/// layer under it), with its X and Y axis lines.
pub fn layer_at(geom: &FigureGeom, q: Point) -> Option<(usize, AxisGeom, AxisGeom)> {
    geom.axes
        .iter()
        .filter(|a| a.kind == AxisKind::X)
        .filter_map(|x| {
            let y = geom
                .axes
                .iter()
                .find(|a| a.kind == AxisKind::Y && a.layer == x.layer)?;
            // The frame from the line along it and the line up it, whichever is which.
            let (along, up) = if x.across() { (x, y) } else { (y, x) };
            let (x0, x1) = (along.a.x.min(along.b.x), along.a.x.max(along.b.x));
            let (y0, y1) = (up.a.y.min(up.b.y), up.a.y.max(up.b.y));
            ((x0..=x1).contains(&q.x) && (y0..=y1).contains(&q.y))
                .then_some(((x1 - x0) * (y1 - y0), (x.layer, *x, *y)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|a| a.1)
}

/// Fraction of the way from `a` to `b` that `q` lies along the axis line.
fn along(ax: &AxisGeom, q: Point) -> f64 {
    let (vx, vy) = (ax.b.x - ax.a.x, ax.b.y - ax.a.y);
    let len2 = vx * vx + vy * vy;
    if len2 <= 0.0 {
        return f64::NAN;
    }
    ((q.x - ax.a.x) * vx + (q.y - ax.a.y) * vy) / len2
}

/// The smallest rectangle, in screen points, that zooms; anything smaller was a click.
const MIN_BAND: f64 = 4.0;

impl Viewer {
    /// Runs the X and Y ranges of one layer as one command, or says in the status bar why not.
    fn run_xy(&mut self, graph: usize, layer: usize, x: Axis, y: Axis, label: &str) -> bool {
        let id = |kind| AxisId { graph, layer, kind };
        let linked = self.linked_x.clone();
        let made = {
            let names = |g: usize| self.graph_name(g);
            let store = ReadAxes {
                project: &self.project,
                rows: &self.rows,
            };
            edit::command_xy(
                &store,
                (id(AxisKind::X), x),
                (id(AxisKind::Y), y),
                &linked,
                &names,
                label,
            )
        };
        match made {
            Err(e) => {
                self.flash = Some(format!("Not zoomed: {e}"));
                false
            }
            Ok(cmd) if cmd.changes.is_empty() => {
                self.flash = Some("The axes already have these ranges".into());
                false
            }
            Ok(cmd) => {
                let graphs = cmd.graphs();
                let label = cmd.label.clone();
                let changes = cmd.changes.clone();
                let mut store = ProjectAxes {
                    project: &mut self.project,
                    rows: &self.rows,
                    fits: &mut self.fits,
                };
                self.history.run(&mut store, cmd);
                self.relayout(&graphs);
                self.glide_changes(&changes, true);
                self.refusal = None;
                self.flash = Some(label);
                true
            }
        }
    }

    /// The Option-drag from `from` ended at `at` (screen points) over graph `graph` in `pane`:
    /// the layer the drag started in takes the rectangle as its X and Y ranges.
    pub fn finish_zoom(&mut self, pane: PaneId, graph: usize, from: Point, at: Point) {
        if (at.x - from.x).abs() < MIN_BAND || (at.y - from.y).abs() < MIN_BAND {
            return;
        }
        let views = self.pane_views();
        let Some(v) = views.iter().find(|v| v.id == pane) else {
            return;
        };
        let Some(pl) = self.placement(pane, graph, v.parts.body) else {
            return;
        };
        let (a, b) = (pl.to_page(from), pl.to_page(at));
        let Some(geom) = self.graphs.get(&graph).map(|g| &g.geom) else {
            return;
        };
        let Some((layer, xg, yg)) = layer_at(geom, a) else {
            self.flash = Some("Start the zoom rectangle inside a plot frame".into());
            return;
        };
        let id = |kind| AxisId { graph, layer, kind };
        let (Some(x), Some(y)) = (
            self.axis_of(id(AxisKind::X)).cloned(),
            self.axis_of(id(AxisKind::Y)).cloned(),
        ) else {
            return;
        };
        let xr = edit::zoom_range(&x, along(&xg, a), along(&xg, b));
        let yr = edit::zoom_range(&y, along(&yg, a), along(&yg, b));
        let (Some((xf, xt)), Some((yf, yt))) = (xr, yr) else {
            self.flash = Some(
                "Not zoomed: an axis with a break or a probability scale takes typed ranges only"
                    .into(),
            );
            return;
        };
        let x = Axis {
            from: xf,
            to: xt,
            ..x
        };
        let y = Axis {
            from: yf,
            to: yt,
            ..y
        };
        self.run_xy(graph, layer, x, y, "X and Y range");
    }

    /// A double click on the empty plot area at page point `q` of graph `graph`: the layer's
    /// axes go back to the ranges the file has.
    pub fn reset_zoom(&mut self, graph: usize, q: Point) {
        let Some(geom) = self.graphs.get(&graph).map(|g| &g.geom) else {
            return;
        };
        let Some((layer, _, _)) = layer_at(geom, q) else {
            return;
        };
        let id = |kind| AxisId { graph, layer, kind };
        let (Some(x), Some(y)) = (
            self.axis_of(id(AxisKind::X)).cloned(),
            self.axis_of(id(AxisKind::Y)).cloned(),
        ) else {
            return;
        };
        let (Some(&(xf, xt)), Some(&(yf, yt))) = (
            self.file_ranges.get(&id(AxisKind::X)),
            self.file_ranges.get(&id(AxisKind::Y)),
        ) else {
            return;
        };
        if (x.from, x.to, y.from, y.to) == (xf, xt, yf, yt) {
            self.flash = Some("The axes have the file's ranges".into());
            return;
        }
        let x = Axis {
            from: xf,
            to: xt,
            ..x
        };
        let y = Axis {
            from: yf,
            to: yt,
            ..y
        };
        self.run_xy(graph, layer, x, y, "X and Y range reset");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layer_is_found_by_its_frame() {
        let (project, graph) = crate::figure::tests::sample();
        let geom =
            crate::figure::geometry(&graph, &exodus_plot::ProjectData::from_project(&project));
        let f = graph.layers[0].frame;
        let inside = Point {
            x: f.x + f.width / 2.0,
            y: f.y + f.height / 2.0,
        };
        let (layer, x, y) = layer_at(&geom, inside).unwrap();
        assert_eq!(layer, 0);
        assert!((along(&x, inside) - 0.5).abs() < 1e-9);
        assert!((along(&y, inside) - 0.5).abs() < 1e-9);
        let outside = Point {
            x: f.x - 10.0,
            y: f.y,
        };
        assert!(layer_at(&geom, outside).is_none());
    }

    #[test]
    fn with_x_and_y_exchanged_the_tools_use_the_turned_axes() {
        use crate::figure::Hit;
        let (project, mut graph) = crate::figure::tests::sample();
        graph.layers[0].exchanged = true;
        let geom =
            crate::figure::geometry(&graph, &exodus_plot::ProjectData::from_project(&project));
        let f = graph.layers[0].frame;
        let bottom = f.y + f.height;
        // Row 5 of 0..10 and 0..100: X halfway up, Y halfway along.
        let q = Point {
            x: f.x + f.width * 0.25,
            y: f.y + f.height * 0.25,
        };
        let (_, x, y) = layer_at(&geom, q).unwrap();
        assert!(!x.across() && y.across());
        assert!((along(&x, q) - 0.75).abs() < 1e-9);
        assert!((along(&y, q) - 0.25).abs() < 1e-9);
        // The labels under the frame are the Y axis, those beside it the X axis.
        let kind = |p| match geom.hit(p, 3.0, 20.0) {
            Hit::Axis(i) => Some(geom.axes[i].kind),
            _ => None,
        };
        let under = Point {
            x: f.x + f.width * 0.55,
            y: bottom + 12.0,
        };
        let beside = Point {
            x: f.x - 12.0,
            y: f.y + f.height * 0.55,
        };
        assert_eq!(kind(under), Some(AxisKind::Y));
        assert_eq!(kind(beside), Some(AxisKind::X));
        // Data shapes are neither placed nor read back.
        let l = &graph.layers[0];
        let data = exodus_model::Anchor::Data;
        assert!(crate::shapes::to_page(&graph, l, data, (5.0, 50.0)).is_none());
    }
}
