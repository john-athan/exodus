//! Figures of several layers: a second Y axis, panels in a grid, an inset, and what keeps the
//! layers of one figure together. Pure: graphs in, graphs out; `panelview.rs` joins it to the
//! window.
//!
//! A layer [`Link`]ed to another one is what Origin calls a linked layer: the right axis of a
//! double Y graph, a panel sharing the X axis, an inset.

use crate::figfit;
use crate::newgraph::{auto_range, step_for, title};
use exodus_model::{
    AxisSide, ColumnData, ColumnRef, Graph, Layer, Link, Plot, Project, Rect, Rgba, Scale,
    TextLabel, is_missing,
};
use exodus_scene::TextMetrics;
use std::collections::BTreeSet;

const BLACK: Rgba = Rgba(0, 0, 0, 255);

/// Points in a millimetre.
const MM: f64 = 72.0 / 25.4;

/// The numbers of a column, row by row.
fn values(p: &Project, c: &ColumnRef) -> Vec<Option<f64>> {
    let ok = |v: f64| (!is_missing(v) && v.is_finite()).then_some(v);
    match p.root.find_column(c).map(|c| &c.data) {
        Some(ColumnData::Numeric(v)) => v.iter().map(|&v| ok(v)).collect(),
        Some(ColumnData::Mixed(v)) => v
            .iter()
            .map(|c| match c {
                exodus_model::Cell::Number(v) => ok(*v),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The points a plot draws, as `(x, y)`.
pub(crate) fn points(p: &Project, plot: &Plot) -> Vec<(f64, f64)> {
    let ys = values(p, &plot.y);
    let xs = match &plot.x {
        Some(c) => values(p, c),
        None => (0..ys.len()).map(|k| Some(plot.row_x(k))).collect(),
    };
    let (begin, end) = plot.rows.unwrap_or((0, ys.len()));
    xs.into_iter()
        .zip(ys)
        .take(end)
        .skip(begin)
        .filter_map(|(x, y)| Some((x? + plot.x_offset, plot.drawn_y(y?))))
        .collect()
}

fn span(v: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    v.fold(None, |s, x| {
        let (lo, hi) = s.unwrap_or((x, x));
        Some((lo.min(x), hi.max(x)))
    })
}

fn y_span<'a>(p: &Project, plots: impl IntoIterator<Item = &'a Plot>) -> Option<(f64, f64)> {
    span(
        plots
            .into_iter()
            .flat_map(|pl| points(p, pl))
            .map(|(_, y)| y),
    )
}

/// Whether two curves differ so much in their values that one Y axis would flatten one of
/// them: the larger span or size is ten times the other one's.
pub fn ranges_differ(p: &Project, plots: &[Plot]) -> bool {
    let size: Vec<f64> = plots
        .iter()
        .filter_map(|pl| y_span(p, [pl]))
        .map(|(lo, hi)| lo.abs().max(hi.abs()))
        .filter(|&s| s > 0.0)
        .collect();
    let (lo, hi) = span(size.into_iter()).unwrap_or((1.0, 1.0));
    hi >= 10.0 * lo
}

/// Puts the axis range of a linear axis around `data`, keeping its direction.
fn rescale(a: &mut exodus_model::Axis, data: Option<(f64, f64)>, zero: bool) {
    let (Some((lo, hi)), Scale::Linear) = (data, a.scale) else {
        return;
    };
    let (from, to) = auto_range(lo, hi, zero);
    (a.from, a.to) = if a.from > a.to {
        (to, from)
    } else {
        (from, to)
    };
    a.major_step = step_for(from, to);
}

/// Where each plot of the graph is, after a change: `(layer, plot)` before to after.
type Moves = Vec<((usize, usize), Option<(usize, usize)>)>;

/// Rewrites the plot references (`\l(n)`, `\l(L.n)`, `%(n)`) of a text of layer `own`, which
/// is layer `now` after the change. A line that names a plot that is gone is left out.
fn remap(text: &str, own: usize, now: usize, moves: &Moves) -> String {
    let mut out = Vec::new();
    'line: for line in text.split("\r\n").flat_map(|l| l.split('\n')) {
        let mut done = String::new();
        let mut rest = line;
        loop {
            let at = ["\\l(", "\\L(", "%("]
                .iter()
                .filter_map(|m| rest.find(m).map(|i| (i, m.len())))
                .min();
            let Some((i, lead)) = at else { break };
            let Some(close) = rest[i + lead..].find(')') else {
                break;
            };
            done.push_str(&rest[..i + lead]);
            let body = &rest[i + lead..i + lead + close];
            let (reference, option) = body.split_at(body.find(',').unwrap_or(body.len()));
            let parsed = match reference.split_once('.') {
                Some((l, n)) => l
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .zip(n.trim().parse::<usize>().ok()),
                None => reference.trim().parse().ok().map(|n| (own + 1, n)),
            };
            match parsed.filter(|&(l, n)| l > 0 && n > 0) {
                Some((l, n)) => match moves.iter().find(|m| m.0 == (l - 1, n - 1)) {
                    Some((_, Some((nl, np)))) => {
                        if *nl == now {
                            done.push_str(&format!("{}{option})", np + 1));
                        } else {
                            done.push_str(&format!("{}.{}{option})", nl + 1, np + 1));
                        }
                    }
                    Some((_, None)) => continue 'line,
                    None => done.push_str(&format!("{body})")),
                },
                None => done.push_str(&format!("{body})")),
            }
            rest = &rest[i + lead + close + 1..];
        }
        done.push_str(rest);
        out.push(done);
    }
    out.join("\r\n")
}

/// Applies `moves` to every legend and text of the graph, whose layers were in the places
/// `was[new place]` before.
fn remap_graph(g: &mut Graph, was: &[usize], moves: &Moves) {
    for (now, l) in g.layers.iter_mut().enumerate() {
        let own = was.get(now).copied().unwrap_or(now);
        for t in l.legend.iter_mut().chain(&mut l.texts) {
            t.text = remap(&t.text, own, now, moves);
        }
        if l.legend.as_ref().is_some_and(|t| t.text.trim().is_empty()) {
            l.legend = None;
        }
    }
}

fn moves_of(g: &Graph) -> Moves {
    g.layers
        .iter()
        .enumerate()
        .flat_map(|(l, x)| (0..x.plots.len()).map(move |p| ((l, p), Some((l, p)))))
        .collect()
}

fn moved(moves: &mut Moves, from: (usize, usize), to: (usize, usize)) {
    for (old, new) in moves.iter_mut() {
        match *new {
            Some(n) if *old == from => {
                let _ = n;
                *new = Some(to);
            }
            Some((l, p)) if l == from.0 && p > from.1 => *new = Some((l, p - 1)),
            _ => {}
        }
    }
}

/// Whether layer `i` is the right hand Y axis of another one.
pub fn is_second_y(g: &Graph, i: usize) -> bool {
    g.layers.get(i).is_some_and(|l| {
        l.y.side == AxisSide::Right
            && l.link
                .is_some_and(|k| g.layers.get(k.layer).is_some_and(|p| p.frame == l.frame))
    })
}

/// Why plot `plot` of layer `layer` cannot go on a second Y axis, or `None`.
pub fn second_y_refusal(g: &Graph, layer: usize, plot: usize) -> Option<&'static str> {
    let l = g.layers.get(layer)?;
    let p = l.plots.get(plot)?;
    if g.layout.is_some() || l.polar.is_some() || l.space.is_some() || l.color_scale.is_some() {
        return Some("this kind of layer has no second Y axis");
    }
    if is_second_y(g, layer) {
        return Some("the plot is on the second Y axis already");
    }
    if l.plots.len() < 2 {
        return Some("it is the only plot of this Y axis");
    }
    if p.kind == exodus_model::PlotKind::Box || l.x.categories.is_some() {
        return Some("plots at named places share one Y axis");
    }
    if l.y.side == AxisSide::Right {
        return Some("this axis is at the right already");
    }
    None
}

/// The layer that is the second Y axis of `layer`, if there is one.
fn right_of(g: &Graph, layer: usize) -> Option<usize> {
    (0..g.layers.len())
        .find(|&i| is_second_y(g, i) && g.layers[i].link.is_some_and(|k| k.layer == layer))
}

fn colour_axis(a: &mut exodus_model::Axis, c: Rgba) {
    (a.color, a.label_color, a.title_color) = (c, c, c);
}

fn column_title(p: &Project, plot: &Plot) -> String {
    p.root
        .find_column(&plot.y)
        .map(title)
        .unwrap_or_else(|| plot.y.column.clone())
}

/// `g` with plot `plot` of layer `layer` on a second Y axis: a layer on the same frame whose X
/// axis is linked, the Y axis at the right. With one plot, the axis takes the plot's colour.
pub fn second_y(
    p: &Project,
    g: &Graph,
    layer: usize,
    plot: usize,
    metrics: &dyn TextMetrics,
) -> Result<Graph, String> {
    if let Some(why) = second_y_refusal(g, layer, plot) {
        return Err(why.into());
    }
    let mut out = g.clone();
    let mut moves = moves_of(g);
    let right = right_of(g, layer);
    let taken = out.layers[layer].plots.remove(plot);
    let name = column_title(p, &taken);
    let to = match right {
        Some(r) => {
            out.layers[r].plots.push(taken.clone());
            colour_axis(&mut out.layers[r].y, BLACK);
            r
        }
        None => {
            let under = &out.layers[layer];
            let mut x = under.x.clone();
            x.title = String::new();
            x.title_size = 0.0;
            x.title_offset = None;
            x.tick_labels_hidden = true;
            x.line.shown = false;
            x.opposite.shown = false;
            x.grid_major.shown = false;
            x.grid_minor.shown = false;
            x.breaks.clear();
            // A hidden axis needs no settings of its own.
            x.side = AxisSide::Bottom;
            x.position = exodus_model::AxisPosition::Frame;
            x.factor = None;
            x.categories = None;
            x.opposite_labels = None;
            x.label_formula = None;
            let mut y = under.y.clone();
            y.side = AxisSide::Right;
            y.scale = Scale::Linear;
            y.factor = None;
            y.title = name.clone();
            y.title_offset = None;
            y.breaks.clear();
            y.categories = None;
            y.opposite_labels = None;
            y.label_formula = None;
            y.line.shown = true;
            y.opposite.shown = false;
            y.grid_major.shown = false;
            y.grid_minor.shown = false;
            (y.from, y.to) = (0.0, 1.0);
            rescale(&mut y, y_span(p, [&taken]), false);
            colour_axis(&mut y, taken.style.color);
            out.layers.push(Layer {
                frame: under.frame,
                x,
                y,
                plots: vec![taken.clone()],
                link: Some(Link { layer, x: true }),
                ..Layer::default()
            });
            out.layers.len() - 1
        }
    };
    moved(
        &mut moves,
        (layer, plot),
        (to, out.layers[to].plots.len() - 1),
    );
    let zero = out.layers[layer].y.from.min(out.layers[layer].y.to) == 0.0;
    let left = y_span(p, &out.layers[layer].plots);
    let first = column_title(p, &out.layers[layer].plots[0]);
    let under = &mut out.layers[layer];
    if under.y.title == name {
        under.y.title = first;
    }
    // The line across from the left axis would lie on the right one.
    under.y.opposite.shown = false;
    rescale(&mut under.y, left, zero);
    if right.is_some() {
        let span = y_span(p, &out.layers[to].plots);
        rescale(&mut out.layers[to].y, span, false);
    }
    let was: Vec<usize> = (0..out.layers.len()).collect();
    remap_graph(&mut out, &was, &moves);
    // The legend goes inside the frame, clear of the curves of both axes.
    figfit::place_legend(p, &mut out, layer, metrics, false);
    Ok(out)
}

/// A new one-layer graph with every curve of another size than the first on a second Y axis
/// (all but the first when the sizes are alike).
pub fn split_y(p: &Project, g: Graph, metrics: &dyn TextMetrics) -> Graph {
    let Some(first) = g.layers.first().and_then(|l| l.plots.first()) else {
        return g;
    };
    let odd: Vec<Plot> = g.layers[0]
        .plots
        .iter()
        .skip(1)
        .filter(|pl| ranges_differ(p, &[first.clone(), (*pl).clone()]))
        .cloned()
        .collect();
    let take = if odd.is_empty() {
        g.layers[0].plots.iter().skip(1).cloned().collect()
    } else {
        odd
    };
    let mut out = g;
    for plot in take {
        if let Some(i) = out.layers[0].plots.iter().position(|x| *x == plot)
            && let Ok(next) = second_y(p, &out, 0, i, metrics)
        {
            out = next;
        }
    }
    out
}

/// `g` with plot `plot` of the second Y axis `layer` back on the first one; the second layer
/// goes when it holds no plot any more.
pub fn first_y(p: &Project, g: &Graph, layer: usize, plot: usize) -> Result<Graph, String> {
    if !is_second_y(g, layer) || g.layers[layer].plots.len() <= plot {
        return Err("the plot is not on a second Y axis".into());
    }
    let parent = g.layers[layer].link.map_or(0, |k| k.layer);
    let mut out = g.clone();
    let mut moves = moves_of(g);
    let taken = out.layers[layer].plots.remove(plot);
    out.layers[parent].plots.push(taken);
    let at = out.layers[parent].plots.len() - 1;
    moved(&mut moves, (layer, plot), (parent, at));
    let both = y_span(p, &out.layers[parent].plots);
    let zero = out.layers[parent].y.from.min(out.layers[parent].y.to) == 0.0;
    rescale(&mut out.layers[parent].y, both, zero);
    let mut was: Vec<usize> = (0..out.layers.len()).collect();
    if out.layers[layer].plots.is_empty() {
        let texts = out.layers[layer].texts.clone();
        out.layers[parent].texts.extend(texts);
        remove(&mut out, layer, &mut was, &mut moves);
    } else if out.layers[layer].plots.len() == 1 {
        let c = out.layers[layer].plots[0].style.color;
        colour_axis(&mut out.layers[layer].y, c);
    }
    remap_graph(&mut out, &was, &moves);
    Ok(out)
}

/// Takes layer `i` out; links and moves follow the new places.
fn remove(g: &mut Graph, i: usize, was: &mut Vec<usize>, moves: &mut Moves) {
    g.layers.remove(i);
    was.remove(i);
    for l in &mut g.layers {
        l.link = match l.link {
            Some(k) if k.layer == i => None,
            Some(k) if k.layer > i => Some(Link {
                layer: k.layer - 1,
                ..k
            }),
            k => k,
        };
    }
    for (_, new) in moves.iter_mut() {
        *new = match *new {
            Some((l, _)) if l == i => None,
            Some((l, p)) if l > i => Some((l - 1, p)),
            n => n,
        };
    }
}

/// `g` without layer `i` and what is on it.
pub fn delete_layer(g: &Graph, i: usize) -> Result<Graph, String> {
    if g.layout.is_some() || i >= g.layers.len() {
        return Err("there is no such layer".into());
    }
    if g.layers.len() < 2 {
        return Err("a graph keeps at least one layer".into());
    }
    let mut out = g.clone();
    let mut moves = moves_of(g);
    let mut was: Vec<usize> = (0..g.layers.len()).collect();
    remove(&mut out, i, &mut was, &mut moves);
    remap_graph(&mut out, &was, &moves);
    Ok(out)
}

/// The frames of all layers after layer `i` gets the frame `to`, so that the layers of one
/// figure stay aligned: a layer on the same frame follows it, an inset keeps its place inside,
/// a panel of the same column takes its left edge and width, one of the same row its top and
/// height.
pub fn aligned(g: &Graph, i: usize, to: Rect) -> Vec<Rect> {
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    let was = g.layers[i].frame;
    let linked = |a: usize, b: usize| {
        let parent = |x: usize| g.layers[x].link.map_or(x, |k| k.layer);
        parent(a) == parent(b) || parent(a) == b || a == parent(b)
    };
    let figure = g.layers.iter().any(|l| l.link.is_some());
    g.layers
        .iter()
        .enumerate()
        .map(|(j, l)| {
            let mut f = l.frame;
            let same = near(f.x, was.x)
                && near(f.y, was.y)
                && near(f.width, was.width)
                && near(f.height, was.height);
            let inside = f.x >= was.x
                && f.y >= was.y
                && f.x + f.width <= was.x + was.width
                && f.y + f.height <= was.y + was.height;
            if j == i || same {
                return to;
            }
            if inside && l.link.is_some_and(|k| k.layer == i) && was.width > 0.0 && was.height > 0.0
            {
                let (kx, ky) = (to.width / was.width, to.height / was.height);
                return Rect {
                    x: to.x + (f.x - was.x) * kx,
                    y: to.y + (f.y - was.y) * ky,
                    width: f.width * kx,
                    height: f.height * ky,
                };
            }
            // Only panels of one figure: layers that are linked, or stand in a column or row
            // of a figure that has links.
            if !(figure || linked(i, j)) {
                return f;
            }
            if near(f.x, was.x) && near(f.width, was.width) {
                (f.x, f.width) = (to.x, to.width);
            }
            if near(f.y, was.y) && near(f.height, was.height) {
                (f.y, f.height) = (to.y, to.height);
            }
            f
        })
        .collect()
}

/// How wide the page of a figure of panels is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageWidth {
    /// Origin's page, with Origin's text sizes.
    #[default]
    Origin,
    /// A journal's column width in millimetres, with text of 8 to 10 pt.
    Mm(u16),
}

