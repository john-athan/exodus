//! The filled area under a line (`m::AreaFill`): to the axis's zero, to the next line of the
//! layer, or closed from the line's end to its start.

use super::*;

fn lined(plot: &m::Plot) -> bool {
    matches!(
        plot.kind,
        m::PlotKind::Line | m::PlotKind::LineSymbol | m::PlotKind::Area
    )
}

/// The part of the polyline through `pts` with x in `lo..=hi`.
fn clipped(pts: &[(f64, f64)], lo: f64, hi: f64) -> Vec<(f64, f64)> {
    let inside = |x: f64| x >= lo && x <= hi;
    let mut out = Vec::new();
    for (i, &(x, y)) in pts.iter().enumerate() {
        if let Some(&(px, py)) = i.checked_sub(1).and_then(|k| pts.get(k))
            && px != x
        {
            let mut cuts: Vec<(f64, f64)> = [lo, hi]
                .iter()
                .filter(|&&e| (px - e) * (x - e) < 0.0)
                .map(|&e| (e, py + (y - py) * (e - px) / (x - px)))
                .collect();
            if x < px {
                cuts.sort_by(|a, b| b.0.total_cmp(&a.0));
            } else {
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            out.extend(cuts);
        }
        if inside(x) {
            out.push((x, y));
        }
    }
    out
}

fn data(pd: &PlotData) -> Vec<(f64, f64)> {
    let mut out = pd
        .pts
        .iter()
        .filter(|p| p.x != m::MISSING && p.y != m::MISSING && p.x.is_finite() && p.y.is_finite())
        .map(|p| (p.x, p.y))
        .collect::<Vec<_>>();
    // Left to right, so that two lines and the zero close into one ring.
    if out.first().zip(out.last()).is_some_and(|(a, b)| a.0 > b.0) {
        out.reverse();
    }
    out
}

fn range(pts: &[(f64, f64)]) -> (f64, f64) {
    pts.iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p.0), b.max(p.0))
        })
}

/// Whether the two lines run on top of each other where both have x, so that nothing lies
/// between them. Origin then fills to the zero (`21494326__Fig5_6_7_8_9_11_12.opju` Fig8 (c):
/// a fitted line whose next line is its own first third, dashed).
fn coincide(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
    let (lo, hi) = a
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| {
            (l.min(p.1), h.max(p.1))
        });
    let tolerance = (hi - lo).abs() * 0.005;
    let at = |x: f64| {
        let k = b.partition_point(|p| p.0 < x);
        let ((x0, y0), (x1, y1)) = (*b.get(k.checked_sub(1)?)?, *b.get(k)?);
        Some(y0 + (y1 - y0) * (x - x0) / (x1 - x0))
    };
    let mut shared = a.iter().filter_map(|&(x, y)| Some((y, at(x)?))).peekable();
    shared.peek().is_some() && shared.all(|(y, other)| (y - other).abs() <= tolerance)
}

/// The path of the filled area of plot `i`, when its style asks for one.
pub(super) fn draw(
    items: &mut Vec<Item>,
    cell: &Cell,
    plots: &[m::Plot],
    prepared: &[PlotData],
    i: usize,
) {
    let (plot, pd) = (&plots[i], &prepared[i]);
    let Some(area) = plot.style.area else { return };
    if !lined(plot) {
        return;
    }
    let next = plots
        .get(i + 1)
        .zip(prepared.get(i + 1))
        .filter(|(p, q)| area.to == m::AreaTo::Next && lined(p) && q.swap == pd.swap)
        .filter(|(_, q)| !coincide(&data(pd), &data(q)));
    let place = |x: f64, y: f64| cell.place(pd.swap, x, y);
    let mut cmds = Vec::new();
    if let Some((_, floor)) = next {
        let (a, b) = (data(pd), data(floor));
        let ((a0, a1), (b0, b1)) = (range(&a), range(&b));
        let (lo, hi) = (a0.max(b0), a1.min(b1));
        // Where the next line has no x, the area reaches down to the axis's zero
        // (`20767290__Origin_dataset_TbAl2Ge2.opju` Graph11, past the end of the lower line).
        let base = cell.base_y();
        let (lo, hi) = if lo < hi { (lo, hi) } else { (a1, a1) };
        let top: Vec<Point> = a.iter().filter_map(|&(x, y)| place(x, y)).collect();
        let mut ring = top.clone();
        let down = |x: f64| cell.px(x).map(|x| pt(x, base));
        if a1 > hi {
            ring.extend(down(a1));
            ring.extend(down(hi));
        }
        ring.extend(
            clipped(&b, lo, hi)
                .iter()
                .rev()
                .filter_map(|&(x, y)| place(x, y)),
        );
        if a0 < lo {
            ring.extend(down(lo));
            ring.extend(down(a0));
        }
        for (k, p) in ring.into_iter().enumerate() {
            cmds.push(if k == 0 {
                PathCommand::MoveTo(p)
            } else {
                PathCommand::LineTo(p)
            });
        }
        if !cmds.is_empty() {
            cmds.push(PathCommand::Close);
        }
    } else {
        let base = cell.base_y();
        let connect = match plot.style.connect {
            m::Connect::NoLine => m::Connect::Straight,
            c => c,
        };
        let placed: Vec<Option<Point>> = pd.pts.iter().map(|p| place(p.x, p.y)).collect();
        let mut run: Vec<Point> = Vec::new();
        for p in placed.iter().map(Some).chain(std::iter::once(None)) {
            if let Some(Some(p)) = p {
                run.push(*p);
                continue;
            }
            if area.to == m::AreaTo::Ends && !run.is_empty() {
                // The closing piece runs from the last point to the first.
                connect_run(&mut cmds, &run, connect);
                cmds.push(PathCommand::Close);
            } else if let (Some(first), Some(last)) = (run.first(), run.last()) {
                cmds.push(PathCommand::MoveTo(pt(first.x, base)));
                let from = cmds.len();
                connect_run(&mut cmds, &run, connect);
                for c in &mut cmds[from..] {
                    if let PathCommand::MoveTo(p) = *c {
                        *c = PathCommand::LineTo(p);
                    }
                }
                cmds.push(PathCommand::LineTo(pt(last.x, base)));
                cmds.push(PathCommand::Close);
            }
            run.clear();
        }
    }
    if cmds.is_empty() {
        return;
    }
    let fill = area
        .color
        .unwrap_or(plot.style.color)
        .seen_through(area.transparency);
    items.push(Item::Path {
        commands: cmds,
        stroke: None,
        fill: Some(color(fill)),
    });
}

