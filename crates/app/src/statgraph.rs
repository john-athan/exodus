//! The graphs statistics make: a data sheet and the ordinary graph that draws it. Control
//! charts, a capability histogram, a histogram with a density curve and groups with
//! significance brackets. The inspector previews the same graph that Add writes. Pure.

use crate::analysis::letters;
use crate::newgraph::{self, COLORS, Source};
use exodus_model::{
    Anchor, Categories, Column, ColumnData, Designation, Folder, Graph, Layer, MISSING, Plot,
    PlotKind, PlotStyle, Project, Rect, Rgba, Shape, ShapeKind, Symbol, TextLabel, Window,
    WindowId, Workbook, Worksheet,
};
use exodus_scene::{ApproxMetrics, FontFamily, Scene, TextMetrics};

pub const DATA: Rgba = COLORS[0];
pub const LIMIT: Rgba = COLORS[1];
pub const CURVE: Rgba = COLORS[2];
pub const CENTRE: Rgba = COLORS[3];

/// How one series is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Line,
    /// Origin's "dash".
    Dashed,
    /// Line and small symbols; a line alone for long series.
    Run,
    Points,
    /// A large red dot on a point that breaks a rule.
    Flag,
    Bars,
}

/// One plot: its x and y columns (indices into [`Figure::columns`]).
#[derive(Clone, Copy, Debug)]
pub struct Series {
    pub x: usize,
    pub y: usize,
    pub look: Look,
    pub color: Rgba,
}

/// A text placed by the values under it: its left end at `x`, its middle at `y`; `centred`
/// puts its middle at `x`. `x` beyond the axis range stands right of the frame.
#[derive(Clone, Debug)]
pub struct Note {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub centred: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Figure {
    /// Name of the data sheet.
    pub sheet: String,
    /// Long name, designation and data of each column of that sheet.
    pub columns: Vec<(String, Designation, ColumnData)>,
    /// Long name of the graph.
    pub label: String,
    pub x_title: String,
    pub y_title: String,
    pub series: Vec<Series>,
    pub x: (f64, f64),
    pub y: (f64, f64),
    /// The x axis has ticks at the values of the first of these columns, each named by the
    /// second: the axis stays numeric, so points can stand beside their group's tick.
    pub names: Option<(usize, usize)>,
    pub notes: Vec<Note>,
    /// Lines in axis values: the significance brackets.
    pub shapes: Vec<Shape>,
    /// The value the brackets stand above; a small picture gives them more room.
    pub above: Option<f64>,
}

/// A range around the values, with round ends; `zero` holds the lower end at 0 for bars.
pub fn range(values: impl IntoIterator<Item = f64>, zero: bool) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in values {
        if v.is_finite() && !exodus_model::is_missing(v) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if zero {
        lo = lo.min(0.0);
    }
    newgraph::auto_range(lo, hi, zero)
}

/// A straight line in axis values.
pub fn segment(from: (f64, f64), to: (f64, f64)) -> Shape {
    Shape {
        kind: ShapeKind::Line,
        anchor: Anchor::Data,
        from,
        to,
        color: Some(Rgba(0, 0, 0, 255)),
        width: 1.0,
        ..Shape::default()
    }
}

/// The columns of the data sheet. `about` goes into the comment of the first one.
pub fn sheet_columns(f: &Figure, about: &str) -> Vec<Column> {
    f.columns
        .iter()
        .enumerate()
        .map(|(i, (long, designation, data))| Column {
            name: letters(i),
            long_name: long.clone(),
            designation: *designation,
            data: data.clone(),
            comments: if i == 0 {
                about.to_string()
            } else {
                String::new()
            },
            ..Column::default()
        })
        .collect()
}

/// The page and frame of a preview: smaller than the graph's, so that its text stays
/// readable when it is scaled into the inspector.
const PREVIEW: (f64, f64) = (440.0, 270.0);
const PREVIEW_FRAME: Rect = Rect {
    x: 66.0,
    y: 12.0,
    width: 292.0,
    height: 212.0,
};
/// Above this many rows a preview draws lines without symbols.
const SYMBOL_ROWS: usize = 400;
/// A longer sheet has no preview: drawing it every frame would hold the window.
pub const PREVIEW_ROWS: usize = 5_000;

impl Figure {
    fn rows(&self) -> usize {
        self.columns.first().map_or(0, |c| column_len(&c.2))
    }