pub const WIDTHS: [PageWidth; 4] = [
    PageWidth::Origin,
    PageWidth::Mm(85),
    PageWidth::Mm(114),
    PageWidth::Mm(174),
];

/// The choices of a figure of panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrange {
    pub columns: usize,
    /// 0 to 3: none, small, medium, large.
    pub gap: u8,
    pub shared_x: bool,
    pub letters: bool,
    pub width: PageWidth,
    /// Text, symbols and lines keep their size instead of shrinking with their panel.
    pub keep_text: bool,
}

impl Default for Arrange {
    fn default() -> Self {
        Arrange {
            columns: 1,
            gap: 1,
            shared_x: true,
            letters: true,
            width: PageWidth::Origin,
            keep_text: false,
        }
    }
}

/// The text sizes of a page: axis titles, tick labels, panel letters.
struct Sizes {
    title: f64,
    label: f64,
    letter: f64,
}

fn sizes(w: PageWidth) -> Sizes {
    match w {
        PageWidth::Origin => Sizes {
            title: 22.0,
            label: 18.0,
            letter: 22.0,
        },
        PageWidth::Mm(_) => Sizes {
            title: 9.0,
            label: 8.0,
            letter: 10.0,
        },
    }
}

/// The layers of one cell of the grid: a root layer and the layers linked to it, their links
/// counted within the cell.
pub type Cell = Vec<Layer>;

