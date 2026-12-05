//! Where things are on a graph's page, for clicking: axes, data points, layer frames.
//!
//! The plot crate draws; this mirrors its placement (bottom and left axes on the frame edges,
//! points through the same [`AxisMap`]) so a click lands on what was drawn. Coordinates are
//! page points, origin top-left, y down, as in the graph's scene.

use ordinate_model::{Graph, PlotKind, Scale};
use ordinate_plot::{AxisMap, DataSource};
use ordinate_scene::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisKind {
    /// The bottom axis.
    X,
    /// The left axis.
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisGeom {
    pub layer: usize,
    pub kind: AxisKind,
    /// Start and end of the axis line on the page.
    pub a: Point,
    pub b: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointGeom {
    pub layer: usize,
    pub plot: usize,
    /// Row of the plot's columns.
    pub row: usize,
    pub at: Point,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FigureGeom {
    pub frames: Vec<Rect>,
    pub axes: Vec<AxisGeom>,
    pub points: Vec<PointGeom>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Point(usize),
    Axis(usize),
    Nothing,
}

/// The visible position of `v` on an axis, or `None` when it falls in a break or cannot be
/// shown on the scale.
fn along(map: &AxisMap, v: f64) -> Option<f64> {
    map.segs
        .iter()
        .find(|s| s.contains(map.scale, v))
        .and_then(|s| s.along(map.scale, v))
}

/// Geometry of every layer of `graph` whose axes are valid; a layer the plot crate cannot lay
/// out is left out (the plot crate reports it).
pub fn geometry(graph: &Graph, data: &dyn DataSource) -> FigureGeom {
    let mut g = FigureGeom::default();
    for (li, layer) in graph.layers.iter().enumerate() {
        let f = layer.frame;
        if !(f.width > 0.0 && f.height > 0.0) {
            continue;
        }
        let (Ok(xm), Ok(ym)) = (
            AxisMap::new(&layer.x, f.width),
            AxisMap::new(&layer.y, f.height),
        ) else {
            continue;
        };
        let frame = Rect {
            x: f.x,
            y: f.y,
            width: f.width,
            height: f.height,
        };
        g.frames.push(frame);
        let bottom = f.y + f.height;
        g.axes.push(AxisGeom {
            layer: li,
            kind: AxisKind::X,
            a: Point { x: f.x, y: bottom },
            b: Point {
                x: f.x + f.width,
                y: bottom,
            },
        });
        g.axes.push(AxisGeom {
            layer: li,
            kind: AxisKind::Y,
            a: Point { x: f.x, y: bottom },
            b: Point { x: f.x, y: f.y },
        });
        for (pi, plot) in layer.plots.iter().enumerate() {
            let Some(y) = data.values(&plot.y) else {
                continue;
            };
            let x: Vec<f64> = match &plot.x {
                Some(r) => match data.values(r) {
                    Some(v) => v.into_owned(),
                    None => continue,
                },
                None => (1..=y.len()).map(|i| i as f64).collect(),
            };
            let swap = plot.kind == PlotKind::Bar;
            for row in 0..x.len().min(y.len()) {
                let (dx, dy) = if swap {
                    (y[row], x[row])
                } else {
                    (x[row], y[row])
                };
                if ordinate_model::is_missing(dx) || ordinate_model::is_missing(dy) {
                    continue;
                }
                if let (Some(ax), Some(ay)) = (along(&xm, dx), along(&ym, dy)) {
                    g.points.push(PointGeom {
                        layer: li,
                        plot: pi,
                        row,
                        at: Point {
                            x: f.x + ax,
                            y: bottom - ay,
                        },
                    });
                }
            }
        }
    }
    g
}

fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (vx, vy) = (b.x - a.x, b.y - a.y);
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 0.0 {
        (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a.x + t * vx, a.y + t * vy);
    ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
}

impl FigureGeom {
    /// What is under `p`. `tol` is the reach in page points (a few screen points divided by the
    /// zoom). Points win over axes; among points the nearest wins. An axis also takes clicks on
    /// its tick labels: up to `labels` page points outside the frame.
    pub fn hit(&self, p: Point, tol: f64, labels: f64) -> Hit {
        let near = self
            .points
            .iter()
            .enumerate()
            .map(|(i, q)| (i, ((q.at.x - p.x).powi(2) + (q.at.y - p.y).powi(2)).sqrt()))
            .filter(|(_, d)| *d <= tol)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = near {
            return Hit::Point(i);
        }
        let mut best: Option<(usize, f64)> = None;
        for (i, ax) in self.axes.iter().enumerate() {
            let d = dist_to_segment(p, ax.a, ax.b);
            // The label band lies outside the frame: below the x axis, left of the y axis.
            let in_band = match ax.kind {
                AxisKind::X => {
                    p.x >= ax.a.x - tol
                        && p.x <= ax.b.x + tol
                        && p.y >= ax.a.y
                        && p.y <= ax.a.y + labels
                }
                AxisKind::Y => {
                    p.y >= ax.b.y - tol
                        && p.y <= ax.a.y + tol
                        && p.x <= ax.a.x
                        && p.x >= ax.a.x - labels
                }
            };
            let d = if in_band { d.min(tol) } else { d };
            if d <= tol && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map_or(Hit::Nothing, |(i, _)| Hit::Axis(i))
    }

    /// Indices of the points inside `r`.
    pub fn points_in(&self, r: Rect) -> Vec<usize> {
        let (x0, x1) = (r.x.min(r.x + r.width), r.x.max(r.x + r.width));
        let (y0, y1) = (r.y.min(r.y + r.height), r.y.max(r.y + r.height));
        self.points
            .iter()
            .enumerate()
            .filter(|(_, q)| q.at.x >= x0 && q.at.x <= x1 && q.at.y >= y0 && q.at.y <= y1)
            .map(|(i, _)| i)
            .collect()
    }
}

/// Where a page sits in the window: page point times `scale` plus the offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

impl Placement {
    /// The page `w` x `h` fitted into `area` with `margin` all round, centred.
    pub fn fit(w: f64, h: f64, area: Rect, margin: f64) -> Placement {
        let (w, h) = (w.max(1.0), h.max(1.0));
        let scale = ((area.width - 2.0 * margin) / w)
            .min((area.height - 2.0 * margin) / h)
            .max(0.01);
        Placement {
            scale,
            x: area.x + (area.width - w * scale) / 2.0,
            y: area.y + (area.height - h * scale) / 2.0,
        }
    }

    pub fn to_screen(self, p: Point) -> Point {
        Point {
            x: p.x * self.scale + self.x,
            y: p.y * self.scale + self.y,
        }
    }

    pub fn to_page(self, p: Point) -> Point {
        Point {
            x: (p.x - self.x) / self.scale,
            y: (p.y - self.y) / self.scale,
        }
    }
}

/// The scale names the inspector offers, and which one is active.
pub fn scale_name(s: Scale) -> &'static str {
    match s {
        Scale::Linear => "Linear",
        Scale::Log10 => "Log\u{2081}\u{2080}",
        Scale::Ln => "Ln",
        Scale::Log2 => "Log\u{2082}",
        Scale::Reciprocal => "1/x",
        Scale::Probability => "Probability",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ordinate_model::{
        Axis, AxisBreak, Column, ColumnData, ColumnRef, Folder, Layer, Plot, Project,
        Rect as MRect, Window, Workbook, Worksheet,
    };
    use ordinate_plot::ProjectData;

    pub fn col(name: &str, v: Vec<f64>) -> Column {
        Column {
            name: name.to_string(),
            data: ColumnData::Numeric(v),
            ..Column::default()
        }
    }

    pub fn cref(c: &str) -> ColumnRef {
        ColumnRef {
            book: "Book1".into(),
            sheet: "Sheet1".into(),
            column: c.into(),
        }
    }

    /// One layer, frame (100, 50) 400 x 300, x 0..10, y 0..100, points (i, 10 i) for i 0..=10.
    pub fn sample() -> (Project, Graph) {
        let book = Workbook {
            name: "Book1".into(),
            label: String::new(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    col("A", (0..=10).map(f64::from).collect()),
                    col("B", (0..=10).map(|i| f64::from(i) * 10.0).collect()),
                ],
            }],
        };
        let graph = Graph {
            name: "Graph1".into(),
            label: String::new(),
            width: 600.0,
            height: 400.0,
            layers: vec![Layer {
                frame: MRect {
                    x: 100.0,
                    y: 50.0,
                    width: 400.0,
                    height: 300.0,
                },
                x: Axis {
                    from: 0.0,
                    to: 10.0,
                    ..Axis::default()
                },
                y: Axis {
                    from: 0.0,
                    to: 100.0,
                    ..Axis::default()
                },
                plots: vec![Plot {
                    kind: PlotKind::Scatter,
                    x: Some(cref("A")),
                    y: cref("B"),
                    ..Plot::default()
                }],
                texts: Vec::new(),
                legend: None,
            }],
        };
        let project = Project {
            version: None,
            description: String::new(),
            root: Folder {
                name: String::new(),
                windows: vec![Window::Workbook(book), Window::Graph(graph.clone())],
                folders: Vec::new(),
            },
        };
        (project, graph)
    }

    #[test]
    fn points_land_where_the_axes_put_them() {
        let (project, graph) = sample();
        let g = geometry(&graph, &ProjectData::from_project(&project));
        assert_eq!(g.points.len(), 11);
        let p5 = g.points[5];
        assert_eq!(p5.row, 5);
        assert!((p5.at.x - 300.0).abs() < 1e-9);
        assert!((p5.at.y - 200.0).abs() < 1e-9);
        assert_eq!(g.axes.len(), 2);
        assert_eq!(g.axes[0].a, Point { x: 100.0, y: 350.0 });
        assert_eq!(g.axes[1].b, Point { x: 100.0, y: 50.0 });
    }

    #[test]
    fn a_click_finds_the_nearest_point_then_an_axis() {
        let (project, graph) = sample();
        let g = geometry(&graph, &ProjectData::from_project(&project));
        assert_eq!(
            g.hit(Point { x: 302.0, y: 199.0 }, 5.0, 20.0),
            Hit::Point(5)
        );
        // On the bottom axis, between points 2 and 3 (x 180 and 220, y 290 and 260).
        assert_eq!(g.hit(Point { x: 200.0, y: 351.0 }, 5.0, 20.0), Hit::Axis(0));
        // On its tick labels, below the frame.
        assert_eq!(g.hit(Point { x: 260.0, y: 365.0 }, 5.0, 20.0), Hit::Axis(0));
        // Left of the y axis, on its labels.
        assert_eq!(g.hit(Point { x: 85.0, y: 120.0 }, 5.0, 20.0), Hit::Axis(1));
        assert_eq!(g.hit(Point { x: 300.0, y: 100.0 }, 5.0, 20.0), Hit::Nothing);
        // The corner point (0, 0) sits on both axes; the point wins.
        assert_eq!(
            g.hit(Point { x: 100.0, y: 350.0 }, 5.0, 20.0),
            Hit::Point(0)
        );
    }

    #[test]
    fn a_rubber_band_collects_points() {
        let (project, graph) = sample();
        let g = geometry(&graph, &ProjectData::from_project(&project));
        let r = Rect {
            x: 250.0,
            y: 120.0,
            width: 100.0,
            height: 150.0,
        };
        let rows: Vec<usize> = g.points_in(r).iter().map(|&i| g.points[i].row).collect();
        assert_eq!(rows, vec![4, 5, 6]);
    }

    #[test]
    fn points_in_a_break_are_not_clickable() {
        let (project, mut graph) = sample();
        graph.layers[0].x.breaks = vec![AxisBreak {
            from: 4.5,
            to: 5.5,
            position: 0.5,
        }];
        let g = geometry(&graph, &ProjectData::from_project(&project));
        assert!(g.points.iter().all(|p| p.row != 5));
        assert_eq!(g.points.len(), 10);
    }

    #[test]
    fn placement_round_trips() {
        let area = Rect {
            x: 240.0,
            y: 40.0,
            width: 900.0,
            height: 600.0,
        };
        let pl = Placement::fit(600.0, 400.0, area, 24.0);
        let p = Point { x: 123.0, y: 45.0 };
        let q = pl.to_page(pl.to_screen(p));
        assert!((q.x - p.x).abs() < 1e-9 && (q.y - p.y).abs() < 1e-9);
        assert!((pl.scale - (552.0 / 400.0)).abs() < 1e-9);
    }
}
