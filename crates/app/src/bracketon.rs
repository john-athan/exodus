//! The significance brackets of a comparison on a graph that is already there.
//!
//! A graph shows the compared groups when one layer draws, for every group of a ticked pair,
//! exactly its values at one place of the x axis: a box of a box chart, or points (or one
//! column) that stand together. The brackets are lines placed by the axes' values with their
//! texts above, and the y range grows where they need room, all in one undo step.

use std::collections::BTreeSet;

use exodus_model::{Anchor, Folder, Layer, PlotKind, Project, Scale, Shape, TextLabel, Window};
use exodus_plot::{DataSource, ProjectData};
use exodus_scene::{ApproxMetrics, TextMetrics};

use crate::analysis::{Compared, p_text};
use crate::edit::AxisId;
use crate::figure::AxisKind;
use crate::objects::Objects;
use crate::plotstyle::{PlotEdit, StyleChange};
use crate::statgraph::{self, Bracket, segment};
use crate::view::Viewer;

/// How far a bracket's ends stand inside their groups' places, as [`statgraph::groups`] draws.
const INSET: f64 = 0.03;

/// The new brackets of one layer: what its objects become and the y range's new end.
pub(crate) struct Placed {
    pub row: usize,
    pub layer: usize,
    pub graph: String,
    after: Objects,
    to: Option<f64>,
}

struct Pair {
    a: usize,
    b: usize,
    text: String,
}

fn pairs(c: &Compared, ticked: u64, stars: bool) -> Vec<Pair> {
    (c.pairs.iter().take(crate::qualityview::MAX_TICKS))
        .enumerate()
        .filter(|(i, _)| ticked >> i & 1 == 1)
        .map(|(_, &(a, b, p))| Pair {
            a,
            b,
            text: if stars {
                statgraph::stars(p).to_string()
            } else {
                format!("p = {}", p_text(p))
            },
        })
        .collect()
}

fn finite(v: f64) -> bool {
    v.is_finite() && !exodus_model::is_missing(v)
}

/// Where on the x axis each group of `wanted` stands in `layer`: `None` when the layer does
/// not draw every one of them, `Some(Err)` when it draws them but not at one place each.
fn places(
    layer: &Layer,
    data: &ProjectData<'_>,
    c: &Compared,
    wanted: &BTreeSet<usize>,
) -> Option<Result<Vec<Option<f64>>, ()>> {
    let groups: Vec<Vec<f64>> = (c.values.iter())
        .map(|g| g.iter().copied().filter(|&v| finite(v)).collect())
        .collect();
    let mut out = vec![None; c.values.len()];
    let mut taken = BTreeSet::new();
    let mut spread = false;
    for &g in wanted {
        let mut boxes = 0;
        let found = layer.plots.iter().enumerate().find_map(|(i, p)| {
            boxes += usize::from(p.kind == PlotKind::Box);
            if taken.contains(&i) || p.kind == PlotKind::Bar {
                return None;
            }
            let y = data.values(&p.y)?;
            let x = p.x.as_ref().and_then(|x| data.values(x));
            let (begin, end) = p.rows.unwrap_or((0, y.len()));
            let rows = begin.min(y.len())..end.min(y.len());
            let drawn: Vec<(usize, f64)> =
                rows.filter(|&k| finite(y[k])).map(|k| (k, y[k])).collect();
            if !drawn.iter().map(|d| d.1).eq(groups[g].iter().copied()) {
                return None;
            }
            if p.kind == PlotKind::Box {
                return Some((i, Some(boxes as f64)));
            }
            let at: Vec<f64> = (drawn.iter())
                .filter_map(|&(k, _)| match &x {
                    Some(x) => x.get(k).copied().filter(|&v| finite(v)),
                    None => Some(p.row_x(k)),
                })
                .collect();
            let lo = at.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = at.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if at.len() != drawn.len() || hi - lo > 0.7 {
                return Some((i, None));
            }
            let mid = (lo + hi) / 2.0;
            let whole = mid.round();
            Some((
                i,
                Some(if (mid - whole).abs() < 0.25 {
                    whole
                } else {
                    mid
                }),
            ))
        });
        let (i, at) = found?;
        taken.insert(i);
        spread |= at.is_none();
        out[g] = at;
    }
    let mut seen: Vec<f64> = out.iter().flatten().copied().collect();
    seen.sort_by(f64::total_cmp);
    spread |= seen.windows(2).any(|w| w[1] - w[0] < 0.5);
    Some(if spread { Err(()) } else { Ok(out) })
}