/// The cells a graph puts into a figure: each layer that is not linked, with those linked to
/// it.
pub fn cells_of(g: &Graph) -> Vec<Cell> {
    let root = |mut i: usize| {
        while let Some(k) = g.layers[i].link.filter(|k| k.layer < i) {
            // A panel that only shares X is a cell of its own.
            if !is_second_y(g, i) && !inside(g.layers[i].frame, g.layers[k.layer].frame) {
                break;
            }
            i = k.layer;
        }
        i
    };
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..g.layers.len() {
        let r = root(i);
        match out.iter_mut().find(|c| c.0 == r) {
            Some(c) => c.1.push(i),
            None => out.push((r, vec![i])),
        }
    }
    out.into_iter()
        .map(|(_, members)| {
            members
                .iter()
                .enumerate()
                .map(|(at, &i)| {
                    let mut l = g.layers[i].clone();
                    l.link = l.link.filter(|_| at > 0).and_then(|k| {
                        members
                            .iter()
                            .position(|&m| m == k.layer)
                            .map(|layer| Link { layer, ..k })
                    });
                    // The plots another cell's legend named are out of its reach.
                    for t in l.legend.iter_mut().chain(&mut l.texts) {
                        t.text = renumber_layers(&t.text, &members);
                    }
                    l
                })
                .collect()
        })
        .collect()
}

