//! The link between the marks a scientist can see and the cells that supplied
//! them. Names, colours, legend order and annotated temperatures are display
//! hints only. Edits always take the actual graph, layer and plot index.
use crate::figure::{FigureGeom, PointGeom};
use crate::selection::Selection;
use crate::sidebar::title_text;
use crate::view::Viewer;
use exodus_model::{
    Cell, Column, ColumnData, ColumnRef, Graph, Layer, Plot, PlotKind, Window, WindowId, Worksheet,
};
use exodus_scene::Point;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord, Hash)]
pub struct Key {
    pub layer: usize,
    pub plot: usize,
}

impl From<&PointGeom> for Key {
    fn from(q: &PointGeom) -> Self {
        Self {
            layer: q.layer,
            plot: q.plot,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ColumnAt {
    pub book: usize,
    pub sheet: usize,
    pub col: usize,
}

/// X and Y may belong to different sheets. An absent X means that
/// Origin supplied an implicit row coordinate. An unresolved X is an error.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pair {
    pub x: Option<ColumnAt>,
    pub y: ColumnAt,
}

#[derive(Clone, Debug)]
pub struct Trace {
    pub key: Key,
    pub label: String,
    pub pair: Result<Pair, &'static str>,
    pub points: Range<usize>,
    pub valid: Option<usize>,
    /// Normalised page positions, at most two vertices per pixel of the key.
    pub mini: Vec<Point>,
    pub annotated: bool,
}

#[derive(Default)]
pub struct Traces {
    pub serial: u64,
    pub items: Vec<Trace>,
    pub graph: Option<WindowId>,
    pub picked: Option<Key>,
    pub sample: Option<usize>,
    pub offset: f64,
    pub dock_scroll: f64,
    pub extra: usize,
    pub extra_scroll: f64,
    pub return_to: Option<(WindowId, WindowId)>,
    pub details: bool,
    pub advanced: bool,
    pub palette: bool,
}

/// Ambiguity is a real failure to link. Silently using the first same-named
/// book, the first sheet or the column next to Y can send edits elsewhere.
fn unique<T>(mut choices: impl Iterator<Item = T>) -> Option<T> {
    let candidate = choices.next()?;
    choices.next().is_none().then_some(candidate)
}

pub fn numeric(col: &Column, row: usize) -> Option<f64> {
    let v = match &col.data {
        ColumnData::Numeric(v) => *v.get(row)?,
        ColumnData::Mixed(v) => match v.get(row)? {
            Cell::Number(n) => *n,
            _ => return None,
        },
        ColumnData::Text(_) => return None,
    };
    (v.is_finite() && !exodus_model::is_missing(v)).then_some(v)
}

fn mini(points: &[PointGeom]) -> Vec<Point> {
    if points.is_empty() {
        return vec![];
    }
    let (mut x0, mut x1, mut y0, mut y1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for q in points {
        x0 = x0.min(q.at.x);
        x1 = x1.max(q.at.x);
        y0 = y0.min(q.at.y);
        y1 = y1.max(q.at.y)
    }
    let mut out = Vec::new();
    let push = |p: Point, out: &mut Vec<Point>| {
        out.push(Point {
            x: if x1 > x0 { (p.x - x0) / (x1 - x0) } else { 0.5 },
            y: if y1 > y0 { (p.y - y0) / (y1 - y0) } else { 0.5 },
        })
    };
    // Preserve narrow peaks and their order even for a million-point plot.
    // Buckets are in acquisition order, so loops are not sorted away.
    for group in points.chunks(points.len().div_ceil(58)) {
        let (mut lo, mut hi) = (0, 0);
        for (i, p) in group.iter().enumerate() {
            if p.at.y < group[lo].at.y {
                lo = i
            }
            if p.at.y > group[hi].at.y {
                hi = i
            }
        }
        push(group[lo.min(hi)].at, &mut out);
        if hi != lo {
            push(group[lo.max(hi)].at, &mut out)
        }
    }
    out
}

/// A common Origin convention places a column of free text beside a stack
/// of spectra. Only use it when the whole stack matches unambiguously. This
/// is never used to resolve the columns or to order worksheet rows.
fn annotate(layer: &Layer, items: &mut [Trace], geom: &FigureGeom) {
    let frame = layer.frame;
    if items.len() < 2
        || items.len() != layer.texts.len()
        || layer.legend.is_some()
        || frame.width <= 0.
        || frame.height <= 0.
        || layer.plots.iter().any(|p| {
            !matches!(
                p.kind,
                PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area
            )
        })
    {
        return;
    }
    let x = layer.texts[0].x;
    if !(0.0..=1.0).contains(&x)
        || layer.texts.iter().any(|t| {
            t.rotation != 0.
                || t.text.trim().is_empty()
                || t.text.contains(['\n', '%'])
                || t.text.chars().count() > 40
                || (t.x - x).abs() > 0.035
                || !(0.0..1.0).contains(&t.y)
        })
    {
        return;
    }
    let at_x = frame.x + frame.width * x;
    let mut heights = Vec::new();
    for (i, s) in items.iter().enumerate() {
        let pts = &geom.points[s.points.clone()];
        let Some(q) = pts
            .iter()
            .min_by(|a, b| (a.at.x - at_x).abs().total_cmp(&(b.at.x - at_x).abs()))
        else {
            return;
        };
        if (q.at.x - at_x).abs() > frame.width * 0.025 {
            return;
        }
        heights.push((q.at.y, i));
    }
    heights.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut texts: Vec<_> = layer.texts.iter().collect();
    texts.sort_by(|a, b| a.y.total_cmp(&b.y));
    for (i, &(y, _)) in heights.iter().enumerate() {
        let gap = |j: usize| heights.get(j).map_or(f64::INFINITY, |s| (y - s.0).abs());
        let spacing = gap(i.wrapping_sub(1)).min(gap(i + 1));
        let ty = frame.y + texts[i].y * frame.height + texts[i].size * 1.05;
        if spacing < frame.height * 0.025
            || (y - ty).abs() > (spacing * 0.53).min(frame.height * 0.11)
        {
            return;
        }
    }
    for (t, &(_, i)) in texts.iter().zip(&heights) {
        items[i].label = title_text(&t.text);
        items[i].annotated = true;
    }
    items.sort_by_key(|s| heights.iter().position(|&(_, i)| i == s.key.plot));
}

fn series(
    graph: &Graph,
    geom: &FigureGeom,
    resolve: impl Fn(&Plot) -> Result<Pair, &'static str>,
) -> Vec<Trace> {
    let mut ranges = std::collections::BTreeMap::new();
    for (i, s) in geom.points.iter().enumerate() {
        ranges.entry(Key::from(s)).or_insert(i..i).end = i + 1;
    }
    let mut out = Vec::new();
    for (layer, l) in graph.layers.iter().enumerate() {
        let start = out.len();
        for (plot, p) in l.plots.iter().enumerate() {
            let key = Key { layer, plot };
            let points = ranges.remove(&key).unwrap_or_default();
            let label = if p.function.is_some() {
                "Function".into()
            } else if p.y.column.is_empty() {
                crate::draw::plot_kind(p.kind).to_owned()
            } else if graph.layers.len() > 1 {
                format!("L{} · {}", layer + 1, p.y.column)
            } else {
                format!("{} · {}", crate::draw::plot_kind(p.kind), p.y.column)
            };
            let pair = resolve(p);
            out.push(Trace {
                key,
                label,
                pair,
                valid: None,
                mini: mini(&geom.points[points.clone()]),
                points,
                annotated: false,
            });
        }
        annotate(l, &mut out[start..], geom);
    }
    out
}

impl Viewer {
    pub fn source_column(&self, reference: &ColumnRef) -> Option<ColumnAt> {
        let book = if !reference.book_id.is_none() {
            self.row_of(reference.book_id)?
        } else {
            unique((0..self.rows.len()).filter(
                |&i| matches!(self.window(i),Some(Window::Workbook(b)) if b.name==reference.book),
            ))?
        };
        let Window::Workbook(b) = self.window(book)? else {
            return None;
        };
        let sheet = unique(
            b.sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.name == reference.sheet)
                .map(|(i, _)| i),
        )?;
        let col = unique(
            b.sheets[sheet]
                .columns
                .iter()
                .enumerate()
                .filter(|(_, c)| c.name == reference.column)
                .map(|(i, _)| i),
        )?;
        Some(ColumnAt { book, sheet, col })
    }

    pub fn source_pair(&self, p: &Plot) -> Result<Pair, &'static str> {
        if p.function.is_some() {
            return Err("This curve comes from a formula.");
        }
        if p.kind == PlotKind::ColorMap {
            return Err(if p.heat.as_ref().is_some_and(|h| h.xyz.is_some()) {
                "This heatmap is made from X, Y and Z."
            } else if p.cells.is_some() {
                "This heatmap uses a block of cells."
            } else {
                "This plot uses a matrix."
            });
        }
        if self.is_fit_curve(p) {
            return Err("This fitted curve has no source cells.");
        }
        let y = self
            .source_column(&p.y)
            .ok_or("Y column missing or ambiguous")?;
        let x =
            p.x.as_ref()
                .map(|c| self.source_column(c).ok_or("X column missing or ambiguous"))
                .transpose()?;
        Ok(Pair { x, y })
    }

    pub fn column_at(&self, c: ColumnAt) -> Option<&Column> {
        self.worksheet(c.book, c.sheet)?.columns.get(c.col)
    }

    pub fn source_extent(&self, pair: Pair) -> usize {
        let len = |c| self.column_at(c).map_or(0, crate::table::column_len);
        len(pair.y).max(pair.x.map_or(0, len))
    }

    pub fn plot_at(&self, row: usize, key: Key) -> Option<&Plot> {
        let Window::Graph(g) = self.window(row)? else {
            return None;
        };
        g.layers.get(key.layer)?.plots.get(key.plot)
    }

    pub fn refresh_traces(&mut self, row: usize) {
        let Some(view) = self.graphs.get(&row) else {
            return;
        };
        if self.studio.traces.serial == view.serial {
            return;
        }
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        let id = g.id;
        let mut items = series(g, &view.geom, |p| self.source_pair(p));
        for s in &mut items {
            let Ok(pair) = s.pair else { continue };
            let Some(y) = self.column_at(pair.y) else {
                continue;
            };
            let x = pair.x.and_then(|x| self.column_at(x));
            let (lo, hi) = g.layers[s.key.layer].plots[s.key.plot]
                .rows
                .unwrap_or((0, usize::MAX));
            s.valid = Some(
                (lo..hi.min(crate::table::column_len(y)))
                    .filter(|&i| {
                        numeric(y, i).is_some() && x.is_none_or(|x| numeric(x, i).is_some())
                    })
                    .count(),
            );
        }
        let new = self.studio.traces.graph != Some(id);
        let ui = &mut self.studio.traces;
        if new {
            *ui = Traces {
                graph: Some(id),
                ..Traces::default()
            };
        }
        ui.serial = view.serial;
        ui.items = items;
        if ui
            .picked
            .is_none_or(|key| !ui.items.iter().any(|s| s.key == key))
        {
            // The bundled introduction starts one trace in from the top of
            // the stack so there is context on both sides of the selection.
            let demo = self.save.example && ui.items.get(1).is_some_and(|s| s.annotated);
            ui.picked = ui
                .items
                .get(usize::from(demo))
                .or(ui.items.first())
                .map(|s| s.key);
            ui.sample = None;
        }
    }

    pub fn trace_list(&self, row: usize) -> &[Trace] {
        let ui = &self.studio.traces;
        if self.graphs.get(&row).is_some_and(|g| g.serial == ui.serial) {
            &ui.items
        } else {
            &[]
        }
    }

    pub fn active_trace(&self, row: usize) -> Option<&Trace> {
        let key = if let Selection::Plot { graph, layer, plot } = self.sel
            && graph == row
        {
            Some(Key { layer, plot })
        } else {
            self.studio.traces.picked
        };
        self.trace_list(row).iter().find(|t| Some(t.key) == key)
    }

    pub fn sample_x(&self, pair: Pair, sample: usize) -> Option<f64> {
        match pair.x {
            Some(x) => numeric(self.column_at(x)?, sample),
            None => Some(self.column_at(pair.y)?.row_x(sample)),
        }
    }

    /// Nearest rendered sample, including nonmonotone X. Resolve equal
    /// distances deterministically in favour of the lower worksheet row.
    fn representative(&self, row: usize, trace: &Trace, target: Option<f64>) -> Option<usize> {
        let pair = trace.pair.ok()?;
        let g = self.graphs.get(&row)?;
        let points = &g.geom.points[trace.points.clone()];
        let center = if let Some(Window::Graph(graph)) = self.window(row) {
            let f = graph.layers[trace.key.layer].frame;
            f.x + f.width * 0.5
        } else {
            g.width * 0.5
        };
        let column = pair.x.and_then(|c| self.column_at(c));
        let y_column = self.column_at(pair.y);
        let nearest = |x: Option<f64>| {
            points
                .iter()
                .filter_map(|p| {
                    let distance = match x {
                        Some(v) => (match column {
                            Some(col) => numeric(col, p.row)?,
                            None => y_column?.row_x(p.row),
                        } - v)
                            .abs(),
                        None => (p.at.x - center).abs(),
                    };
                    Some((distance, p.row))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|(_, r)| r)
        };
        nearest(target)
            .or_else(|| nearest(None))
            .or_else(|| (self.source_extent(pair) > 0).then_some(0))
    }

    pub fn pick_trace(&mut self, row: usize, key: Key, point: Option<usize>, probe: bool) {
        let Some(t) = self.trace_list(row).iter().find(|t| t.key == key) else {
            return;
        };
        let old = self
            .trace_list(row)
            .iter()
            .find(|t| Some(t.key) == self.studio.traces.picked);
        let previous = self.studio.traces.sample;
        let target = old.and_then(|s| self.sample_x(s.pair.ok()?, previous?));
        let same = old.is_some_and(|s| s.key == key);
        let pair = t.pair;
        let demo = (self.save.example && previous.is_none() && t.annotated).then_some(1.56);
        let sample = point
            .or(previous.filter(|&r| same && pair.is_ok_and(|pair| r < self.source_extent(pair))))
            .or_else(|| self.representative(row, t, target.or(demo)));
        let ui = &mut self.studio.traces;
        ui.picked = Some(key);
        ui.sample = sample;
        ui.palette = false;
        ui.advanced = false;
        ui.details = false;
        if !same {
            ui.extra = 0;
            ui.extra_scroll = 0.
        }
        if !same || point.is_some() {
            ui.dock_scroll = 0.
        }
        self.style.tab = crate::plotstyleview::PlotTab::Style;
        self.style.color_of = crate::plotstyleview::ColorOf::Line;
        self.click_plot(row, key.layer, key.plot, false);
        if probe
            && let (Some(n), Ok(pair)) = (sample, pair)
            && let Some(ws) = self.worksheet(pair.y.book, pair.y.sheet)
        {
            self.sel = Selection::Rows {
                book: self.window_id(pair.y.book),
                sheet: ws.name.clone(),
                rows: [n].into_iter().collect(),
            };
            self.anchor = Some(n);
        }
    }
}

impl Pair {
    pub fn worksheet(self, viewer: &Viewer) -> Option<&Worksheet> {
        viewer.worksheet(self.y.book, self.y.sheet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::tests::sample;

    #[test]
    fn plotted_labels_and_cells_in_the_bundled_project() {
        let mut v = Viewer::example(
            "Demo.opju",
            include_bytes!("../../../web/example.opju").to_vec(),
        )
        .unwrap();
        let row = v.focused_graph().unwrap();
        v.ensure_graph(row);
        v.refresh_traces(row);
        let list = v.trace_list(row);
        assert_eq!(
            list.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(),
            ["80 K", "120 K", "160 K", "200 K", "240 K", "280 K"]
        );
        let t = v.active_trace(row).unwrap();
        assert_eq!(t.label, "120 K");
        assert_eq!(t.points.len(), 1111);
        assert_eq!(t.valid, Some(1599));
        let key = t.key;
        let pair = t.pair.unwrap();
        assert_eq!(v.column_at(pair.x.unwrap()).unwrap().name, "AB");
        assert_eq!(v.column_at(pair.y).unwrap().name, "AC");
        v.pick_trace(row, key, None, true);
        assert_eq!(v.studio.traces.sample, Some(769));
        assert_eq!(
            format!("{:.7}", v.sample_x(pair, 769).unwrap()),
            "1.5597740"
        );
        assert_eq!(
            format!("{:.7}", numeric(v.column_at(pair.y).unwrap(), 769).unwrap()),
            "0.6554340"
        );
        assert_eq!(
            format!("{:+.4}", v.plot_at(row, key).unwrap().y_offset),
            "+3.0740"
        );
        // These are the original cell values at the nearest energy,
        // independent of the display offsets on the six curves.
        for (i, (x, y, sample, value)) in [
            ("AF", "AG", 769, "0.8280140"),
            ("AB", "AC", 769, "0.6554340"),
            ("X", "Y", 769, "0.7038545"),
            ("T", "U", 769, "0.7449424"),
            ("P", "Q", 769, "0.7519546"),
            ("M", "N", 432, "0.8609721"),
        ]
        .into_iter()
        .enumerate()
        {
            let t = &v.trace_list(row)[i];
            let pair = t.pair.unwrap();
            assert_eq!(v.column_at(pair.x.unwrap()).unwrap().name, x);
            assert_eq!(v.column_at(pair.y).unwrap().name, y);
            v.pick_trace(row, t.key, None, true);
            assert_eq!(v.studio.traces.sample, Some(sample));
            assert_eq!(v.source_value(Some(pair.y), sample), value);
            assert!(v.marker_matches(row));
        }
    }

    #[test]
    fn adding_a_window_before_a_folder_moves_both_linked_columns() {
        let (mut project, _) = sample();
        let mut other = project.root.windows[0].clone();
        if let Window::Workbook(b) = &mut other {
            b.name = "Other".into();
            b.id = WindowId(3);
        }
        let folder = exodus_model::Folder {
            name: "Folder".into(),
            windows: std::mem::take(&mut project.root.windows),
            folders: vec![],
        };
        project.root.folders.push(folder);
        let mut v = Viewer::from_project(project, "Test");
        let row = v.row_of(WindowId(2)).unwrap();
        v.ensure_graph(row);
        v.refresh_traces(row);
        let key = v.active_trace(row).unwrap().key;
        let old = v.active_trace(row).unwrap().pair.unwrap().y.book;
        v.pick_trace(row, key, Some(3), true);
        v.project.root.windows.push(other);
        v.renumber_rows(&|n| Some(n + 1));
        v.rows = crate::rows::flatten(&v.project);
        let row = v.row_of(WindowId(2)).unwrap();
        assert!(v.trace_list(row).is_empty());
        v.refresh_traces(row);
        let p = v.active_trace(row).unwrap().pair.unwrap();
        assert_eq!(p.y.book, old + 1);
        assert_eq!(p.x.unwrap().book, old + 1);
        assert!(v.marker_matches(row));
    }

    #[test]
    fn duplicated_names_never_guess_a_sheet_or_book() {
        let (mut p, g) = sample();
        let mut b = p.root.windows[0].clone();
        if let Window::Workbook(w) = &mut b {
            w.id = WindowId(3)
        }
        p.root.windows.push(b);
        let mut r = g.layers[0].plots[0].y.clone();
        let v = Viewer::from_project(p.clone(), "Test");
        r.book_id = WindowId::NONE;
        assert!(v.source_column(&r).is_none());
        r.book_id = WindowId(1);
        assert_eq!(v.source_column(&r).unwrap().col, 1);
        if let Window::Workbook(w) = &mut p.root.windows[0] {
            w.sheets.push(w.sheets[0].clone())
        }
        assert!(Viewer::from_project(p, "Test").source_column(&r).is_none());
    }

    #[test]
    fn nearest_sample_is_stable_for_unsorted_repeated_x_and_separated_columns() {
        let (mut p, mut g) = sample();
        let Window::Workbook(w) = &mut p.root.windows[0] else {
            unreachable!()
        };
        let cols = &mut w.sheets[0].columns;
        cols[0].data = ColumnData::Numeric(vec![9., 1., 5., 4., 5., 6., 0.]);
        cols.insert(
            1,
            Column {
                name: "Other".into(),
                ..Default::default()
            },
        );
        g.layers.push(g.layers[0].clone());
        p.root.windows[1] = Window::Graph(g);
        let mut v = Viewer::from_project(p, "Test");
        let row = v.row_of(WindowId(2)).unwrap();
        v.ensure_graph(row);
        v.refresh_traces(row);
        let s = &v.trace_list(row)[1];
        assert_eq!(s.key.layer, 1);
        assert_eq!(s.pair.unwrap().y.col, 2);
        assert_eq!(v.representative(row, s, Some(5.)), Some(2));
        assert_eq!(v.representative(row, s, Some(5.75)), Some(5));
    }
}
