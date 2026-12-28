//! Reference lines: a line across a layer at a value of an axis, typed or taken from a plot's
//! values (mean, median, mean plus or minus SD). It is an ordinary line object placed by the
//! axes' values, so Origin shows it too and it moves with the axis range. It is a number, not a
//! link: it does not follow later edits of the data.

use crate::edit::AxisId;
use crate::figure::AxisKind;
use crate::processview::CurveRef;
use crate::view::Viewer;
use exodus_model::{Anchor, PlotKind, Rgba, Shape, ShapeKind, Window, is_missing};
use exodus_scene::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    Mean,
    Median,
    PlusSd,
    MinusSd,
}

impl Stat {
    pub const ALL: [Stat; 4] = [Stat::Mean, Stat::Median, Stat::PlusSd, Stat::MinusSd];

    pub fn named(s: &str) -> Option<Stat> {
        Some(match s {
            "mean" => Stat::Mean,
            "median" => Stat::Median,
            "plus" => Stat::PlusSd,
            "minus" => Stat::MinusSd,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Stat::Mean => "Mean",
            Stat::Median => "Median",
            Stat::PlusSd => "+SD",
            Stat::MinusSd => "-SD",
        }
    }

    pub fn tip(self) -> String {
        let at = match self {
            Stat::Mean => "the mean",
            Stat::Median => "the median",
            Stat::PlusSd => "the mean plus one standard deviation",
            Stat::MinusSd => "the mean minus one standard deviation",
        };
        format!(
            "Draw a line at {at} of this plot's values. The line keeps that number: it does not follow later edits of the data."
        )
    }

    /// The statistic of `v`; the deviation is that of a sample (n - 1).
    fn of(self, v: &[f64]) -> Option<f64> {
        let n = v.len();
        if n == 0 {
            return None;
        }
        let mean = v.iter().sum::<f64>() / n as f64;
        let sd = || {
            (n > 1).then(|| {
                (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1) as f64).sqrt()
            })
        };
        Some(match self {
            Stat::Mean => mean,
            Stat::Median => {
                let mut s = v.to_vec();
                s.sort_by(f64::total_cmp);
                (s[(n - 1) / 2] + s[n / 2]) / 2.0
            }
            Stat::PlusSd => mean + sd()?,
            Stat::MinusSd => mean - sd()?,
        })
    }
}

/// The four buttons of the plot's Style panel, on one row below their caption at `y`.
pub fn controls(x: f64, y: f64, w: f64) -> Vec<(Stat, Rect)> {
    Stat::ALL
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let r = Rect {
                x: x + i as f64 * w / 4.0,
                y: y + 18.0,
                width: w / 4.0 - 3.0,
                height: 24.0,
            };
            (s, r)
        })
        .collect()
}

impl Viewer {
    /// Why no line can be drawn at a statistic of the selected plot.
    pub(crate) fn stat_refusal(&self, stat: Stat) -> Option<String> {
        self.stat_value(stat).err()
    }

    /// The layer, the axis the values of the selected plot lie on, and the statistic.
    fn stat_value(&self, stat: Stat) -> Result<(AxisId, f64), String> {
        use PlotKind::*;
        let crate::selection::Selection::Plot { graph, layer, plot } = self.sel else {
            return Err("Select one plot".into());
        };
        let Some(Window::Graph(g)) = self.window(graph) else {
            return Err("Select one plot".into());
        };
        let Some(p) = g.layers.get(layer).and_then(|l| l.plots.get(plot)) else {
            return Err("Select one plot".into());
        };
        let kind = match p.kind {
            Line | Scatter | LineSymbol | Column | Area => AxisKind::Y,
            Bar => AxisKind::X,
            _ => return Err("This kind of plot has no single value per row".into()),
        };
        let series = self.series(&CurveRef {
            x: None,
            y: p.y.clone(),
        })?;
        let (from, to) = p.rows.unwrap_or((0, series.y.len()));
        let values: Vec<f64> = series
            .y
            .iter()
            .take(to)
            .skip(from)
            .copied()
            .filter(|v| !is_missing(*v) && v.is_finite())
            .map(|v| v + p.y_offset)
            .collect();
        let v = stat.of(&values).ok_or(match values.len() {
            0 => "The plot has no numbers",
            _ => "A standard deviation needs two values",
        })?;
        Ok((AxisId { graph, layer, kind }, v))
    }

    pub(crate) fn add_stat_line(&mut self, stat: Stat) {
        let done = self
            .stat_value(stat)
            .and_then(|(id, v)| self.add_reference_line(id, v, stat.label()));
        if let Err(why) = done {
            self.flash = Some(why);
        }
    }

    /// Draws a line across the layer of axis `id` at its value `v`, as one undo step.
    pub(crate) fn add_reference_line(
        &mut self,
        id: AxisId,
        v: f64,
        what: &str,
    ) -> Result<(), String> {
        let Some(Window::Graph(g)) = self.window(id.graph) else {
            return Err("There is no graph".into());
        };
        let Some(l) = g.layers.get(id.layer) else {
            return Err("There is no layer".into());
        };
        if l.polar.is_some() || l.space.is_some() {
            return Err("A reference line needs two straight axes".into());
        }
        let (axis, other) = match id.kind {
            AxisKind::X => (&l.x, &l.y),
            AxisKind::Y => (&l.y, &l.x),
        };
        let (lo, hi) = (axis.from.min(axis.to), axis.from.max(axis.to));
        if !(v >= lo && v <= hi) {
            return Err(format!(
                "{} is outside the axis ({} to {}): widen the range first",
                crate::table::number(v),
                crate::table::number(lo),
                crate::table::number(hi)
            ));
        }
        let (a, b) = (other.from, other.to);
        let (from, to) = match id.kind {
            AxisKind::X => ((v, a), (v, b)),
            AxisKind::Y => ((a, v), (b, v)),
        };
        let graph = g.id;
        if let Some(why) = self.shape_refusal(graph, id.layer, crate::shapes::Tool::Line) {
            return Err(why);
        }
        let Some(before) = self.layer_objects(id.graph, id.layer) else {
            return Err("There is no layer".into());
        };
        let mut after = before.clone();
        after.shapes.push(Shape {
            kind: ShapeKind::Line,
            anchor: Anchor::Data,
            from,
            to,
            color: Some(Rgba(0, 0, 0, 255)),
            width: 1.0,
            dash: crate::plotstyle::dash_for(1, 1.0),
            ..Shape::default()
        });
        let label = format!("Line at {what} {}", crate::table::number(v));
        self.objects_commit(id.graph, id.layer, before, after, &label);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics() {
        let v = [4.0, 1.0, 3.0, 2.0];
        assert_eq!(Stat::Mean.of(&v), Some(2.5));
        assert_eq!(Stat::Median.of(&v), Some(2.5));
        let sd = (5.0_f64 / 3.0).sqrt();
        assert_eq!(Stat::PlusSd.of(&v), Some(2.5 + sd));
        assert_eq!(Stat::MinusSd.of(&v), Some(2.5 - sd));
        assert_eq!(Stat::PlusSd.of(&[1.0]), None);
        assert_eq!(Stat::Mean.of(&[]), None);
    }
}