fn inside(a: Rect, b: Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.width <= b.x + b.width && a.y + a.height <= b.y + b.height
}

/// `\l(L.n)` of a layer of `members` counted within them.
fn renumber_layers(text: &str, members: &[usize]) -> String {
    let mut out = text.to_string();
    for (at, &m) in members.iter().enumerate() {
        for lead in ["\\l(", "%("] {
            out = out.replace(
                &format!("{lead}{}.", m + 1),
                &format!("{lead}\u{1}{}.", at + 1),
            );
        }
    }
    out.replace('\u{1}', "")
}

/// Sets the text sizes of a layer to `s`, and line widths and symbols with them.
fn resize(l: &mut Layer, s: &Sizes) {
    let was = l.y.label_size.max(l.x.label_size);
    let k = if was > 0.0 { s.label / was } else { 1.0 };
    if (k - 1.0).abs() < 1e-9 {
        return;
    }
    for a in [&mut l.x, &mut l.y] {
        a.title_size = if a.title.is_empty() { 0.0 } else { s.title };
        a.label_size = s.label;
        a.title_offset = None;
        a.tick_length *= k;
        a.line_width *= k.max(0.5);
        a.opposite_width = a.opposite_width.map(|w| w * k.max(0.5));
    }
    for t in l.legend.iter_mut().chain(&mut l.texts) {
        t.size = (t.size * k).round();
    }
    for p in &mut l.plots {
        p.style.symbol_size *= k.max(0.45);
        p.style.line_width = (p.style.line_width * k.max(0.5)).max(0.5);
    }
    for sh in &mut l.shapes {
        sh.width *= k.max(0.5);
    }
}

/// The rectangles a layer takes: its frame, and the tables, pictures and colour scale that
/// may lie beside it.
fn room(l: &Layer) -> impl Iterator<Item = Rect> + '_ {
    let f = l.frame;
    let between = move |a: (f64, f64), b: (f64, f64)| Rect {
        x: f.x + a.0.min(b.0) * f.width,
        y: f.y + a.1.min(b.1) * f.height,
        width: (b.0 - a.0).abs() * f.width,
        height: (b.1 - a.1).abs() * f.height,
    };
    std::iter::once(f)
        .chain(l.tables.iter().map(move |t| between(t.from, t.to)))
        .chain(l.pictures.iter().map(move |p| between(p.from, p.to)))
        .chain(
            l.color_scale
                .iter()
                .map(move |c| between((c.x, c.y), (c.x + c.width, c.y + c.height))),
        )
}

/// The rectangle that holds all of `frames`.
fn union(frames: impl Iterator<Item = Rect>) -> Rect {
    frames
        .reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        })
        .unwrap_or_default()
}

fn or(size: f64, default: f64) -> f64 {
    if size > 0.0 { size } else { default }
}

/// Shrinks the texts, symbols and lines of a layer by `k`, as its frame shrinks.
fn scale(l: &mut Layer, k: f64) {
    if k >= 0.999 {
        return;
    }
    let width = |w: f64| if w > 0.0 { (w * k).max(0.25) } else { w };
    for a in [&mut l.x, &mut l.y] {
        a.title_size = or(a.title_size, figfit::TITLE_SIZE) * k;
        a.label_size = or(a.label_size, figfit::LABEL_SIZE) * k;
        a.title_offset = None;
        a.tick_length *= k;
        a.line_width = width(a.line_width);
        a.opposite_width = a.opposite_width.map(width);
    }
    if let Some(t) = l.legend.as_mut() {
        t.size = or(t.size, figfit::LEGEND_SIZE) * k;
    }
    for t in &mut l.texts {
        t.size = or(t.size, figfit::TEXT_SIZE) * k;
    }
    for p in &mut l.plots {
        p.style.symbol_size *= k;
        p.style.line_width = width(p.style.line_width);
    }
    for sh in &mut l.shapes {
        sh.width = width(sh.width);
    }
}

/// Keeps the axis titles and free texts of a panel no longer than the panel.
fn keep_inside(l: &mut Layer, metrics: &dyn TextMetrics) {
    let f = l.frame;
    for (a, side) in [(&mut l.x, f.width), (&mut l.y, f.height)] {
        let size = or(a.title_size, figfit::TITLE_SIZE);
        let long = a
            .title
            .lines()
            .map(|t| figfit::text_width(metrics, t, size))
            .fold(0.0, f64::max);
        if long > side {
            a.title_size = size * side / long;
        }
    }
    for t in &mut l.texts {
        let mut size = or(t.size, figfit::TEXT_SIZE);
        let long = |size: f64| {
            t.text
                .lines()
                .map(|s| figfit::text_width(metrics, s, size))
                .fold(0.0, f64::max)
        };
        if long(size) > f.width * 0.95 {
            size *= f.width * 0.95 / long(size);
            t.size = size;
        }
        if t.rotation == 0.0 {
            let w = long(size) / f.width;
            let h = size * 1.2 * t.text.lines().count().max(1) as f64 / f.height;
            t.x = t.x.clamp(0.0, (1.0 - w).max(0.0));
            t.y = t.y.clamp(0.0, (1.0 - h).max(0.0));
        }
    }
}

