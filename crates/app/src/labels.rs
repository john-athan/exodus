//! Point labels of a plot: the controls of the Style panel and the items of the plot's and the
//! point's menus. `crates/plot/src/layout/labels.rs` draws them.
//!
//! Where Origin stores a plot's data labels is not known, so they are kept only for graphs made
//! here, which stay beside the file while they use them.

use crate::inspector::{segment, short};
use crate::paint::Painter;
use crate::plotstyle::{self, Prop};
use crate::view::Viewer;
use exodus_model::{ColumnRef, LabelAt, LabelFrom, PlotKind, PlotStyle, PointLabels, Window};
use exodus_scene::{HAlign, Rect};

/// Why a plot of a graph in the file takes no labels.
pub const NOT_STORED: &str = "Where Origin stores a plot's data labels has not been found, so they cannot be written into the file. A graph made in Exodus keeps them beside the file.";

/// Why labels cannot be put on this plot, or `None`.
pub fn refusal(at: &plotstyle::Where<'_>, kind: PlotKind) -> Option<String> {
    use PlotKind::*;
    if at.file {
        return Some(NOT_STORED.into());
    }
    (!matches!(
        kind,
        Line | Scatter | LineSymbol | Column | Bar | StackedColumn | Area | StackedArea
    ))
    .then(|| "Point labels are drawn for lines, symbols, columns, bars and areas.".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelCtl {
    /// Off (0), Y, X, row number or a column (4).
    From(u8),
    At(u8),
    Smaller,
    Larger,
    FewerPlaces,
    MorePlaces,
    Avoid,
    ColumnPrev,
    ColumnNext,
}

const FROM: [(&str, &str); 5] = [
    ("off", "Off"),
    ("y", "Y"),
    ("x", "X"),
    ("row", "Row"),
    ("column", "Column"),
];

const AT: [(&str, &str, LabelAt); 5] = [
    ("above", "Above", LabelAt::Above),
    ("below", "Below", LabelAt::Below),
    ("left", "Left", LabelAt::Left),
    ("right", "Right", LabelAt::Right),
    ("center", "Centre", LabelAt::Center),
];

impl LabelCtl {
    /// A control named as scripts do: `y`, `above`, `s+`, `avoid`.
    pub fn named(s: &str) -> Option<LabelCtl> {
        use LabelCtl::*;
        if let Some(i) = FROM.iter().position(|f| f.0 == s) {
            return Some(From(i as u8));
        }
        if let Some(i) = AT.iter().position(|a| a.0 == s) {
            return Some(At(i as u8));
        }
        Some(match s {
            "s-" => Smaller,
            "s+" => Larger,
            "d-" => FewerPlaces,
            "d+" => MorePlaces,
            "avoid" => Avoid,
            "col-" => ColumnPrev,
            "col+" => ColumnNext,
            _ => return None,
        })
    }

    pub fn tip(self) -> String {
        use LabelCtl::*;
        match self {
            From(0) => "No point labels".into(),
            From(1) => "Label each point with its Y value".into(),
            From(2) => "Label each point with its X value".into(),
            From(3) => "Label each point with its row number".into(),
            From(_) => "Label each point with the cell of a column in its row".into(),
            At(i) => format!(
                "Labels {} their points",
                match i {
                    0 => "above",
                    1 => "below",
                    2 => "left of",
                    3 => "right of",
                    _ => "on",
                }
            ),
            Smaller => "Smaller labels, by 1 pt".into(),
            Larger => "Larger labels, by 1 pt".into(),
            FewerPlaces => "One decimal place less; below none, the number as it is".into(),
            MorePlaces => "One decimal place more".into(),
            Avoid => "Leave out a label that would cover one drawn before it".into(),
            ColumnPrev => "The column before".into(),
            ColumnNext => "The column after".into(),
        }
    }
}

/// The height of the section: its caption and rows.
pub fn height(on: bool, column: bool) -> f64 {
    18.0 + 24.0 + if on { 3.0 * 29.0 } else { 0.0 } + if column { 29.0 } else { 0.0 }
}

/// The controls of the section whose caption stands at `y`.
pub fn controls(x: f64, y: f64, w: f64, on: bool, column: bool) -> Vec<(LabelCtl, Rect)> {
    let r = |x: f64, y: f64, width: f64| Rect {
        x,
        y,
        width,
        height: 24.0,
    };
    let fifth = w / 5.0;
    let mut y = y + 18.0;
    let mut v: Vec<(LabelCtl, Rect)> = (0..5)
        .map(|i| (LabelCtl::From(i), r(x + f64::from(i) * fifth, y, fifth)))
        .collect();
    if !on {
        return v;
    }
    y += 29.0;
    v.extend((0..5).map(|i| (LabelCtl::At(i), r(x + f64::from(i) * fifth, y, fifth))));
    y += 29.0;
    let right = x + w - 110.0;
    v.extend([
        (LabelCtl::Smaller, r(x, y, 26.0)),
        (LabelCtl::Larger, r(x + 84.0, y, 26.0)),
        (LabelCtl::FewerPlaces, r(right, y, 26.0)),
        (LabelCtl::MorePlaces, r(right + 84.0, y, 26.0)),
    ]);
    y += 29.0;
    v.push((LabelCtl::Avoid, r(x, y, w)));
    if column {
        y += 29.0;
        v.extend([
            (LabelCtl::ColumnPrev, r(x, y, 26.0)),
            (LabelCtl::ColumnNext, r(x + w - 26.0, y, 26.0)),
        ]);
    }
    v
}

fn from_index(l: Option<&PointLabels>) -> u8 {
    match l.map(|l| &l.from) {
        None => 0,
        Some(LabelFrom::Y) => 1,
        Some(LabelFrom::X) => 2,
        Some(LabelFrom::Row) => 3,
        Some(LabelFrom::Column(_)) => 4,
    }
}

/// Draws the section: `off` says which controls cannot be used.
pub fn draw(p: &mut Painter<'_>, controls: &[(LabelCtl, Rect)], style: &PlotStyle, off: bool) {
    let th = p.th;
    let l = style.labels.as_ref();
    let ink = if off { th.muted } else { th.text };
    for &(c, b) in controls {
        let (chosen, text) = match c {
            LabelCtl::From(i) => (from_index(l) == i, FROM[usize::from(i)].1),
            LabelCtl::At(i) => (
                l.is_some_and(|l| l.at == AT[usize::from(i)].2),
                AT[usize::from(i)].1,
            ),
            LabelCtl::Smaller | LabelCtl::FewerPlaces => (false, "-"),
            LabelCtl::Larger | LabelCtl::MorePlaces => (false, "+"),
            LabelCtl::Avoid => (l.is_some_and(|l| l.avoid_overlap), "Avoid overlap"),
            LabelCtl::ColumnPrev => (false, "-"),
            LabelCtl::ColumnNext => (false, "+"),
        };
        segment(p, b, chosen, false);
        short(p, b, text, 12.0, chosen, ink, HAlign::Center);
        // What stands between a stepper's buttons.
        let between = match (c, l) {
            (LabelCtl::Smaller, Some(l)) => Some((format!("{} pt", l.size), 54.0)),
            (LabelCtl::FewerPlaces, Some(l)) => Some((
                l.decimals.map_or("auto".into(), |d| {
                    format!("{d} place{}", if d == 1 { "" } else { "s" })
                }),
                54.0,
            )),
            (LabelCtl::ColumnPrev, Some(l)) => match &l.from {
                LabelFrom::Column(col) => {
                    let w = controls
                        .iter()
                        .find(|k| k.0 == LabelCtl::ColumnNext)
                        .map_or(54.0, |k| k.1.x - b.x - b.width - 4.0);
                    Some((col.column.clone(), w))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some((s, width)) = between {
            let r = Rect {
                x: b.x + b.width + 2.0,
                width,
                ..b
            };
            short(p, r, &s, 12.0, false, ink, HAlign::Center);
        }
    }
}

impl Viewer {
    /// The columns a plot's labels can come from: those of the sheet of its Y column, and the
    /// one in use.
    fn label_columns(&self, y: &ColumnRef) -> Vec<ColumnRef> {
        let sheet = self
            .project
            .root
            .find_workbook(y)
            .and_then(|b| b.sheets.iter().find(|s| s.name == y.sheet));
        sheet
            .map(|s| {
                let column = |c: &exodus_model::Column| ColumnRef {
                    column: c.name.clone(),
                    ..y.clone()
                };
                s.columns.iter().map(column).collect()
            })
            .unwrap_or_default()
    }

    /// Applies a control of the section to the selected plots.
    pub(crate) fn label_do(&mut self, ctl: LabelCtl) {
        let Some((y, now)) = self.selected_plot_labels() else {
            return;
        };
        let columns = self.label_columns(&y);
        let column = |step: usize, now: Option<&PointLabels>| {
            let at = now.and_then(|l| match &l.from {
                LabelFrom::Column(c) => columns.iter().position(|k| k.column == c.column),
                _ => None,
            });
            let n = columns.len().max(1);
            // Without one yet: the column after the Y column.
            let start = columns.iter().position(|k| k.column == y.column);
            let i = match at {
                Some(i) => (i + step) % n,
                None => (start.map_or(0, |i| i + 1)) % n,
            };
            columns.get(i).cloned()
        };
        let next = match ctl {
            LabelCtl::From(4) | LabelCtl::ColumnNext => column(1, now.as_ref()),
            LabelCtl::ColumnPrev => column(columns.len().saturating_sub(1), now.as_ref()),
            _ => None,
        };
        self.style_run(Prop::Labels, false, "Point labels", &move |s, _| {
            let from = match ctl {
                LabelCtl::From(0) => {
                    s.labels = None;
                    return;
                }
                LabelCtl::From(1) => Some(LabelFrom::Y),
                LabelCtl::From(2) => Some(LabelFrom::X),
                LabelCtl::From(3) => Some(LabelFrom::Row),
                _ => next.clone().map(LabelFrom::Column),
            };
            if let Some(from) = from {
                match &mut s.labels {
                    Some(l) => l.from = from,
                    None => s.labels = Some(PointLabels::new(from)),
                }
            }
            let Some(l) = &mut s.labels else {
                return;
            };
            match ctl {
                LabelCtl::At(i) => l.at = AT[usize::from(i.min(4))].2,
                LabelCtl::Smaller => l.size = (l.size - 1.0).max(4.0),
                LabelCtl::Larger => l.size = (l.size + 1.0).min(72.0),
                LabelCtl::FewerPlaces => l.decimals = l.decimals.and_then(|d| d.checked_sub(1)),
                LabelCtl::MorePlaces => l.decimals = Some(l.decimals.map_or(0, |d| (d + 1).min(9))),
                LabelCtl::Avoid => l.avoid_overlap = !l.avoid_overlap,
                _ => {}
            }
        });
    }

    fn selected_plot_labels(&self) -> Option<(ColumnRef, Option<PointLabels>)> {
        let crate::selection::Selection::Plot { graph, layer, plot } = self.sel else {
            return None;
        };
        let Some(Window::Graph(g)) = self.window(graph) else {
            return None;
        };
        let p = g.layers.get(layer)?.plots.get(plot)?;
        Some((p.y.clone(), p.style.labels.clone()))
    }

    /// What the point menu offers for row `row`: nothing where every point is labelled.
    pub(crate) fn label_item(
        &self,
        graph: usize,
        layer: usize,
        plot: usize,
        row: usize,
    ) -> Option<&'static str> {
        let Some(Window::Graph(g)) = self.window(graph) else {
            return None;
        };
        match &g.layers.get(layer)?.plots.get(plot)?.style.labels {
            None => Some("Label This Point"),
            Some(l) if l.rows.is_empty() => None,
            Some(l) if l.rows.binary_search(&row).is_ok() => Some("Remove This Label"),
            Some(_) => Some("Label This Point"),
        }
    }

    /// The plot menu's "Point Labels" (`row` is `None`) and the point menu's "Label This
    /// Point" or "Remove Label".
    pub(crate) fn toggle_labels(&mut self, row: Option<usize>) {
        self.style_run(Prop::Labels, false, "Point labels", &move |s, _| {
            let Some(row) = row else {
                // All points, unless all are labelled already.
                s.labels = match s.labels.take() {
                    Some(l) if l.rows.is_empty() => None,
                    Some(l) => Some(PointLabels {
                        rows: Vec::new(),
                        ..l
                    }),
                    None => Some(PointLabels::new(LabelFrom::Y)),
                };
                return;
            };
            match &mut s.labels {
                None => {
                    s.labels = Some(PointLabels {
                        rows: vec![row],
                        ..PointLabels::new(LabelFrom::Y)
                    });
                }
                Some(l) if !l.rows.is_empty() => {
                    match l.rows.binary_search(&row) {
                        Ok(i) => {
                            l.rows.remove(i);
                        }
                        Err(i) => l.rows.insert(i, row),
                    }
                    if l.rows.is_empty() {
                        s.labels = None;
                    }
                }
                Some(_) => {}
            }
        });
    }
}