/// The drop lines of plot `i`: from each point straight to the x axis at the foot of the layer
/// (at its left for swapped plots), or to the next plot's point of the same x, in their own
/// width, colour and dashes.
pub(super) fn drop_lines(
    items: &mut Vec<Item>,
    cell: &Cell,
    plots: &[m::Plot],
    prepared: &[PlotData],
    i: usize,
) {
    let (plot, pd) = (&plots[i], &prepared[i]);
    let Some(lines) = &plot.style.drop_lines else {
        return;
    };
    let frame = cell.rect();
    let mut cmds = Vec::new();
    for (k, p) in pd.pts.iter().enumerate() {
        let Some(at) = cell.place(pd.swap, p.x, p.y) else {
            continue;
        };
        let foot = if lines.to_next {
            let other = prepared.get(i + 1).filter(|q| q.swap == pd.swap);
            // The same row, as two columns of one X share it; else the first with that x.
            let same = other.and_then(|q| {
                let at_row = (k + pd.first_row).checked_sub(q.first_row);
                let row = at_row.and_then(|r| q.pts.get(r)).filter(|q| q.x == p.x);
                row.or_else(|| q.pts.iter().find(|q| q.x == p.x))
            });
            let Some(end) = same.and_then(|q| cell.place(pd.swap, q.x, q.y)) else {
                continue;
            };
            end
        } else if pd.swap {
            pt(frame.x, at.y)
        } else {
            pt(at.x, frame.y + frame.height)
        };
        cmds.extend([PathCommand::MoveTo(at), PathCommand::LineTo(foot)]);
    }
    if cmds.is_empty() {
        return;
    }
    let mut style = plot.style.clone();
    // The automatic colour is the symbols' where a plot draws them.
    style.color = lines.color.or(style.symbol_color).unwrap_or(style.color);
    style.line_width = lines.width;
    style.dash.clone_from(&lines.dash);
    let stroke = line_stroke(&style);
    items.push(Item::Path {
        commands: cmds,
        stroke: Some(stroke),
        fill: None,
    });
}

/// The band of an error bar: between the values minus and plus their errors, run by run.
pub(super) fn band(items: &mut Vec<Item>, cell: &Cell, plot: &m::Plot, pd: &PlotData) {
    let Some(bar) = plot.style.error_bar else {
        return;
    };
    let Some(area) = bar.band else { return };
    let mut cmds = Vec::new();
    let mut run: Vec<(Point, Point)> = Vec::new();
    let ends = pd.pts.iter().map(|p| {
        let e = p.ye?;
        let at = |y: f64| cell.place(pd.swap, p.x, y);
        // A low end a log axis cannot show runs to the frame.
        let low = at(p.y - e).or_else(|| at(p.y).map(|c| pt(c.x, cell.base_y())));
        low.zip(at(p.y + e))
    });
    for p in ends.map(Some).chain(std::iter::once(None)) {
        if let Some(Some(pair)) = p {
            run.push(pair);
            continue;
        }
        if let Some(first) = run.first() {
            cmds.push(PathCommand::MoveTo(first.1));
            cmds.extend(run.iter().skip(1).map(|p| PathCommand::LineTo(p.1)));
            cmds.extend(run.iter().rev().map(|p| PathCommand::LineTo(p.0)));
            cmds.push(PathCommand::Close);
        }
        run.clear();
    }
    if cmds.is_empty() {
        return;
    }
    let fill = area
        .color
        .or(bar.color)
        .unwrap_or(plot.style.color)
        .seen_through(area.transparency);
    items.push(Item::Path {
        commands: cmds,
        stroke: None,
        fill: Some(color(fill)),
    });
}