/// How far the texts of a figure reach out of a frame: left, right, above, below.
fn overhang(p: &Project, g: &Graph, frame: Rect, metrics: &dyn TextMetrics) -> [f64; 4] {
    figfit::text_boxes(p, g, metrics)
        .iter()
        .fold([0.0; 4], |m: [f64; 4], b| {
            [
                m[0].max(frame.x - b.x),
                m[1].max(b.x + b.width - (frame.x + frame.width)),
                m[2].max(frame.y - b.y),
                m[3].max(b.y + b.height - (frame.y + frame.height)),
            ]
        })
}

/// A figure of `cells` in a grid, row by row, on one page. The room between the panels is
/// what their texts take, so that no text of one panel reaches into another.
pub fn arrange(
    p: &Project,
    cells: &[Cell],
    how: &Arrange,
    name: &str,
    metrics: &dyn TextMetrics,
) -> Graph {
    let s = sizes(how.width);
    let columns = how.columns.clamp(1, cells.len().max(1));
    let rows = cells.len().div_ceil(columns);
    let page_w = match how.width {
        PageWidth::Origin => crate::newgraph::PAGE.0,
        PageWidth::Mm(mm) => f64::from(mm) * MM,
    };
    let mut cells: Vec<Cell> = cells.to_vec();
    // A journal's width has sizes of its own; Origin's page shrinks what the panels shrink.
    if !how.keep_text && how.width != PageWidth::Origin {
        for l in cells.iter_mut().flatten() {
            resize(l, &s);
        }
    }
    let by_frame = !how.keep_text && how.width == PageWidth::Origin;
    let label = cells
        .iter()
        .flatten()
        .map(|l| or(l.y.label_size.max(l.x.label_size), figfit::LABEL_SIZE))
        .fold(figfit::LABEL_SIZE, f64::max);
    let x_all = how
        .shared_x
        .then(|| {
            span(
                cells
                    .iter()
                    .filter_map(|c| c.first())
                    .flat_map(|l| [l.x.from, l.x.to]),
            )
        })
        .flatten();
    // Left, right, top, bottom; between columns, between rows.
    let guess = if by_frame && columns > 1 { 0.6 } else { 1.0 } * label;
    let mut margin = [guess * 4.6, guess * 1.5, guess * 1.2, guess * 3.6];
    let mut between = [guess * 5.0, guess];
    let mut built: Vec<Cell> = Vec::new();
    let mut height = 0.0;
    for turn in 0..4 {
        let width = ((page_w - margin[0] - margin[1] - between[0] * (columns - 1) as f64)
            / columns as f64)
            .max(20.0);
        // Stacked panels are flat, a single row or a grid near 4:3.
        height = if columns == 1 && rows > 1 {
            width * if rows == 2 { 0.45 } else { 0.32 }
        } else {
            width * 0.75
        };
        built.clear();
        // What reaches out of each panel, and the largest share any panel was shrunk to.
        let mut out = Vec::new();
        let mut share: f64 = 0.0;
        for (k, cell) in cells.iter().enumerate() {
            let (row, col) = (k / columns, k % columns);
            let frame = Rect {
                x: margin[0] + col as f64 * (width + between[0]),
                y: margin[2] + row as f64 * (height + between[1]),
                width,
                height,
            };
            // The room the layers of the cell take together: an inset or a second layer
            // beside the first stays within the panel.
            let root = union(cell.iter().flat_map(room));
            let shrink = if by_frame && root.width > 0.0 && root.height > 0.0 {
                ((width / root.width) * (height / root.height))
                    .sqrt()
                    .clamp(0.2, 1.0)
            } else {
                1.0
            };
            share = share.max(shrink);
            let mut layers: Vec<Layer> = Vec::new();
            for (at, l) in cell.iter().enumerate() {
                let mut l = l.clone();
                scale(&mut l, shrink);
                // A layer keeps its place in the room of the cell.
                l.frame = if root.width <= 0.0 || root.height <= 0.0 {
                    frame
                } else {
                    Rect {
                        x: frame.x + (l.frame.x - root.x) / root.width * width,
                        y: frame.y + (l.frame.y - root.y) / root.height * height,
                        width: l.frame.width / root.width * width,
                        height: l.frame.height / root.height * height,
                    }
                };
                if let Some((lo, hi)) = x_all.filter(|_| {
                    at == 0 || l.frame == layers.first().map_or(frame, |a: &Layer| a.frame)
                }) {
                    (l.x.from, l.x.to) = if l.x.from > l.x.to {
                        (hi, lo)
                    } else {
                        (lo, hi)
                    };
                    l.x.major_step = step_for(lo, hi);
                    // Only the lowest panel of a column labels the shared axis.
                    if k + columns < cells.len() {
                        l.x.title = String::new();
                        l.x.title_size = 0.0;
                        l.x.title_offset = None;
                        l.x.tick_labels_hidden = true;
                    }
                }
                keep_inside(&mut l, metrics);
                layers.push(l);
            }
            if how.letters {
                let letter = char::from(b'a' + (k % 26) as u8);
                layers[0].texts.push(TextLabel {
                    text: format!("({letter})"),
                    x: 0.02,
                    y: 0.03,
                    size: (s.letter * shrink).max(6.0),
                    color: BLACK,
                    ..TextLabel::default()
                });
            }
            let mut alone = Graph {
                width: page_w,
                height: margin[2] + rows as f64 * (height + between[1]) + margin[3],
                layers,
                ..Graph::default()
            };
            for li in 0..alone.layers.len() {
                figfit::place_legend(p, &mut alone, li, metrics, false);
            }
            out.push(overhang(p, &alone, frame, metrics));
            built.push(alone.layers);
        }
        if turn == 3 {
            break;
        }
        let unit = label * if by_frame { share.max(0.2) } else { 1.0 };
        let pad = unit * 0.35;
        let gap = unit * [0.0, 0.6, 1.6, 3.0][usize::from(how.gap.min(3))];
        let most = |side: usize, take: &dyn Fn(usize) -> bool| {
            out.iter()
                .enumerate()
                .filter(|(k, _)| take(*k))
                .map(|(_, o)| o[side])
                .fold(0.0, f64::max)
        };
        let next = [
            most(0, &|k| k % columns == 0) + pad,
            most(1, &|k| k % columns == columns - 1) + pad,
            most(2, &|k| k / columns == 0) + pad,
            most(3, &|k| k / columns == rows - 1) + pad,
        ];
        let apart = [
            most(0, &|k| k % columns > 0) + most(1, &|k| k % columns + 1 < columns) + pad + gap,
            most(2, &|k| k / columns > 0) + most(3, &|k| k / columns + 1 < rows) + pad + gap,
        ];
        // From the second turn on the room only grows, so the last layout fits.
        for (m, n) in margin.iter_mut().zip(next) {
            *m = if turn == 0 { n } else { m.max(n) };
        }
        for (m, n) in between.iter_mut().zip(apart) {
            *m = if turn == 0 { n } else { m.max(n) };
        }
    }
    let mut layers: Vec<Layer> = Vec::new();
    for (k, cell) in built.into_iter().enumerate() {
        let base = layers.len();
        let count = cell.len();
        for (at, mut l) in cell.into_iter().enumerate() {
            l.link = l.link.map(|k| Link {
                layer: k.layer + base,
                ..k
            });
            // Its legends name plots by the layer's place in the figure.
            for t in l.legend.iter_mut().chain(&mut l.texts) {
                t.text = shift_layers(&t.text, count, base);
            }
            if how.shared_x && at == 0 && k > 0 && x_all.is_some() {
                l.link = Some(Link { layer: 0, x: true });
            }
            layers.push(l);
        }
    }
    Graph {
        id: exodus_model::WindowId::NONE,
        name: name.to_string(),
        label: String::new(),
        width: page_w,
        height: margin[2] + rows as f64 * height + between[1] * (rows - 1) as f64 + margin[3],
        layers,
        layout: None,
    }
}

