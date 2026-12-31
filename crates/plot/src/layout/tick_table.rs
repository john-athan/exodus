//! Origin's tick label table: the inner names at the ticks, turned until each fits its cell,
//! the outer names below, once over each run of positions that share one, and ruled lines
//! around both rows.

use super::{
    AxisMap, Ctx, DataSource, Item, PathCommand, Side, TextRun, TickLabel, TickSet, axis_width,
    color, label_runs, line, m, runs_height, runs_width, stroke, tick_label,
};

/// The space between a row's text and the lines around it.
const PAD: f64 = 3.0;

/// Where the outer row of the tabled x axis of `layer` takes its names from, and the layer with
/// the inner row of a box chart's table put in as its names.
pub(super) fn rows(
    data: &dyn DataSource,
    layer: &m::Layer,
) -> (Option<m::Layer>, Option<m::Categories>) {
    match &layer.x.categories {
        Some(m::Categories::Table { outer, .. }) => {
            (None, Some(m::Categories::Column(outer.clone())))
        }
        Some(m::Categories::BoxTable) => {
            let boxes = layer.plots.iter().filter(|p| p.kind == m::PlotKind::Box);
            let (inner, outer) = boxes
                .flat_map(m::Plot::box_columns)
                .map(|y| {
                    (
                        data.units(y).unwrap_or_default(),
                        data.label(y).unwrap_or_else(|| y.column.clone()),
                    )
                })
                .unzip();
            let mut l = layer.clone();
            l.x.categories = Some(m::Categories::Names(inner));
            (Some(l), Some(m::Categories::Names(outer)))
        }
        _ => (None, None),
    }
}

/// Where a table hangs and what its outer row says.
pub(super) struct Table<'a> {
    pub side: &'a Side,
    pub set: &'a TickSet,
    pub map: &'a AxisMap,
    /// The outer names at the same positions as the inner ticks.
    pub outer: &'a TickSet,
    /// How far the inner names reach from the axis.
    pub inner: f64,
    /// The outer names' size.
    pub size: f64,
}

/// The positions of a segment's ticks with their values, left to right.
fn places(set: &TickSet, map: &AxisMap) -> Vec<(f64, f64)> {
    let Some(s) = map.segs.first() else {
        return Vec::new();
    };
    let mut at: Vec<(f64, f64)> = set
        .majors
        .iter()
        .filter_map(|t| Some((s.along(map.scale, t.value)?, t.value)))
        .collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    at
}

/// The width of one cell: the closest two ticks, or the whole axis for a single one.
fn pitch(at: &[(f64, f64)], length: f64) -> f64 {
    let gaps = at.windows(2).map(|w| w[1].0 - w[0].0);
    gaps.fold(length, f64::min)
}

impl Ctx<'_> {
    /// The angle the inner names are turned by and the share of their size they are written
    /// in: level while a little smaller fits their cells, else turned by 30 degrees while no
    /// less than 0.6 of the size fits along the axis, else upright. Origin writes them smaller
    /// than the outer row and turns those of `20995634__Fig2.opju` Graph4 by about 30 degrees;
    /// the rule it follows is not read.
    pub(super) fn table_fit(
        &self,
        labels: &[Vec<TextRun>],
        sets: &[TickSet],
        map: &AxisMap,
    ) -> (f64, f64) {
        let room = sets
            .first()
            .map_or(0.0, |set| pitch(&places(set, map), map.length));
        let widest = labels
            .iter()
            .map(|r| runs_width(self.metrics, r))
            .fold(0.0, f64::max);
        let share = |degrees: f64| {
            let along = widest * degrees.to_radians().cos();
            if along > room { room / along } else { 1.0 }
        };
        if share(0.0) >= 0.85 {
            (0.0, share(0.0))
        } else if share(30.0) >= 0.6 {
            (30.0, share(30.0))
        } else {
            (90.0, 1.0)
        }
    }

    /// Draws the outer row and the lines of the table under `side`, whose inner names reach
    /// `inner` away from the axis. Returns how far the table reaches.
    pub(super) fn tick_table(&mut self, axis: &m::Axis, table: &Table<'_>) -> f64 {
        let &Table {
            side,
            set,
            map,
            outer,
            inner,
            size,
        } = table;
        let at = places(set, map);
        let (Some(first), Some(last)) = (at.first(), at.last()) else {
            return inner;
        };
        let half = pitch(&at, map.length) / 2.0;
        let mut edges = vec![(first.0 - half).max(0.0)];
        edges.extend(at.windows(2).map(|w| (w[0].0 + w[1].0) / 2.0));
        edges.push((last.0 + half).min(map.length));
        let name = |v: f64| {
            let here = outer.majors.iter().find(|t| (t.value - v).abs() < 1e-9);
            here.map(|t| t.label.text.as_str())
        };
        let runs: Vec<Vec<TextRun>> = at
            .iter()
            .map(|&(_, v)| {
                let label = TickLabel {
                    text: name(v).unwrap_or_default().to_string(),
                    exponent: None,
                };
                label_runs(axis, &label, size)
            })
            .collect();
        let height = runs
            .iter()
            .map(|r| runs_height(self.metrics, r))
            .fold(0.0, f64::max);
        let top = inner + PAD;
        let bottom = top + height + 2.0 * PAD;
        let mut cmds: Vec<PathCommand> = Vec::new();
        let mut start = 0;
        for i in 0..at.len() {
            if name(at[i].1) == at.get(i + 1).and_then(|&(_, v)| name(v)) && i + 1 < at.len() {
                cmds.extend(line(side.at(edges[i + 1], 0.0), side.at(edges[i + 1], top)));
                continue;
            }
            cmds.extend(line(
                side.at(edges[i + 1], 0.0),
                side.at(edges[i + 1], bottom),
            ));
            let centre = (edges[start] + edges[i + 1]) / 2.0;
            let w = runs_width(self.metrics, &runs[i]);
            self.items.push(tick_label(
                side,
                centre,
                top + PAD,
                runs[i].clone(),
                (w, height),
                0.0,
            ));
            start = i + 1;
        }
        cmds.extend(line(side.at(edges[0], 0.0), side.at(edges[0], bottom)));
        let end = edges[edges.len() - 1];
        for d in [top, bottom] {
            cmds.extend(line(side.at(edges[0], d), side.at(end, d)));
        }
        self.items.push(Item::Path {
            commands: cmds,
            stroke: Some(stroke(color(axis.color), axis_width(axis))),
            fill: None,
        });
        let reach = side.at(0.0, bottom).y;
        if reach > self.page.1 {
            self.extent.1 = self
                .extent
                .1
                .max((reach + 2.0).ceil().min(2.0 * self.page.1));
        }
        bottom
    }
}
