//! Notes for plots that draw nothing although they are read: the file's columns hold no
//! values, or none inside the axes. Origin's preview can be older than the data (`20339374`
//! MALDI Graph2 to Graph4 and `20730311` Graph1 show data the file no longer holds), so an
//! empty frame needs a word.

use std::collections::HashMap;

use exodus_model::{
    BoxForm, Cell, Column, ColumnData, ColumnRef, Plot, PlotKind, Project, Severity, Window,
    WindowId, is_missing,
};

use crate::Warning;
use crate::records::WindowRec;

type Sheets<'w> = HashMap<(WindowId, &'w str, &'w str), &'w Column>;

fn value(c: &Column, row: usize) -> Option<f64> {
    let v = match &c.data {
        ColumnData::Numeric(v) => v.get(row).copied(),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Number(n)) => Some(*n),
            _ => None,
        },
        ColumnData::Text(_) => None,
    };
    v.filter(|v| v.is_finite() && !is_missing(*v))
}

fn len(c: &Column) -> usize {
    match &c.data {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
        ColumnData::Text(v) => v.len(),
    }
}

/// Why `plot` shows nothing on these axes, if it shows nothing; `true` with it when its points
/// are there and all off the page, which is said only for a layer that shows nothing at all.
fn blank(
    plot: &Plot,
    columns: &Sheets<'_>,
    x: (f64, f64),
    y: (f64, f64),
    categorical: bool,
) -> Option<(bool, String)> {
    use PlotKind::{Column as Bars, Line, LineSymbol, Scatter};
    if !matches!(plot.kind, Line | LineSymbol | Scatter | Bars)
        || plot.function.is_some()
        || plot.cells.is_some()
        || plot.style.right_y
    {
        return None;
    }
    let get = |r: &ColumnRef| {
        columns
            .get(&(r.book_id, r.sheet.as_str(), r.column.as_str()))
            .copied()
    };
    let yc = get(&plot.y)?;
    let xc = match &plot.x {
        Some(r) => Some(get(r)?),
        None => None,
    };
    // A category axis, and text on x, put the rows at their numbers.
    let text_x = categorical || xc.is_some_and(|c| (0..len(c)).all(|i| value(c, i).is_none()));
    let (mut points, mut inside) = (0usize, 0usize);
    let within = |v: f64, (a, b): (f64, f64)| v >= a.min(b) && v <= a.max(b);
    for i in 0..len(yc) {
        let Some(yv) = value(yc, i) else { continue };
        let xv = match xc {
            _ if text_x => Some(i as f64 + 1.0),
            Some(c) => value(c, i),
            None => Some(plot.row_x(i)),
        };
        let Some(xv) = xv else { continue };
        points += 1;
        inside += usize::from(within(xv + plot.x_offset, x) && within(plot.drawn_y(yv), y));
    }
    let name = format!("{}_{}", plot.y.book, plot.y.column);
    match points {
        0 => Some((
            false,
            format!(
                "plot of {name}: its columns hold no values in this file, so nothing is drawn for it"
            ),
        )),
        1 if plot.kind == Line => Some((
            false,
            format!(
                "plot of {name}: its columns hold one point in this file, so there is no line to draw"
            ),
        )),
        // A single bar or symbol at the edge is ordinary; a whole curve off the page is not.
        n if n > 1 && inside == 0 => Some((
            true,
            format!(
                "plot of {name}: all {n} of its points lie outside the axes, so it does not show"
            ),
        )),
        _ => None,
    }
}

/// The column's name, where `plot` is a box chart with a filled box and one value.
fn one_value_box(plot: &Plot, columns: &Sheets<'_>) -> Option<String> {
    if plot.kind != PlotKind::Box
        || plot.style.box_form != BoxForm::Box
        || plot.style.fill.is_none()
    {
        return None;
    }
    let y = &plot.y;
    let c = columns.get(&(y.book_id, y.sheet.as_str(), y.column.as_str()))?;
    let one = (0..len(c)).filter_map(|i| value(c, i)).take(2).count() == 1;
    one.then(|| format!("{}_{}", y.book, y.column))
}

/// The cells of a heat map that stay blank because the colour beyond the levels is not one
/// Exodus reads.
fn blank_cells(plot: &Plot, columns: &Sheets<'_>) -> Option<String> {
    let map = plot.style.color_map.as_ref()?;
    let (&first, &last) = (map.levels.first()?, map.levels.last()?);
    let mut count = 0usize;
    for r in &plot.cells.as_ref()?.columns {
        let c = columns.get(&(r.book_id, r.sheet.as_str(), r.column.as_str()))?;
        count += (0..len(c))
            .filter_map(|i| value(c, i))
            .filter(|&v| (v < first && map.below.is_none()) || (v > last && map.above.is_none()))
            .count();
    }
    (count > 0).then(|| {
        format!(
            "heat map of {}: {count} cells lie outside the colour levels, where Exodus reads no colour; they are left blank",
            plot.y.book
        )
    })
}

/// Whether the points of an XYZ contour leave a side of their convex hull empty: a stretch of a
/// hull edge, several times the usual point spacing long, with no point near it. Exodus fills
/// the whole hull; `22685540` Sample212's preview is L-shaped.
fn open_hull(plot: &Plot, columns: &Sheets<'_>) -> bool {
    let Some(xyz) = plot.heat.as_ref().and_then(|h| h.xyz.as_ref()) else {
        return false;
    };
    let get = |r: &ColumnRef| {
        columns
            .get(&(r.book_id, r.sheet.as_str(), r.column.as_str()))
            .copied()
    };
    let (Some(x), Some(y), Some(z)) = (plot.x.as_ref().and_then(get), get(&xyz.y), get(&plot.y))
    else {
        return false;
    };
    let points: Vec<(f64, f64)> = (0..len(z))
        .filter_map(|i| value(z, i).and(value(x, i).zip(value(y, i))))
        .take(MAX_HULL_POINTS + 1)
        .collect();
    (4..=MAX_HULL_POINTS).contains(&points.len()) && hull_has_gap(points)
}