/// The text's width as a fraction of the layer's frame.
fn width_of(t: &str, size: f64, layer: &Layer) -> f64 {
    let run = crate::paint::sans(t, size, false, exodus_scene::Color::BLACK);
    ApproxMetrics.width(&run) / layer.frame.width
}

fn is_bracket_line(s: &Shape) -> bool {
    s.anchor == Anchor::Data && s.from.1 == s.to.1 && s.from.0 < s.to.0
}

/// The layer's objects with the brackets of `pairs` that it does not have yet, and the y
/// range's new end. `None`: it has them all.
fn place(
    layer: &Layer,
    data: &ProjectData<'_>,
    at: &[Option<f64>],
    pairs: &[Pair],
) -> Option<(Objects, Option<f64>)> {
    let lines: Vec<&Shape> = layer.shapes.iter().filter(|s| is_bracket_line(s)).collect();
    let new: Vec<(f64, f64, &str)> = pairs
        .iter()
        .filter_map(|p| {
            let (a, z) = (at[p.a]?, at[p.b]?);
            Some((a.min(z), a.max(z), p.text.as_str()))
        })
        .filter(|&(a, z, _)| {
            !lines
                .iter()
                .any(|s| (s.from.0 - a - INSET).abs() < 0.01 && (s.to.0 - z + INSET).abs() < 0.01)
        })
        .collect();
    if new.is_empty() {
        return None;
    }
    let (from, to) = (layer.y.from, layer.y.to);
    let (x0, x1) = (layer.x.from, layer.x.to);
    let old = to - from;
    let size = match layer.y.label_size {
        s if s > 0.0 => (s * 0.9).min(16.0),
        _ => 16.0,
    };
    // The top of what is drawn: the values, their error bars, and brackets that are there.
    let mut base = f64::NEG_INFINITY;
    for p in &layer.plots {
        let Some(y) = data.values(&p.y) else { continue };
        let e = p.y_error.as_ref().and_then(|e| data.values(e));
        let (begin, end) = p.rows.unwrap_or((0, y.len()));
        for k in begin.min(y.len())..end.min(y.len()) {
            if finite(y[k]) {
                let e = e.as_ref().and_then(|e| e.get(k).copied());
                let e = e.filter(|&e| finite(e)).map_or(0.0, f64::abs);
                base = base.max(p.drawn_y(y[k] + e));
            }
        }
    }
    for s in (layer.shapes.iter()).filter(|s| s.anchor == Anchor::Data) {
        base = base.max(s.from.1).max(s.to.1);
    }
    // The texts that belong to brackets that are there: just above their line.
    let above_a_line = |t: &TextLabel| {
        let mid = x0 + (t.x + width_of(&t.text, t.size, layer) / 2.0) * (x1 - x0);
        let top = to - t.y * old;
        (lines.iter()).any(|s| {
            mid >= s.from.0 && mid <= s.to.0 && top > s.from.1 && top < s.from.1 + 0.15 * old
        })
    };
    let belonging: Vec<usize> = (0..layer.texts.len())
        .filter(|&i| above_a_line(&layer.texts[i]))
        .collect();
    for &i in &belonging {
        base = base.max(to - layer.texts[i].y * old);
    }
    let mut ends: Vec<f64> = new.iter().flat_map(|n| [n.0, n.1]).collect();
    ends.sort_by(f64::total_cmp);
    ends.dedup();
    let rank = |v: f64| ends.iter().position(|&e| e == v).map_or(0, |i| i + 1);
    let level = statgraph::levels(
        &(new.iter())
            .map(|n| Bracket {
                a: rank(n.0),
                b: rank(n.1),
                text: String::new(),
            })
            .collect::<Vec<_>>(),
    );
    let count = level.iter().max().map_or(0, |l| l + 1) as f64;
    let share = (0.6 / (count + 0.3)).min(0.085);
    let start = base + 0.02 * old;
    let need = (start - from) / (1.0 - share * (count + 0.3));
    let grown = (need > old).then(|| {
        let nice = crate::newgraph::auto_range(from, from + need, false).1;
        nice.max(from + need)
    });
    let range = grown.map_or(old, |t| t - from);
    let up = |v: f64| 1.0 - (v - from) / range;
    let mut after = Objects::of(layer);
    if grown.is_some() {
        // A text stays at its place on the page: those of the brackets follow their lines.
        for &i in &belonging {
            let value = to - layer.texts[i].y * old;
            after.texts[i].y = up(value);
        }
    }
    let tick = 0.03 * range;
    for (&(a, z, text), &l) in new.iter().zip(&level) {
        let h = start + share * range * (l as f64 + 0.35);
        let (a, z) = (a + INSET, z - INSET);
        after.shapes.push(segment((a, h), (z, h)));
        after.shapes.push(segment((a, h), (a, h - tick)));
        after.shapes.push(segment((z, h), (z, h - tick)));
        let fx = ((a + z) / 2.0 - x0) / (x1 - x0);
        after.texts.push(TextLabel {
            text: text.to_string(),
            x: fx - 0.5 * width_of(text, size, layer),
            y: up(h + 0.045 * range) - 0.6 * size / layer.frame.height,
            size,
            color: exodus_model::Rgba(0, 0, 0, 255),
            ..TextLabel::default()
        });
    }
    Some((after, grown))
}

