//! Where things are on a graph's page, for clicking: axes, data points, layer frames.
//!
//! The plot crate reports its sample coordinates while it draws. This module
//! adds the axis and legend targets and the placement of the page in the pane.

#[cfg(test)]
use exodus_model::PlotKind;
use exodus_model::{Graph, Scale};
use exodus_plot::{AxisMap, DataSource};
use exodus_scene::{Item, TextMetrics, TextRun};
use exodus_scene::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

impl AxisGeom {
    /// The line runs along the page. Not the same as being the X axis: a layer may have its
    /// axes exchanged.
    pub fn across(&self) -> bool {
        (self.b.x - self.a.x).abs() > (self.b.y - self.a.y).abs()
    }
}

/// Said for a click on the right Y axis a layer has with a scale of its own.
pub const RIGHT_Y_AXIS: &str = "The right Y axis of this layer has a scale of its own and cannot \
    be edited yet. The left axis and the style of its plots can.";
/// Why a plot of that axis stays.
pub const RIGHT_Y_KEPT: &str =
    "A plot of the right Y axis cannot be hidden or removed: that axis cannot be edited yet.";

/// Whether page point `p` is on such an axis or its tick labels.
pub fn on_right_axis(graph: &Graph, p: Point) -> bool {
    graph.layers.iter().any(|l| {
        let (right, f) = (l.frame.x + l.frame.width, l.frame);
        l.right_y.is_some()
            && (right - 4.0..=right + 40.0).contains(&p.x)
            && (f.y..=f.y + f.height).contains(&p.y)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointGeom {
    pub layer: usize,
    pub plot: usize,
    /// Row of the plot's columns.
    pub row: usize,
    pub at: Point,
}

/// The drawn line of a plot that has one, through its visible points in row order.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveGeom {
    pub layer: usize,
    pub plot: usize,
    pub at: Vec<Point>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FigureGeom {
    pub frames: Vec<Rect>,
    pub axes: Vec<AxisGeom>,
    pub points: Vec<PointGeom>,
    pub curves: Vec<CurveGeom>,
    /// Legend entries: layer, plot and the page rectangle of the sample and its text.
    pub legend: Vec<(usize, usize, Rect)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hit {
    Point(usize),
    Axis(usize),
    /// A plot as a whole: its line or its legend entry (layer, plot).
    Plot(usize, usize),
    Nothing,
}

/// Collect the coordinates from exactly the layout displayed. Two samples
/// either side of a gap, a mask or a break do not make a clickable segment.
pub fn layout(
    graph: &Graph,
    data: &dyn DataSource,
    metrics: &dyn TextMetrics,
) -> (
    Result<exodus_plot::Layout, exodus_plot::PlotError>,
    FigureGeom,
) {
    let mut g = FigureGeom::default();
    // A layout page has no axes to hit.
    let axes = if graph.layout.is_some() {
        &[]
    } else {
        graph.layers.as_slice()
    };
    for (li, layer) in axes.iter().enumerate() {
        let f = layer.frame;
        if !(f.width > 0.0 && f.height > 0.0) {
            continue;
        }
        let (Ok(_), Ok(_)) = (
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
        // A 3D box has no flat axes to click.
        if layer.space.is_some() {
            continue;
        }
        let bottom = f.y + f.height;
        let corner = Point { x: f.x, y: bottom };
        let right = Point {
            x: f.x + f.width,
            y: bottom,
        };
        let top = Point { x: f.x, y: f.y };
        // With X and Y exchanged the X axis runs up the frame and the Y axis along it.
        let (x_end, y_end) = if layer.exchanged {
            (top, right)
        } else {
            (right, top)
        };
        for (kind, b) in [(AxisKind::X, x_end), (AxisKind::Y, y_end)] {
            g.axes.push(AxisGeom {
                layer: li,
                kind,
                a: corner,
                b,
            });
        }
    }
    let mut continuing = false;
    let result = exodus_plot::layout_with_samples(graph, data, metrics, &mut |s| {
        if s.connected
            && let Some(prev) = g.points.last()
        {
            if !continuing {
                g.curves.push(CurveGeom {
                    layer: s.layer,
                    plot: s.plot,
                    at: vec![prev.at, s.at],
                });
            } else if let Some(last) = g.curves.last_mut() {
                last.at.push(s.at)
            }
        }
        continuing = s.connected;
        g.points.push(PointGeom {
            layer: s.layer,
            plot: s.plot,
            row: s.row,
            at: s.at,
        });
    });
    (result, g)
}

#[cfg(test)]
pub fn geometry(graph: &Graph, data: &dyn DataSource) -> FigureGeom {
    layout(graph, data, &exodus_scene::ApproxMetrics).1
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
    /// zoom). A click right on the axis stroke beats an adjacent curve. A point
    /// on the axis still wins. Tick labels extend the hit area outside the frame.
    pub fn hit(&self, p: Point, tol: f64, labels: f64) -> Hit {
        let near = self
            .points
            .iter()
            .enumerate()
            .map(|(i, q)| (i, ((q.at.x - p.x).powi(2) + (q.at.y - p.y).powi(2)).sqrt()))
            .filter(|(_, d)| *d <= tol)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // In small windows the six-point picking radius can cover several
        // traces at the edge. Keep the actual axis accessible at every zoom.
        let stroke = tol / 4.;
        if near.is_none_or(|(_, d)| d > stroke)
            && let Some((i, _)) = self
                .axes
                .iter()
                .enumerate()
                .map(|(i, a)| (i, dist_to_segment(p, a.a, a.b)))
                .filter(|&(_, d)| d <= stroke)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Hit::Axis(i);
        }
        if let Some((i, _)) = near {
            return Hit::Point(i);
        }
        if let Some(&(l, k, _)) = self.legend.iter().find(|(_, _, r)| {
            p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height
        }) {
            return Hit::Plot(l, k);
        }
        let on_curve = self
            .curves
            .iter()
            .filter_map(|c| {
                let d =
                    c.at.windows(2)
                        .map(|w| dist_to_segment(p, w[0], w[1]))
                        .fold(f64::INFINITY, f64::min);
                (d <= tol).then_some((c.layer, c.plot, d))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((l, k, _)) = on_curve {
            return Hit::Plot(l, k);
        }
        let mut best: Option<(usize, f64)> = None;
        for (i, ax) in self.axes.iter().enumerate() {
            let d = dist_to_segment(p, ax.a, ax.b);
            // The label band lies outside the frame: below the x axis, left of the y axis.
            let in_band = if ax.across() {
                p.x >= ax.a.x - tol
                    && p.x <= ax.b.x + tol
                    && p.y >= ax.a.y
                    && p.y <= ax.a.y + labels
            } else {
                p.y >= ax.b.y - tol
                    && p.y <= ax.a.y + tol
                    && p.x <= ax.a.x
                    && p.x >= ax.a.x - labels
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

/// Smallest and largest zoom of a page, as screen points per page point.
pub const MIN_ZOOM: f64 = 0.1;
pub const MAX_ZOOM: f64 = 16.0;

impl Placement {
    /// Zoomed by `factor` around screen point `p`: the page point under `p` stays under it.
    /// The zoom stays between [`MIN_ZOOM`] and [`MAX_ZOOM`].
    pub fn zoom_at(self, p: Point, factor: f64) -> Placement {
        if !(factor.is_finite() && factor > 0.0) {
            return self;
        }
        let s = (self.scale * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = s / self.scale;
        Placement {
            scale: s,
            x: p.x - (p.x - self.x) * k,
            y: p.y - (p.y - self.y) * k,
        }
    }

    pub fn pan(self, dx: f64, dy: f64) -> Placement {
        Placement {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    /// Moved so that at least `keep` points of the `w` x `h` page stay inside `area` on each
    /// axis (all of it when it is smaller): a pan never loses the page.
    pub fn keep_in(self, w: f64, h: f64, area: Rect, keep: f64) -> Placement {
        let fit = |pos: f64, len: f64, a0: f64, alen: f64| {
            let k = keep.min(len).min(alen);
            pos.clamp(a0 + k - len, a0 + alen - k)
        };
        Placement {
            x: fit(self.x, w * self.scale, area.x, area.width),
            y: fit(self.y, h * self.scale, area.y, area.height),
            ..self
        }
    }
}

/// A zoom the person chose, kept apart from the pane's size: the page centre's offset from the
/// body centre and the scale. Resizing the pane keeps what is in the middle in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub scale: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Zoom {
    pub fn of(pl: Placement, w: f64, h: f64, body: Rect) -> Zoom {
        Zoom {
            scale: pl.scale,
            dx: pl.x + w * pl.scale / 2.0 - (body.x + body.width / 2.0),
            dy: pl.y + h * pl.scale / 2.0 - (body.y + body.height / 2.0),
        }
    }

    pub fn placement(self, w: f64, h: f64, body: Rect) -> Placement {
        Placement {
            scale: self.scale,
            x: body.x + body.width / 2.0 + self.dx - w * self.scale / 2.0,
            y: body.y + body.height / 2.0 + self.dy - h * self.scale / 2.0,
        }
    }
}

/// `title` with `%(?X)` and `%(?Y)` replaced by the layer's first plot's column long name (or
/// short name) and units, as the plot crate draws it. A tag that cannot be resolved stays.
pub fn resolve_title(graph: &Graph, layer: usize, title: &str, data: &dyn DataSource) -> String {
    let first = graph.layers.get(layer).and_then(|l| l.plots.first());
    let mut out = exodus_plot::resolve_axis_options(
        title,
        first.and_then(|p| p.x.as_ref()),
        first.map(|p| &p.y),
        data,
    );
    for (tag, which) in [("%(?X)", 0usize), ("%(?Y)", 1)] {
        if !out.contains(tag) {
            continue;
        }
        if let Some(c) = first.and_then(|p| p.cells.as_ref()) {
            let t = if which == 0 { &c.titles.0 } else { &c.titles.1 };
            out = out.replace(tag, t);
            continue;
        }
        let r = first.and_then(|p| {
            if which == 0 {
                p.x.clone()
            } else {
                Some(p.y.clone())
            }
        });
        let name = r.as_ref().and_then(|r| {
            data.values(r)?;
            let mut n = data.label(r).unwrap_or_else(|| r.column.clone());
            if let Some(u) = data.units(r) {
                n = if u.starts_with('(') && u.ends_with(')') {
                    format!("{n} {u}")
                } else {
                    format!("{n} ({u})")
                };
            }
            Some(n)
        });
        if let Some(n) = name {
            out = out.replace(tag, &n);
        }
    }
    out
}

/// Where the text `runs` (an axis title as drawn) sits in `items`: the page rectangle around
/// the first text item with the same characters. Rotation by 90 degrees swaps the sides.
pub fn find_text(items: &[Item], runs: &[TextRun], m: &dyn TextMetrics) -> Option<Rect> {
    let want: String = runs.iter().map(|r| r.text.as_str()).collect();
    if want.trim().is_empty() {
        return None;
    }
    items.iter().find_map(|it| {
        let Item::Text {
            at,
            runs,
            h,
            v,
            rotation,
        } = it
        else {
            return None;
        };
        let got: String = runs.iter().map(|r| r.text.as_str()).collect();
        if got != want {
            return None;
        }
        let w: f64 = runs.iter().map(|r| m.width(r)).sum();
        let asc = runs.iter().map(|r| m.ascent(r)).fold(0.0, f64::max);
        let desc = runs.iter().map(|r| m.descent(r)).fold(0.0, f64::max);
        let x0 = match h {
            exodus_scene::HAlign::Left => 0.0,
            exodus_scene::HAlign::Center => -w / 2.0,
            exodus_scene::HAlign::Right => -w,
        };
        let top = match v {
            exodus_scene::VAlign::Top => 0.0,
            exodus_scene::VAlign::Baseline => -asc,
            exodus_scene::VAlign::Middle => -(asc + desc) / 2.0,
            exodus_scene::VAlign::Bottom => -(asc + desc),
        };
        let upright = Rect {
            x: x0,
            y: top,
            width: w,
            height: asc + desc,
        };
        // Counter-clockwise in degrees around `at`, y down: turn the four corners.
        let (sn, cs) = (-rotation.to_radians()).sin_cos();
        let corners = [
            (upright.x, upright.y),
            (upright.x + w, upright.y),
            (upright.x, upright.y + upright.height),
            (upright.x + w, upright.y + upright.height),
        ]
        .map(|(x, y)| (at.x + x * cs - y * sn, at.y + x * sn + y * cs));
        let xs = corners.map(|c| c.0);
        let ys = corners.map(|c| c.1);
        let (x0, x1) = (
            xs.iter().copied().fold(f64::MAX, f64::min),
            xs.iter().copied().fold(f64::MIN, f64::max),
        );
        let (y0, y1) = (
            ys.iter().copied().fold(f64::MAX, f64::min),
            ys.iter().copied().fold(f64::MIN, f64::max),
        );
        Some(Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    })
}

/// Where the legend entries of `graph` are on its page: the text of each entry as the plot
/// crate draws it (a left-aligned, vertically centred, unrotated run), widened to the left
/// over its line sample. `labels` names each plot as its legend does.
pub fn legend_entries(
    graph: &Graph,
    items: &[Item],
    labels: &dyn Fn(&exodus_model::Plot) -> String,
    m: &dyn TextMetrics,
) -> Vec<(usize, usize, Rect)> {
    let texts: Vec<Item> = items
        .iter()
        .filter(|it| {
            matches!(it, Item::Text { h: exodus_scene::HAlign::Left, v: exodus_scene::VAlign::Middle, rotation, .. } if *rotation == 0.0)
        })
        .cloned()
        .collect();
    let mut out = Vec::new();
    for (li, layer) in graph.layers.iter().enumerate() {
        let Some(lg) = &layer.legend else { continue };
        for (pi, plot) in layer.plots.iter().enumerate() {
            let listed = lg.text.trim().is_empty()
                || lg.text.contains(&format!("\\l({})", pi + 1))
                || lg.text.contains(&format!("\\L({})", pi + 1));
            if !listed {
                continue;
            }
            let run = TextRun {
                text: labels(plot),
                ..crate::paint::sans("", 10.0, false, exodus_scene::Color::BLACK)
            };
            if let Some(r) = find_text(&texts, &[run], m) {
                let sample = 2.5 * r.height;
                out.push((
                    li,
                    pi,
                    Rect {
                        x: r.x - sample,
                        y: r.y - 1.0,
                        width: r.width + sample,
                        height: r.height + 2.0,
                    },
                ));
            }
        }
    }
    out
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
    use exodus_model::{
        Axis, AxisBreak, Column, ColumnData, ColumnRef, Folder, Layer, Plot, Project,
        Rect as MRect, Window, Workbook, Worksheet,
    };
    use exodus_plot::ProjectData;

    /// A page fitted into a pane touches the pane on its width (wide page) or height (tall
    /// page) with the margin to spare, both on the touching axis, and is centred.
    #[test]
    fn the_fit_touches_the_pane_on_one_side() {
        let m = crate::layout::PAGE_MARGIN;
        for (w, h) in [
            (1020.0, 453.0),
            (453.0, 1020.0),
            (600.0, 600.0),
            (1584.0, 504.0),
        ] {
            for (pw, ph) in [
                (420.0, 362.0),
                (449.0, 289.0),
                (1238.0, 802.0),
                (200.0, 600.0),
            ] {
                let area = Rect {
                    x: 241.0,
                    y: 72.0,
                    width: pw,
                    height: ph,
                };
                let f = Placement::fit(w, h, area, m);
                let gaps = [
                    f.x - area.x,
                    area.x + pw - f.x - w * f.scale,
                    f.y - area.y,
                    area.y + ph - f.y - h * f.scale,
                ];
                let wide_side = (gaps[0] - m).abs() < 1.0 && (gaps[1] - m).abs() < 1.0;
                let tall_side = (gaps[2] - m).abs() < 1.0 && (gaps[3] - m).abs() < 1.0;
                assert!(wide_side || tall_side, "{w}x{h} in {pw}x{ph}: {gaps:?}");
                assert!(gaps.iter().all(|g| *g > m - 1.0), "{gaps:?}");
                assert!((gaps[0] - gaps[1]).abs() < 1.0 && (gaps[2] - gaps[3]).abs() < 1.0);
            }
        }
    }

    pub fn col(name: &str, v: Vec<f64>) -> Column {
        Column {
            name: name.to_string(),
            data: ColumnData::Numeric(v),
            ..Column::default()
        }
    }

    pub fn cref(c: &str) -> ColumnRef {
        ColumnRef {
            book_id: exodus_model::WindowId(1),
            book: "Book1".into(),
            sheet: "Sheet1".into(),
            column: c.into(),
        }
    }

    /// One layer, frame (100, 50) 400 x 300, x 0..10, y 0..100, points (i, 10 i) for i 0..=10.
    pub fn sample() -> (Project, Graph) {
        let book = Workbook {
            id: exodus_model::WindowId(1),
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
            id: exodus_model::WindowId(2),
            name: "Graph1".into(),
            label: String::new(),
            width: 600.0,
            height: 400.0,
            layers: vec![Layer {
                right_y: None,
                exchanged: false,
                link: None,
                space: None,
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
                shapes: Vec::new(),
                pictures: Vec::new(),
                tables: Vec::new(),
                polar: None,
                color_scale: None,
            }],
            layout: None,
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
    fn screen_samples_keep_original_rows_offsets_and_gaps_without_altering_the_scene() {
        let (mut project, mut graph) = sample();
        let Window::Workbook(b) = &mut project.root.windows[0] else {
            unreachable!()
        };
        b.sheets[0].columns[1].mask = exodus_model::Mask::new(vec![4]);
        let plot = &mut graph.layers[0].plots[0];
        plot.kind = PlotKind::Line;
        plot.rows = Some((2, 8));
        plot.y_offset = 10.;
        let data = ProjectData::from_project(&project);
        let m = exodus_scene::ApproxMetrics;
        let (observed, geom) = layout(&graph, &data, &m);
        assert_eq!(
            observed.unwrap().scene,
            exodus_plot::layout_with_warnings(&graph, &data, &m)
                .unwrap()
                .scene
        );
        assert_eq!(
            geom.points.iter().map(|p| p.row).collect::<Vec<_>>(),
            [2, 3, 5, 6, 7]
        );
        assert_eq!(geom.curves.len(), 2);
        assert!((geom.points[2].at.y - 170.).abs() < 1e-8);
        assert_eq!(geom.hit(Point { x: 260., y: 200. }, 5., 10.), Hit::Nothing);
    }

    #[test]
    fn a_right_axis_of_the_layer_is_found_and_its_plots_stay() {
        let (_, mut graph) = sample();
        let at = Point { x: 510.0, y: 200.0 };
        assert!(!on_right_axis(&graph, at));
        graph.layers[0].right_y = Some(Box::default());
        assert!(on_right_axis(&graph, at));
        assert!(!on_right_axis(&graph, Point { x: 300.0, y: 200.0 }));
        let mut plot = graph.layers[0].plots[0].clone();
        plot.style.right_y = true;
        let here = crate::plotstyle::Where {
            file: true,
            layer: &graph.layers[0],
            index: 0,
            fits: false,
        };
        use crate::plotstyle::{Prop, refusal};
        assert_eq!(
            refusal(Prop::Hide, &here, &plot).as_deref(),
            Some(RIGHT_Y_KEPT)
        );
        assert_eq!(refusal(Prop::Color, &here, &plot), None);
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
        // Zoomed out, the nearest sample is inside the picking radius but
        // three points past the axis stroke.
        assert_eq!(g.hit(Point { x: 100., y: 347. }, 6., 20.), Hit::Axis(1));
        // The corner point (0, 0) sits on both axes; the point wins.
        assert_eq!(
            g.hit(Point { x: 100.0, y: 350.0 }, 5.0, 20.0),
            Hit::Point(0)
        );
    }

    #[test]
    fn a_line_and_its_legend_entry_select_the_plot() {
        let (project, mut graph) = sample();
        graph.layers[0].plots[0].kind = PlotKind::Line;
        let mut g = geometry(&graph, &ProjectData::from_project(&project));
        // Between two vertices (points 4 and 5 at (260, 230) and (300, 200)) the line is hit.
        assert_eq!(g.curves.len(), 1);
        assert_eq!(
            g.hit(Point { x: 281.0, y: 215.0 }, 5.0, 20.0),
            Hit::Plot(0, 0)
        );
        assert_eq!(g.hit(Point { x: 300.0, y: 100.0 }, 5.0, 20.0), Hit::Nothing);
        // A legend entry wins over what lies under it.
        g.legend.push((
            0,
            0,
            Rect {
                x: 290.0,
                y: 90.0,
                width: 40.0,
                height: 20.0,
            },
        ));
        assert_eq!(
            g.hit(Point { x: 300.0, y: 100.0 }, 5.0, 20.0),
            Hit::Plot(0, 0)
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
            ..AxisBreak::default()
        }];
        let g = geometry(&graph, &ProjectData::from_project(&project));
        assert!(g.points.iter().all(|p| p.row != 5));
        assert_eq!(g.points.len(), 10);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        let area = Rect {
            x: 240.0,
            y: 40.0,
            width: 900.0,
            height: 600.0,
        };
        let pl = Placement::fit(600.0, 400.0, area, 24.0);
        let at = Point { x: 500.0, y: 300.0 };
        let page = pl.to_page(at);
        let z = pl.zoom_at(at, 2.0);
        assert!((z.scale - 2.0 * pl.scale).abs() < 1e-12);
        let back = z.to_screen(page);
        assert!((back.x - at.x).abs() < 1e-9 && (back.y - at.y).abs() < 1e-9);
        // Limits hold, and the pointer still holds its page point at the limit.
        let far = pl.zoom_at(at, 1e9);
        assert_eq!(far.scale, MAX_ZOOM);
        let back = far.to_screen(page);
        assert!((back.x - at.x).abs() < 1e-6);
        assert_eq!(pl.zoom_at(at, 1e-9).scale, MIN_ZOOM);
        assert_eq!(pl.zoom_at(at, f64::NAN), pl);
        // A pane resize keeps the zoom and the centre offset.
        let zm = Zoom::of(z, 600.0, 400.0, area);
        let again = zm.placement(600.0, 400.0, area);
        assert!((again.x - z.x).abs() < 1e-9 && (again.y - z.y).abs() < 1e-9);
    }

    #[test]
    fn panning_never_loses_the_page() {
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let pl = Placement {
            scale: 2.0,
            x: 0.0,
            y: 0.0,
        };
        let gone = pl.pan(-5000.0, 9000.0).keep_in(600.0, 400.0, area, 40.0);
        // The page is 1200 x 800 on screen: 40 of it stays at the left and at the bottom.
        assert_eq!(gone.x, 40.0 - 1200.0);
        assert_eq!(gone.y, 600.0 - 40.0);
        let near = pl.pan(10.0, 10.0).keep_in(600.0, 400.0, area, 40.0);
        assert_eq!((near.x, near.y), (10.0, 10.0));
    }

    #[test]
    fn titles_resolve_column_tags() {
        let (mut project, mut graph) = sample();
        if let Window::Workbook(b) = &mut project.root.windows[0] {
            b.sheets[0].columns[0].long_name = "Time".into();
            b.sheets[0].columns[0].units = "ns".into();
        }
        graph.layers[0].x.title = "%(?X)".into();
        let data = ProjectData::from_project(&project);
        assert_eq!(resolve_title(&graph, 0, "%(?X)", &data), "Time (ns)");
        assert_eq!(
            resolve_title(&graph, 0, "%(?Y) of %(?X)", &data),
            "B of Time (ns)"
        );
        assert_eq!(resolve_title(&graph, 3, "%(?X)", &data), "%(?X)");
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