    fn style(&self, s: &Series, rows: usize) -> (PlotKind, PlotStyle) {
        let mut st = PlotStyle {
            color: s.color,
            line_width: 1.0,
            symbol_size: 7.0,
            ..PlotStyle::default()
        };
        let kind = match s.look {
            Look::Line => {
                st.line_width = 1.5;
                PlotKind::Line
            }
            Look::Dashed => {
                st.line_width = 1.5;
                st.dash = vec![6.0, 3.0];
                PlotKind::Line
            }
            Look::Run if rows > SYMBOL_ROWS => PlotKind::Line,
            Look::Run => {
                st.symbol = Symbol::Circle;
                PlotKind::LineSymbol
            }
            Look::Points => {
                st.symbol = Symbol::Circle;
                st.symbol_size = 9.0;
                PlotKind::Scatter
            }
            Look::Flag => {
                st.symbol = Symbol::Circle;
                st.symbol_size = 11.0;
                PlotKind::Scatter
            }
            Look::Bars => {
                st.line_width = 0.5;
                st.color = Rgba(0x51, 0x51, 0x51, 255);
                st.fill = Some(Rgba(0xC8, 0xD4, 0xE4, 255));
                PlotKind::Column
            }
        };
        (kind, st)
    }

    /// The graph of the sheet `src`. `compact` is the preview's small page.
    pub fn graph(&self, src: &Source<'_>, name: &str, compact: bool) -> Graph {
        let (page, frame) = if compact {
            (PREVIEW, PREVIEW_FRAME)
        } else {
            (newgraph::PAGE, newgraph::FRAME)
        };
        let rows = self.columns.first().map_or(0, |c| column_len(&c.2));
        let plots = self
            .series
            .iter()
            .map(|s| {
                let (kind, style) = self.style(s, rows);
                Plot {
                    name: format!("{}_{}", src.book, src.columns[s.y].name),
                    kind,
                    x: Some(src.colref(s.x)),
                    y: src.colref(s.y),
                    style,
                    ..Plot::default()
                }
            })
            .collect();
        // The same text takes more of a small picture: the bracket levels are spread there.
        let spread = |v: f64| match self.above {
            Some(base) if compact && v > base => base + (v - base) * 1.75,
            _ => v,
        };
        let y_range = if compact && self.above.is_some() {
            newgraph::auto_range(self.y.0, spread(self.y.1), false)
        } else {
            self.y
        };
        let mut x = newgraph::axis(self.x, self.x_title.clone());
        let mut y = newgraph::axis(y_range, self.y_title.clone());
        y.side = exodus_model::AxisSide::Left;
        if let Some((at, labels)) = self.names {
            x.categories = Some(Categories::AtValues {
                at: src.colref(at),
                labels: src.colref(labels),
            });
            x.major_step = Some(1.0);
            x.minor_count = 0;
        }
        let (title_size, label_size, note_size) = if compact {
            (15.0, 13.0, 13.0)
        } else {
            (22.0, 18.0, 16.0)
        };
        for a in [&mut x, &mut y] {
            (a.title_size, a.label_size) = (title_size, label_size);
        }
        let texts = self
            .notes
            .iter()
            .map(|n| {
                let run = crate::paint::sans(&n.text, note_size, false, exodus_scene::Color::BLACK);
                debug_assert_eq!(run.family, FontFamily::Sans);
                let w = if n.centred {
                    ApproxMetrics.width(&run)
                } else {
                    0.0
                };
                let fx = (n.x - self.x.0) / (self.x.1 - self.x.0);
                let fy = 1.0 - (spread(n.y) - y_range.0) / (y_range.1 - y_range.0);
                TextLabel {
                    text: n.text.clone(),
                    x: fx - 0.5 * w / frame.width,
                    y: fy - 0.6 * note_size / frame.height,
                    size: note_size,
                    color: Rgba(0, 0, 0, 255),
                    ..TextLabel::default()
                }
            })
            .collect();
        Graph {
            id: WindowId::NONE,
            name: name.to_string(),
            label: self.label.clone(),
            width: page.0,
            height: page.1,
            layers: vec![Layer {
                frame,
                x,
                y,
                plots,
                texts,
                shapes: self
                    .shapes
                    .iter()
                    .map(|s| {
                        let mut s = s.clone();
                        (s.from.1, s.to.1) = (spread(s.from.1), spread(s.to.1));
                        s
                    })
                    .collect(),
                ..Layer::default()
            }],
            layout: None,
        }
    }