fn graphs<'a>(f: &'a Folder, out: &mut Vec<&'a exodus_model::Graph>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            out.push(g);
        }
    }
    for f in &f.folders {
        graphs(f, out);
    }
}

/// The first graph of the project that shows the compared groups and lacks a ticked bracket,
/// or why there is none.
fn find(
    project: &Project,
    c: &Compared,
    ticked: u64,
    stars: bool,
) -> Result<(exodus_model::WindowId, usize, String, Objects, Option<f64>), String> {
    let pairs = pairs(c, ticked, stars);
    if pairs.is_empty() {
        return Err("Tick a pair first".into());
    }
    let wanted: BTreeSet<usize> = pairs.iter().flat_map(|p| [p.a, p.b]).collect();
    let data = ProjectData::from_project(project);
    let mut all = Vec::new();
    graphs(&project.root, &mut all);
    let mut why = None;
    for g in all {
        for (li, layer) in g.layers.iter().enumerate() {
            let Some(at) = places(layer, &data, c, &wanted) else {
                continue;
            };
            let linear = |a: &exodus_model::Axis| a.scale == Scale::Linear && a.from < a.to;
            let reason = match at {
                Err(()) => format!("{} does not draw each group at one place", g.name),
                Ok(_) if layer.exchanged => {
                    format!("{} has its X and Y axes exchanged", g.name)
                }
                Ok(_) if !linear(&layer.x) || !linear(&layer.y) => {
                    format!("{} has an axis that is not linear and ascending", g.name)
                }
                Ok(at) => match place(layer, &data, &at, &pairs) {
                    Some((after, to)) => return Ok((g.id, li, g.name.clone(), after, to)),
                    None => format!("{} has these brackets already", g.name),
                },
            };
            why.get_or_insert(reason);
        }
    }
    Err(why.unwrap_or_else(|| "No graph draws the values of these groups".into()))
}

impl Viewer {
    /// The graph the ticked brackets can be put on, or why there is none.
    pub(crate) fn bracket_target(&self, c: &Compared) -> Result<Placed, String> {
        let o = self.analysis.options;
        let (id, layer, graph, after, to) = find(&self.project, c, o.ticked, o.stars)?;
        let row = (0..self.rows.len())
            .find(|&r| self.window_id(r) == id)
            .ok_or_else(|| format!("{graph} is not in the project tree"))?;
        Ok(Placed {
            row,
            layer,
            graph,
            after,
            to,
        })
    }

    /// Puts the brackets on the graph that shows the groups, as one undo step.
    pub(crate) fn add_brackets_on(&mut self, c: &Compared) {
        let p = match self.bracket_target(c) {
            Ok(p) => p,
            Err(why) => {
                self.flash = Some(why);
                return;
            }
        };
        let Some(before) = self.layer_objects(p.row, p.layer) else {
            return;
        };
        let label = format!("Add brackets to {}", p.graph);
        let id = AxisId {
            graph: p.row,
            layer: p.layer,
            kind: AxisKind::Y,
        };
        let mut changes = Vec::new();
        if let Some(to) = p.to {
            let Some(mut axis) = (match self.window(p.row) {
                Some(Window::Graph(g)) => g.layers.get(p.layer).map(|l| l.y.clone()),
                _ => None,
            }) else {
                return;
            };
            let before = axis.clone();
            axis.to = to;
            changes.push(crate::edit::Change {
                axis: id,
                before,
                after: axis,
            });
        }
        crate::objects::mark_touched(self.window_id(p.row), p.layer);
        let edit = PlotEdit::Objects {
            before: Box::new(before),
            after: Box::new(p.after),
        };
        let cmd = crate::edit::Command {
            label: label.clone(),
            changes,
            fit: None,
            sheet: None,
            graph: None,
            style: Some(Box::new(StyleChange {
                graph: p.row,
                layer: 0,
                edits: vec![PlotEdit::Layers(vec![(p.layer, edit)])],
            })),
            tree: None,
        };
        let mut store = crate::interact::ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.relayout(&[p.row]);
        self.flash = Some(label);
    }
}