/// `\l(L.n)` with `L` up to `count` moved on by `by`.
fn shift_layers(text: &str, count: usize, by: usize) -> String {
    if by == 0 {
        return text.to_string();
    }
    let mut out = text.to_string();
    for l in (1..=count).rev() {
        for lead in ["\\l(", "%("] {
            out = out.replace(&format!("{lead}{l}."), &format!("{lead}{}.", l + by));
        }
    }
    out
}

/// A cell per plot of `l`, for "one panel per column": the plot alone, the Y axis titled and
/// scaled after it, no legend.
pub fn panels_of(p: &Project, l: &Layer) -> Vec<Cell> {
    l.plots
        .iter()
        .map(|plot| {
            let mut one = l.clone();
            one.plots = vec![plot.clone()];
            one.legend = None;
            one.texts.clear();
            one.link = None;
            one.y.title = column_title(p, plot);
            let zero = matches!(
                plot.kind,
                exodus_model::PlotKind::Column | exodus_model::PlotKind::StackedColumn
            );
            rescale(&mut one.y, y_span(p, [plot]), zero);
            vec![one]
        })
        .collect()
}

/// The part of the X range of a layer where its curves change the most, a tenth of it wide.
fn busiest(p: &Project, l: &Layer) -> (f64, f64) {
    let (lo, hi) = (l.x.from.min(l.x.to), l.x.from.max(l.x.to));
    let wide = (hi - lo) * 0.1;
    // Each step between two samples, at its middle, as a share of the curve's own height.
    let mut steps: Vec<(f64, f64)> = Vec::new();
    for plot in &l.plots {
        let mut at = points(p, plot);
        at.retain(|q| q.0 >= lo && q.0 <= hi);
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some((low, high)) = span(at.iter().map(|q| q.1)) else {
            continue;
        };
        if high > low {
            steps.extend(at.windows(2).map(|w| {
                (
                    (w[0].0 + w[1].0) / 2.0,
                    (w[1].1 - w[0].1).abs() / (high - low),
                )
            }));
        }
    }
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut best, mut sum, mut first) = ((0.0, (lo + hi) / 2.0), 0.0, 0);
    for i in 0..steps.len() {
        sum += steps[i].1;
        while steps[i].0 - steps[first].0 > wide {
            sum -= steps[first].1;
            first += 1;
        }
        if sum > best.0 {
            best = (sum, (steps[first].0 + steps[i].0) / 2.0);
        }
    }
    let from = (best.1 - wide / 2.0).clamp(lo, (hi - wide).max(lo));
    (from, from + wide)
}

/// The X range of the chosen rows, where they are points of the layer's plots.
pub fn range_of_rows(
    p: &Project,
    l: &Layer,
    book: exodus_model::WindowId,
    sheet: &str,
    rows: &BTreeSet<usize>,
) -> Option<(f64, f64)> {
    let mut xs = Vec::new();
    for plot in &l.plots {
        if plot.y.book_id != book || plot.y.sheet != sheet {
            continue;
        }
        match &plot.x {
            Some(c) => {
                let v = values(p, c);
                xs.extend(rows.iter().filter_map(|&r| v.get(r).copied().flatten()));
            }
            None => xs.extend(rows.iter().map(|&r| plot.row_x(r))),
        }
    }
    span(xs.into_iter()).filter(|(lo, hi)| hi > lo)
}