    /// The graph as it will look, drawn from a project that holds only its sheet.
    pub fn preview(&self) -> Option<Scene> {
        if self.rows() > PREVIEW_ROWS {
            return None;
        }
        let columns = sheet_columns(self, "");
        let id = WindowId(1);
        let src = Source {
            book: "Preview",
            book_id: id,
            sheet: &self.sheet,
            columns: &columns,
        };
        let graph = self.graph(&src, "Preview", true);
        let project = Project {
            root: Folder {
                windows: vec![Window::Workbook(Workbook {
                    id,
                    name: "Preview".into(),
                    label: String::new(),
                    sheets: vec![Worksheet {
                        name: self.sheet.clone(),
                        columns,
                    }],
                })],
                ..Folder::default()
            },
            ..Project::default()
        };
        let data = exodus_plot::ProjectData::from_project(&project);
        exodus_plot::layout(&graph, &data, &ApproxMetrics).ok()
    }
}

fn column_len(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

/// Numeric columns filled with missing values to one length.
pub fn padded(mut v: Vec<f64>, len: usize) -> ColumnData {
    v.resize(len.max(v.len()), MISSING);
    ColumnData::Numeric(v)
}

/// One bracket between the groups at `a` and `b` (positions counted from 1) and its text.
#[derive(Clone, Debug)]
pub struct Bracket {
    pub a: usize,
    pub b: usize,
    pub text: String,
}

/// The level of each bracket: shorter ones first and low, none touching another of its level.
pub fn levels(brackets: &[Bracket]) -> Vec<usize> {
    let ends = |b: &Bracket| (b.a.min(b.b), b.a.max(b.b));
    let mut order: Vec<usize> = (0..brackets.len()).collect();
    order.sort_by_key(|&i| {
        let (lo, hi) = ends(&brackets[i]);
        (hi - lo, lo)
    });
    let mut used: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut out = vec![0; brackets.len()];
    for i in order {
        let (lo, hi) = ends(&brackets[i]);
        let free = used
            .iter()
            .position(|l| l.iter().all(|&(a, b)| hi < a || lo > b));
        let level = free.unwrap_or_else(|| {
            used.push(Vec::new());
            used.len() - 1
        });
        used[level].push((lo, hi));
        out[i] = level;
    }
    out
}

/// Sideways offsets so that points of one group that are close in value do not cover each
/// other. The same values always give the same picture.
fn swarm(values: &[f64], near: f64) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut out = vec![0.0; values.len()];
    let mut at = 0u32;
    for (k, &i) in order.iter().enumerate() {
        at = match k {
            0 => 0,
            _ if values[i] - values[order[k - 1]] < near => at + 1,
            _ => 0,
        };
        // 0, +1, -1, +2, -2 ..., wrapping before it leaves the group's place.
        let step: u32 = at % 9;
        let side = if step % 2 == 1 { 1.0 } else { -1.0 };
        out[i] = side * f64::from(step.div_ceil(2)) * 0.06;
    }
    out
}

/// The points of each group with a bar at its mean, and the brackets above them.
pub fn groups(
    names: &[String],
    values: &[Vec<f64>],
    brackets: &[Bracket],
    y_title: &str,
    label: &str,
) -> Figure {
    let present: Vec<Vec<f64>> = values
        .iter()
        .map(|g| {
            g.iter()
                .copied()
                .filter(|v| !exodus_model::is_missing(*v) && v.is_finite())
                .collect()
        })
        .collect();
    let all = || present.iter().flatten().copied();
    let lo = all().fold(f64::INFINITY, f64::min);
    let hi = all().fold(f64::NEG_INFINITY, f64::max);
    let span = if hi > lo { hi - lo } else { hi.abs().max(1.0) };
    let level = levels(brackets);
    let top_level = level.iter().max().map_or(0, |l| l + 1);
    let step = 0.14 * span;
    let top = hi + 0.04 * span + step * top_level as f64;
    let y = range([lo - 0.02 * span, top], false);

    let rows = present
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(names.len());
    let mut texts = names.to_vec();
    texts.resize(rows, String::new());
    let mut columns = vec![(
        "Group".to_string(),
        Designation::Label,
        ColumnData::Text(texts),
    )];
    let mut series = Vec::new();
    for (g, (name, v)) in names.iter().zip(&present).enumerate() {
        let at = (g + 1) as f64;
        let x: Vec<f64> = swarm(v, 0.03 * span).iter().map(|d| at + d).collect();
        let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
        let first = columns.len();
        columns.push((format!("{name}, place"), Designation::X, padded(x, rows)));
        columns.push((name.clone(), Designation::Y, padded(v.clone(), rows)));
        columns.push((
            format!("{name}, mean at"),
            Designation::X,
            padded(vec![at - 0.3, at + 0.3], rows),
        ));
        columns.push((
            format!("{name}, mean"),
            Designation::Y,
            padded(vec![mean, mean], rows),
        ));
        let color = COLORS[g % COLORS.len()];
        series.push(Series {
            x: first,
            y: first + 1,
            look: Look::Points,
            color,
        });
        series.push(Series {
            x: first + 2,
            y: first + 3,
            look: Look::Line,
            color: Rgba(0, 0, 0, 255),
        });
    }
    let (mut shapes, mut notes) = (Vec::new(), Vec::new());
    let tick = 0.03 * (y.1 - y.0);
    for (b, &l) in brackets.iter().zip(&level) {
        let h = hi + 0.04 * span + step * (l as f64 + 0.35);
        let (a, z) = (b.a as f64, b.b as f64);
        // A little inwards, so that two brackets that meet at a group stay two.
        let (a, z) = (a.min(z) + 0.03, a.max(z) - 0.03);
        shapes.push(segment((a, h), (z, h)));
        shapes.push(segment((a, h), (a, h - tick)));
        shapes.push(segment((z, h), (z, h - tick)));
        notes.push(Note {
            x: (a + z) / 2.0,
            y: h + 0.045 * (y.1 - y.0),
            text: b.text.clone(),
            centred: true,
        });
    }
    let at = columns.len();
    columns.push((
        "Group at".to_string(),
        Designation::Disregard,
        padded((1..=names.len()).map(|g| g as f64).collect(), rows),
    ));
    Figure {
        sheet: "Points".into(),
        columns,
        label: label.to_string(),
        x_title: String::new(),
        y_title: y_title.to_string(),
        series,
        x: (0.4, names.len() as f64 + 0.6),
        y,
        names: Some((at, 0)),
        notes,
        shapes,
        above: Some(hi),
    }
}

/// Stars as GraphPad writes them.
pub fn stars(p: f64) -> &'static str {
    match p {
        p if p < 0.0001 => "****",
        p if p < 0.001 => "***",
        p if p < 0.01 => "**",
        p if p < 0.05 => "*",
        _ => "ns",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets_never_share_a_level_where_they_meet() {
        let b = |a, b| Bracket {
            a,
            b,
            text: String::new(),
        };
        // 1-2 and 3-4 share the lowest level; 2-3 touches both; 1-4 spans all.
        assert_eq!(levels(&[b(1, 4), b(1, 2), b(2, 3), b(3, 4)]), [2, 0, 1, 0]);
    }

    #[test]
    fn a_groups_figure_holds_every_value_and_previews() {
        let names = vec!["a".to_string(), "b".to_string()];
        let values = vec![vec![1.0, 1.001, 2.0, MISSING], vec![3.0, 4.0]];
        let f = groups(
            &names,
            &values,
            &[Bracket {
                a: 1,
                b: 2,
                text: stars(0.0005).into(),
            }],
            "y",
            "Groups",
        );
        let ColumnData::Numeric(v) = &f.columns[2].2 else {
            panic!()
        };
        assert_eq!(v.iter().filter(|v| **v != MISSING).count(), 3);
        assert_eq!(f.shapes.len(), 3);
        assert!(f.y.1 > 4.0);
        assert!(f.preview().is_some());
    }
}