/// The most points a hull is judged for.
const MAX_HULL_POINTS: usize = 20_000;

fn hull_has_gap(mut points: Vec<(f64, f64)>) -> bool {
    // Both directions to 0..1: x and y have their own units.
    for k in 0..2 {
        let of = |p: &(f64, f64)| if k == 0 { p.0 } else { p.1 };
        let (lo, hi) = points
            .iter()
            .map(of)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
        if hi - lo <= 0.0 {
            return false;
        }
        for p in &mut points {
            let v = if k == 0 { &mut p.0 } else { &mut p.1 };
            *v = (*v - lo) / (hi - lo);
        }
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let turn = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let half = |order: &mut dyn Iterator<Item = &(f64, f64)>| {
        let mut h: Vec<(f64, f64)> = Vec::new();
        for &p in order {
            while h.len() > 1 && turn(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h
    };
    let mut edges = half(&mut points.iter());
    edges.pop();
    edges.extend(half(&mut points.iter().rev()));
    let spacing = 1.0 / (points.len() as f64).sqrt();
    edges.windows(2).any(|e| {
        let (a, b) = (e[0], e[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        if length <= 4.0 * spacing {
            return false;
        }
        let mut along: Vec<f64> = points
            .iter()
            .filter(|&&p| (turn(a, b, p) / length).abs() <= spacing)
            .map(|p| ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length)
            .collect();
        along.sort_by(f64::total_cmp);
        // A fifth of the range at least: a mesh is coarser at its edge than on average.
        let gap = (4.0 * spacing).max(0.2);
        along.windows(2).any(|w| w[1] - w[0] > gap)
    })
}

/// What the cells of `project` leave a graph to say: the window, the severity, the message.
/// An edit of cells may change these. The check after a save therefore takes them out of both
/// lists of warnings and compares them between the edited project and the file read back.
pub(crate) fn findings(project: &Project) -> Vec<(WindowId, &str, Severity, String)> {
    let windows = project.root.all_windows();
    let mut columns = Sheets::new();
    for w in &windows {
        let Window::Workbook(b) = w else { continue };
        for s in &b.sheets {
            for c in &s.columns {
                columns.insert((b.id, s.name.as_str(), c.name.as_str()), c);
            }
        }
    }
    let mut out = Vec::new();
    for w in &windows {
        let Window::Graph(g) = w else { continue };
        let mut said: Vec<String> = Vec::new();
        for layer in &g.layers {
            if layer.exchanged || layer.polar.is_some() || layer.space.is_some() {
                continue;
            }
            let (x, y) = ((layer.x.from, layer.x.to), (layer.y.from, layer.y.to));
            let categorical = layer.x.categories.is_some();
            let found: Vec<_> = layer
                .plots
                .iter()
                .map(|plot| blank(plot, &columns, x, y, categorical))
                .collect();
            // Curves a fit or a zoom leaves off the page are ordinary beside ones that show.
            let empty = found.iter().all(Option::is_some);
            for (off_page, message) in found.into_iter().flatten() {
                if (empty || !off_page) && !said.contains(&message) {
                    said.push(message);
                }
            }
        }
        for plot in g.layers.iter().flat_map(|l| &l.plots) {
            // `22106814` Graph9 and Graph16 draw such plots as columns; what says so is not
            // read, so the flat box Exodus draws is wrong there.
            let boxed = one_value_box(plot, &columns).map(|name| {
                format!(
                    "box chart of {name}: it has one value, which Origin may draw as a column up to it; drawn as a flat box at the value"
                )
            });
            let hull = open_hull(plot, &columns).then(|| {
                "contour from XYZ columns: its points leave part of their convex hull empty; Exodus fills it, Origin may leave it out".to_string()
            });
            let found = boxed
                .into_iter()
                .chain(blank_cells(plot, &columns))
                .chain(hull);
            for message in found {
                out.push((g.id, g.name.as_str(), Severity::Gap, message));
            }
        }
        out.extend(
            said.into_iter()
                .map(|message| (g.id, g.name.as_str(), Severity::Note, message)),
        );
    }
    out
}

/// Adds the findings, once every cell of `project` is filled. A window id is its record's place
/// in `records`, from 1.
pub(crate) fn note(project: &Project, records: &[WindowRec], warnings: &mut Vec<Warning>) {
    for (id, name, severity, message) in findings(project) {
        let index = usize::try_from(id.0).ok().and_then(|i| i.checked_sub(1));
        let Some(record) = index.and_then(|i| records.get(i)) else {
            continue;
        };
        if !warnings
            .iter()
            .any(|w| w.subject == name && w.message == message)
        {
            warnings.push(Warning {
                severity,
                offset: record.header.offset,
                subject: name.to_string(),
                message,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::hull_has_gap;

    #[test]
    fn an_l_of_points_has_an_open_hull_and_a_full_square_none() {
        let grid = |keep: &dyn Fn(u32, u32) -> bool| -> Vec<(f64, f64)> {
            (0..20)
                .flat_map(|x| (0..20).map(move |y| (x, y)))
                .filter(|&(x, y)| keep(x, y))
                .map(|(x, y)| (f64::from(x), f64::from(y)))
                .collect()
        };
        assert!(!hull_has_gap(grid(&|_, _| true)));
        assert!(hull_has_gap(grid(&|x, y| x < 6 || y < 6)));
    }
}