/// `g` with a small layer inside layer `parent` showing the same plots over `range` of X (the
/// part where they change the most when none is given), in the corner where the fewest points
/// and the legend are in its way.
pub fn inset(
    p: &Project,
    g: &Graph,
    parent: usize,
    range: Option<(f64, f64)>,
) -> Result<Graph, String> {
    let Some(under) = g.layers.get(parent) else {
        return Err("there is no such layer".into());
    };
    if g.layout.is_some()
        || under.polar.is_some()
        || under.space.is_some()
        || under.plots.is_empty()
    {
        return Err("an inset needs a layer of plots".into());
    }
    if under.color_scale.is_some() || under.x.scale != Scale::Linear {
        return Err("an inset is made of plots on a linear X axis".into());
    }
    let f = under.frame;
    let (w, h) = (f.width * 0.36, f.height * 0.34);
    let along = |v: f64, a: f64, b: f64| if a == b { 0.0 } else { (v - a) / (b - a) };
    let all: Vec<(f64, f64)> = under
        .plots
        .iter()
        .flat_map(|pl| points(p, pl))
        .map(|(x, y)| {
            (
                f.x + along(x, under.x.from, under.x.to) * f.width,
                f.y + f.height - along(y, under.y.from, under.y.to) * f.height,
            )
        })
        .collect();
    let legend = under
        .legend
        .as_ref()
        .map(|t| (f.x + t.x * f.width, f.y + t.y * f.height));
    // Room inside the frame for the inset's own tick labels, left of and below it.
    let (pad_l, pad_b) = (f.width * 0.09, f.height * 0.09);
    let (near_x, near_y) = (f.x + pad_l, f.y + f.height * 0.04);
    let far_x = f.x + f.width * 0.96 - w;
    let far_y = f.y + f.height - pad_b - h;
    let corner = [
        (far_x, near_y),
        (near_x, near_y),
        (far_x, far_y),
        (near_x, far_y),
    ]
    .into_iter()
    .min_by_key(|&(x, y)| {
        let hit = |&(px, py): &(f64, f64)| {
            px >= x - pad_l && px <= x + w && py >= y && py <= y + h + pad_b
        };
        let text = legend.is_some_and(|(lx, ly)| {
            hit(&(lx, ly)) || hit(&(lx + f.width * 0.15, ly + f.height * 0.05))
        });
        all.iter().filter(|p| hit(p)).count() + if text { all.len() + 1 } else { 0 }
    })
    .unwrap_or((far_x, near_y));
    let (lo, hi) = range.unwrap_or_else(|| busiest(p, under));
    // The inset's X axis runs the way its parent's does.
    let (from, to) = if under.x.from > under.x.to {
        (hi, lo)
    } else {
        (lo, hi)
    };
    let seen = span(
        under
            .plots
            .iter()
            .flat_map(|pl| points(p, pl))
            .filter(|&(x, _)| x >= lo && x <= hi)
            .map(|(_, y)| y),
    );
    let mut layer = Layer {
        frame: Rect {
            x: corner.0,
            y: corner.1,
            width: w,
            height: h,
        },
        x: under.x.clone(),
        y: under.y.clone(),
        plots: under.plots.clone(),
        link: Some(Link {
            layer: parent,
            x: false,
        }),
        ..Layer::default()
    };
    (layer.x.from, layer.x.to) = (from, to);
    layer.x.major_step = step_for(lo, hi);
    rescale(&mut layer.y, seen, false);
    for a in [&mut layer.x, &mut layer.y] {
        a.title = String::new();
        a.title_size = 0.0;
        a.title_offset = None;
        a.label_size = (a.label_size * 0.6).round();
        a.tick_length *= 0.6;
        a.breaks.clear();
        a.tick_labels_hidden = false;
        a.grid_major.shown = false;
        a.grid_minor.shown = false;
    }
    for pl in &mut layer.plots {
        pl.style.symbol_size *= 0.6;
    }
    let mut out = g.clone();
    out.layers.push(layer);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, Window, WindowId, Workbook, Worksheet};
    use exodus_plot::{ProjectData, layout_with_warnings};
    use exodus_scene::ApproxMetrics;

    fn project() -> Project {
        let col = |name: &str, v: &[f64]| Column {
            name: name.into(),
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        };
        let mut p = Project::default();
        p.root.windows.push(Window::Workbook(Workbook {
            id: WindowId(1),
            name: "Book1".into(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    col("A", &[0.0, 1.0, 2.0, 3.0]),
                    col("B", &[1.0, 2.0, 3.0, 4.0]),
                    col("C", &[100.0, 400.0, 200.0, 300.0]),
                ],
            }],
            ..Workbook::default()
        }));
        p
    }

    fn plot(c: &str, color: Rgba) -> Plot {
        let r = |c: &str| ColumnRef {
            book: "Book1".into(),
            book_id: WindowId(1),
            sheet: "Sheet1".into(),
            column: c.into(),
        };
        let mut p = Plot {
            x: Some(r("A")),
            y: r(c),
            ..Plot::default()
        };
        p.style.color = color;
        p
    }

    fn graph() -> Graph {
        let mut l = Layer {
            frame: Rect {
                x: 100.0,
                y: 50.0,
                width: 400.0,
                height: 300.0,
            },
            plots: vec![plot("B", BLACK), plot("C", Rgba(255, 0, 0, 255))],
            legend: Some(TextLabel {
                text: "\\l(1) %(1)\r\n\\l(2) strong".into(),
                ..TextLabel::default()
            }),
            ..Layer::default()
        };
        (l.x.from, l.x.to, l.y.from, l.y.to) = (0.0, 3.0, 0.0, 450.0);
        l.y.title = "B".into();
        Graph {
            width: 600.0,
            height: 400.0,
            layers: vec![l],
            ..Graph::default()
        }
    }

    /// The drawn words of a legend stay inside the frame, also with two samples in a line, which
    /// have a gap between them, and with wide sample lines.
    #[test]
    fn a_placed_legend_is_drawn_inside_its_frame() {
        for (text, wide) in [
            ("\\l(1) 80 K", 0.0),
            ("\\l(1) \\l(2) 80 K", 0.0),
            ("\\l(1) \\l(2) \\l(1) 120 K", 0.0),
            ("\\l(1) \\l(2) 80 K", 4.0),
        ] {
            let (p, mut g) = (project(), graph());
            let legend = g.layers[0].legend.as_mut().expect("legend");
            (legend.text, legend.size, legend.sample_width) = (text.into(), 20.0, wide);
            figfit::place_legend(&p, &mut g, 0, &ApproxMetrics, false);
            let f = g.layers[0].frame;
            let inside: Vec<Rect> = figfit::text_boxes(&p, &g, &ApproxMetrics)
                .into_iter()
                .filter(|b| b.x > f.x && b.y > f.y && b.y + b.height < f.y + f.height)
                .collect();
            assert!(!inside.is_empty(), "{text}: no words drawn");
            for b in inside {
                let (end, frame) = (b.x + b.width, f.x + f.width);
                assert!(end <= frame - 4.0, "{text}: ends at {end} of {frame}");
            }
        }
    }

    #[test]
    fn a_second_y_axis_and_back() {
        let (p, g) = (project(), graph());
        assert!(ranges_differ(&p, &g.layers[0].plots));
        let two = second_y(&p, &g, 0, 1, &ApproxMetrics).expect("second axis");
        assert_eq!(two.layers.len(), 2);
        let r = &two.layers[1];
        assert_eq!(r.link, Some(Link { layer: 0, x: true }));
        assert_eq!((r.y.side, r.y.title.as_str()), (AxisSide::Right, "C"));
        assert_eq!(r.y.label_color, Rgba(255, 0, 0, 255));
        assert!(two.layers[0].y.to < 10.0);
        assert_eq!(
            two.layers[0].legend.as_ref().expect("legend").text,
            "\\l(1) %(1)\r\n\\l(2.1) strong"
        );
        let one = first_y(&p, &two, 1, 0).expect("back");
        assert_eq!(one.layers.len(), 1);
        assert_eq!(
            one.layers[0].legend.as_ref().expect("legend").text,
            g.layers[0].legend.as_ref().expect("legend").text
        );
        assert!(second_y(&p, &one, 0, 0, &ApproxMetrics).is_ok());
    }

    #[test]
    fn panels_share_x_and_stay_aligned() {
        let (p, g) = (project(), graph());
        let how = Arrange::default();
        let cells = panels_of(&p, &g.layers[0]);
        let fig = arrange(&p, &cells, &how, "Graph2", &ApproxMetrics);
        assert_eq!(fig.layers.len(), 2);
        assert!(fig.layers[0].x.tick_labels_hidden && !fig.layers[1].x.tick_labels_hidden);
        assert_eq!(fig.layers[1].link, Some(Link { layer: 0, x: true }));
        assert_eq!(fig.layers[0].texts[0].text, "(a)");
        assert_eq!(fig.layers[1].texts[0].text, "(b)");
        let mut to = fig.layers[0].frame;
        to.x += 10.0;
        to.width -= 10.0;
        let f = aligned(&fig, 0, to);
        assert_eq!((f[1].x, f[1].width), (to.x, to.width));
        assert_eq!(f[1].y, fig.layers[1].frame.y);
    }

    #[test]
    fn an_inset_and_its_removal() {
        let (p, g) = (project(), graph());
        let with = inset(&p, &g, 0, None).expect("inset");
        let i = &with.layers[1];
        assert!(inside(i.frame, with.layers[0].frame));
        assert!(i.x.from > 0.0 && i.x.to < 3.0);
        assert_eq!(delete_layer(&with, 1).expect("removed"), g);
        assert!(delete_layer(&g, 0).is_err());
        let chosen = inset(&p, &g, 0, Some((1.0, 2.0))).expect("inset");
        assert_eq!((chosen.layers[1].x.from, chosen.layers[1].x.to), (1.0, 2.0));
    }

    /// Figures combined from 2, 3, 4 and 6 graphs of real files: no text of one panel reaches
    /// into another's, and every legend stays in its frame.
    #[test]
    fn combined_graphs_of_the_corpus_do_not_overlap() {
        let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .expect("corpus")
            .flatten()
            .map(|e| e.path())
            .filter(|f| f.metadata().is_ok_and(|m| m.len() < 4_000_000))
            .collect();
        files.sort();
        let mut done = [0usize; 4];
        let mut bad = Vec::new();
        for file in files {
            if done.iter().all(|&n| n >= 12) {
                break;
            }
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            let Ok(read) = exodus_opj::read_project(&bytes) else {
                continue;
            };
            let p = read.project;
            let data = ProjectData::from_project(&p);
            let graphs: Vec<&Graph> = p
                .root
                .all_windows()
                .into_iter()
                .filter_map(|w| match w {
                    Window::Graph(g)
                        if g.layout.is_none()
                            && !g.layers.is_empty()
                            && g.layers.iter().all(|l| l.space.is_none())
                            && g.layers.iter().any(|l| !l.plots.is_empty())
                            && layout_with_warnings(g, &data, &ApproxMetrics).is_ok() =>
                    {
                        Some(g)
                    }
                    _ => None,
                })
                .collect();
            for (slot, n) in [2, 3, 4, 6].into_iter().enumerate() {
                if graphs.len() < n || done[slot] >= 12 {
                    continue;
                }
                let cells: Vec<Cell> = graphs[..n].iter().flat_map(|g| cells_of(g)).collect();
                if cells.len() > 12 {
                    continue;
                }
                let how = Arrange {
                    columns: 2,
                    shared_x: false,
                    ..Arrange::default()
                };
                let fig = arrange(&p, &cells, &how, "Figure", &ApproxMetrics);
                if layout_with_warnings(&fig, &data, &ApproxMetrics).is_err() {
                    continue;
                }
                done[slot] += 1;
                // The layers of each cell, in order.
                let mut base = 0;
                let boxes: Vec<Vec<Rect>> = cells
                    .iter()
                    .map(|cell| {
                        let own = base..base + cell.len();
                        base = own.end;
                        let mut only = fig.clone();
                        for (i, l) in only.layers.iter_mut().enumerate() {
                            if own.contains(&i) {
                                continue;
                            }
                            l.legend = None;
                            l.texts.clear();
                            l.tables.clear();
                            l.color_scale = None;
                            for p in &mut l.plots {
                                p.style.labels = None;
                            }
                            for a in [&mut l.x, &mut l.y] {
                                a.title.clear();
                                a.tick_labels_hidden = true;
                                a.opposite_labels = None;
                                a.factor = None;
                                a.breaks.clear();
                            }
                        }
                        figfit::text_boxes(&p, &only, &ApproxMetrics)
                    })
                    .collect();
                let meet = |a: &Rect, b: &Rect| {
                    a.x + 0.5 < b.x + b.width
                        && b.x + 0.5 < a.x + a.width
                        && a.y + 0.5 < b.y + b.height
                        && b.y + 0.5 < a.y + a.height
                };
                let hits: usize = (0..boxes.len())
                    .flat_map(|i| (i + 1..boxes.len()).map(move |j| (i, j)))
                    .map(|(i, j)| {
                        boxes[i]
                            .iter()
                            .map(|a| boxes[j].iter().filter(|b| meet(a, b)).count())
                            .sum::<usize>()
                    })
                    .sum();
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                if fig.layers.iter().any(|l| l.frame.x > fig.width) || fig.height > 6.0 * fig.width
                {
                    bad.push(format!("{name}: {n} graphs, the panels left the page"));
                }
                if hits > 0 {
                    bad.push(format!("{name}: {n} graphs, {hits} overlaps"));
                }
                for (i, l) in fig.layers.iter().enumerate() {
                    if let Some(t) = l
                        .legend
                        .as_ref()
                        .filter(|_| l.frame.width > 60.0 && l.frame.height > 45.0)
                    {
                        let size = if t.size > 0.0 {
                            t.size
                        } else {
                            figfit::LEGEND_SIZE
                        };
                        let (w, h) =
                            figfit::legend_box(&p, &fig, i, size, &ApproxMetrics).expect("legend");
                        let out = t.x < -0.001
                            || t.y < -0.001
                            || t.x * l.frame.width + w > l.frame.width + 1.0
                            || t.y * l.frame.height + h > l.frame.height + 1.0;
                        if out {
                            bad.push(format!("{name}: {n} graphs, legend {i} leaves its frame w{w} h{h} f{:?} x{} y{} s{size} {:?}", l.frame, t.x, t.y, t.text));
                        }
                    }
                }
            }
        }
        eprintln!("figures of 2, 3, 4, 6 graphs: {done:?}");
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
