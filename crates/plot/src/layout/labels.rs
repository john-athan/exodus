//! Point labels: the value, row number or a column's cell beside each point of a plot
//! ([`m::PointLabels`]). With "avoid overlap" a label that would cover one already drawn in
//! the layer is left out.

use super::{Cell, PlotData, color};
use crate::data::DataSource;
use crate::richtext::{self, Style};
use exodus_model as m;
use exodus_scene::{HAlign, Item, Point, Rect, TextMetrics, VAlign};

/// Space between a point, or its symbol, and its label.
const GAP: f64 = 3.0;

/// A number with `decimals` places, or as short as it is with up to five.
pub fn number(v: f64, decimals: Option<u8>) -> String {
    let s = match decimals {
        Some(d) => format!("{v:.*}", usize::from(d.min(12))),
        None => {
            let s = format!("{v:.5}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    };
    if s.starts_with('-') && s.bytes().all(|b| matches!(b, b'-' | b'0' | b'.')) {
        s[1..].to_string()
    } else {
        s
    }
}

/// The text of the label of `row`; empty where the cell is.
fn text(
    data: &dyn DataSource,
    plot: &m::Plot,
    labels: &m::PointLabels,
    cells: &Option<Vec<String>>,
    row: usize,
    (x, y): (f64, f64),
) -> String {
    let value = |r: Option<&m::ColumnRef>, else_: f64| {
        let v = r
            .and_then(|r| data.values(r))
            .map_or(else_, |v| v.get(row).copied().unwrap_or(f64::NAN));
        if v.is_finite() && !m::is_missing(v) {
            number(v, labels.decimals)
        } else {
            // A text X column.
            r.and_then(|r| data.texts(r))
                .and_then(|t| t.get(row).cloned())
                .unwrap_or_default()
        }
    };
    match &labels.from {
        m::LabelFrom::Y if plot.function.is_some() => number(y, labels.decimals),
        m::LabelFrom::Y => value(Some(&plot.y), y),
        m::LabelFrom::X => value(plot.x.as_ref(), x),
        m::LabelFrom::Row => (row + 1).to_string(),
        m::LabelFrom::Column(c) => match data.values(c) {
            Some(v)
                if v.get(row)
                    .is_some_and(|v| v.is_finite() && !m::is_missing(*v)) =>
            {
                number(v[row], labels.decimals)
            }
            _ => cells
                .as_ref()
                .and_then(|t| t.get(row).cloned())
                .unwrap_or_default(),
        },
    }
}

/// Draws the labels of `plot` at its `placed` points inside `frame`. `taken` holds the boxes of
/// the labels already drawn in the layer.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    items: &mut Vec<Item>,
    taken: &mut Vec<Rect>,
    data: &dyn DataSource,
    metrics: &dyn TextMetrics,
    cell: &Cell,
    plot: &m::Plot,
    pd: &PlotData,
    placed: &[Option<Point>],
) {
    let Some(labels) = &plot.style.labels else {
        return;
    };
    let cells = match &labels.from {
        m::LabelFrom::Column(c) => data.texts(c),
        _ => None,
    };
    let frame = cell.rect();
    let symbol = match plot.kind {
        m::PlotKind::Scatter | m::PlotKind::LineSymbol => plot.style.symbol_size / 2.0,
        // A box chart's mean symbol, which its label stands beside.
        m::PlotKind::Box if labels.at == m::LabelAt::Right => plot.style.symbol_size / 2.0,
        _ => 0.0,
    };
    let d = symbol + GAP;
    let size = labels.size.clamp(1.0, 200.0);
    // A box chart draws one column or mean symbol, not its rows: one label, the mean.
    let mean = (plot.kind == m::PlotKind::Box && labels.from == m::LabelFrom::Y)
        .then(|| mean(cell, pd, plot.style.box_form))
        .flatten();
    let points = match &mean {
        Some((p, _)) => std::slice::from_ref(p),
        // A box chart's rows are not places.
        None if plot.kind == m::PlotKind::Box && labels.from == m::LabelFrom::Y => &[],
        None => placed,
    };
    for (i, p) in points.iter().enumerate() {
        let Some(mut p) = *p else {
            continue;
        };
        // A stacked column's label stands in the middle of its segment, as far as it shows.
        if plot.kind == m::PlotKind::StackedColumn && labels.at == m::LabelAt::Center {
            let end = |v: f64| pd.pts.get(i).and_then(|q| cell.place(pd.swap, q.x, v));
            if let (Some(a), Some(b)) = (
                pd.pts.get(i).and_then(|q| end(q.y)),
                pd.base.get(i).and_then(|&v| end(v)),
            ) {
                let (lo, hi) = (frame.y, frame.y + frame.height);
                p.y += (a.y.clamp(lo, hi) + b.y.clamp(lo, hi)) / 2.0 - a.y;
            }
        }
        let row = pd.first_row + i;
        if !(labels.rows.is_empty() || labels.rows.binary_search(&row).is_ok())
            || p.x < frame.x - 0.5
            || p.x > frame.x + frame.width + 0.5
            || p.y < frame.y - 0.5
            || p.y > frame.y + frame.height + 0.5
        {
            continue;
        }
        let at = pd.pts.get(i).map_or((f64::NAN, f64::NAN), |p| (p.x, p.y));
        let s = match mean {
            // Without a stored number of decimals, three digits.
            Some((_, v)) if labels.decimals.is_none() => number(three_digits(v), None),
            Some((_, v)) => number(v, labels.decimals),
            None => text(data, plot, labels, &cells, row, at),
        };
        if s.is_empty() {
            continue;
        }
        let style = Style::new(
            size,
            super::family(labels.font),
            color(labels.color.unwrap_or(m::Rgba(0, 0, 0, 255))),
        );
        // A cell's text may hold Origin's codes for subscripts and the like.
        let runs = richtext::parse(&s, &style).runs;
        let (at, h, v) = match labels.at {
            m::LabelAt::Above => ((p.x, p.y - d), HAlign::Center, VAlign::Bottom),
            m::LabelAt::Below => ((p.x, p.y + d), HAlign::Center, VAlign::Top),
            m::LabelAt::Left => ((p.x - d, p.y), HAlign::Right, VAlign::Middle),
            m::LabelAt::Right => ((p.x + d, p.y), HAlign::Left, VAlign::Middle),
            m::LabelAt::Center => ((p.x, p.y), HAlign::Center, VAlign::Middle),
        };
        // Turned a quarter, a label runs up from its point, or ends at it from below.
        let (h, v) = match (labels.rotation, labels.at) {
            (90, m::LabelAt::Above) => (HAlign::Left, VAlign::Middle),
            (90, m::LabelAt::Below) => (HAlign::Right, VAlign::Middle),
            _ => (h, v),
        };
        let shift = |percent: i16| f64::from(percent) / 100.0 * size;
        let at = (at.0 + shift(labels.offset.0), at.1 - shift(labels.offset.1));
        if labels.avoid_overlap {
            let w = runs.iter().map(|r| metrics.width(r)).sum::<f64>();
            let b = Rect {
                x: at.0
                    - match h {
                        HAlign::Left => 0.0,
                        HAlign::Center => w / 2.0,
                        HAlign::Right => w,
                    },
                y: at.1
                    - match v {
                        VAlign::Top => 0.0,
                        VAlign::Middle => size / 2.0,
                        _ => size,
                    },
                width: w,
                height: size,
            };
            let covers = |a: &Rect| {
                a.x < b.x + b.width
                    && b.x < a.x + a.width
                    && a.y < b.y + b.height
                    && b.y < a.y + a.height
            };
            if taken.iter().any(covers) {
                continue;
            }
            taken.push(b);
        }
        items.push(Item::Text {
            at: Point { x: at.0, y: at.1 },
            runs,
            h,
            v,
            rotation: f64::from(labels.rotation),
        });
    }
}

/// The place and value of the mean of a box chart's column. A box of several values has no
/// label: what Origin writes at it is not known.
fn mean(cell: &Cell, pd: &PlotData, form: m::BoxForm) -> Option<(Option<Point>, f64)> {
    let v: Vec<f64> = pd
        .pts
        .iter()
        .map(|p| p.y)
        .filter(|y| y.is_finite())
        .collect();
    if matches!(
        form,
        m::BoxForm::Box | m::BoxForm::BoxSd | m::BoxForm::Plain
    ) && v.len() > 1
    {
        return None;
    }
    let pos = pd.pts.iter().map(|p| p.x).find(|x| x.is_finite())?;
    let mean = (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)?;
    Some((cell.place(pd.swap, pos, mean), mean))
}

/// A computed mean rounded to three significant digits, as Origin's thumbnails show them; the
/// stored number format is not read.
fn three_digits(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let step = 10f64.powi((v.abs().log10().floor() as i32 - 2).min(0));
    (v / step).round() * step
}

#[cfg(test)]
mod tests {
    use super::{number, three_digits};

    #[test]
    fn means_keep_three_digits_and_whole_numbers() {
        assert_eq!(number(three_digits(102.1133), None), "102");
        assert_eq!(number(three_digits(7.7325), None), "7.73");
        assert_eq!(number(three_digits(1234.4), None), "1234");
    }

    #[test]
    fn numbers_are_short_unless_places_are_asked() {
        assert_eq!(number(3010.0, None), "3010");
        assert_eq!(number(527.2455743, None), "527.24557");
        assert_eq!(number(-0.000001, None), "0");
        assert_eq!(number(-0.001, Some(1)), "0.0");
        assert_eq!(number(2.5, Some(2)), "2.50");
    }
}
