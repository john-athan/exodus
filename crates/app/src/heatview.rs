//! The inspector of a heatmap or contour plot: how it is drawn, its colours and levels, and
//! the grid of a plot of X, Y, Z columns. A heatmap read from the file offers its colours.

use exodus_model::{
    ColorMap, Graph, HeatDraw, Levels, Plot, PlotKind, Scheme, TextLabel, Window, Xyz,
};
use exodus_plot::{MAX_BANDS, MAX_SIDE, ProjectData, recolor, reversed, scheme_color};
use exodus_scene::{Color, HAlign, Point, Rect};
use exodus_shell::Modifiers;

use crate::figure::{AxisKind, Hit};
use crate::heatgraph;
use crate::inspector::segment;
use crate::layout::{self, INSPECTOR_PAD};
use crate::objects::Objects;
use crate::paint::{self, Painter};
use crate::plotstyle::PlotEdit;
use crate::plotstyleview::{col, content_top};
use crate::selection::Selection;
use crate::textedit::{Outcome, TextEdit};
use crate::view::Viewer;

pub const DRAWS: [HeatDraw; 4] = [
    HeatDraw::Cells,
    HeatDraw::Filled,
    HeatDraw::Lines,
    HeatDraw::FilledLines,
];
pub const SCHEMES: [Scheme; 6] = [
    Scheme::Viridis,
    Scheme::Cividis,
    Scheme::Magma,
    Scheme::Inferno,
    Scheme::Grey,
    Scheme::BlueRed,
];
/// The grid sizes the new graph strip steps through.
pub const GRIDS: [Option<(usize, usize)>; 5] = [
    None,
    Some((50, 50)),
    Some((100, 100)),
    Some((200, 200)),
    Some((500, 500)),
];

pub fn draw_name(d: HeatDraw) -> &'static str {
    match d {
        HeatDraw::Cells => "Cells",
        HeatDraw::Filled => "Filled",
        HeatDraw::Lines => "Lines",
        HeatDraw::FilledLines => "Both",
    }
}

pub fn scheme_name(s: Scheme) -> &'static str {
    match s {
        Scheme::Viridis => "Viridis",
        Scheme::Cividis => "Cividis",
        Scheme::Magma => "Magma",
        Scheme::Inferno => "Inferno",
        Scheme::Grey => "Grey",
        Scheme::BlueRed => "Blue to red",
    }
}

/// A value that is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeatField {
    Count,
    From,
    To,
    Step,
    CutLow,
    CutHigh,
    Centre,
    Columns,
    Rows,
    Title,
}

const FIELDS: [(HeatField, &str, &str); 10] = [
    (HeatField::Count, "bands", "Bands"),
    (HeatField::From, "from", "From"),
    (HeatField::To, "to", "To"),
    (HeatField::Step, "step", "Step"),
    (HeatField::CutLow, "cut-low", "Cut low %"),
    (HeatField::CutHigh, "cut-high", "Cut high %"),
    (HeatField::Centre, "centre", "Middle value"),
    (HeatField::Columns, "columns", "Grid columns"),
    (HeatField::Rows, "rows", "Grid rows"),
    (HeatField::Title, "title", "Scale title"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeatCtl {
    Draw(usize),
    Scheme(usize),
    Reverse,
    Log,
    Labels,
    /// Levels chosen by the program again.
    Auto,
    /// The grid taken from the data again.
    DataGrid,
    Field(HeatField),
}

impl HeatCtl {
    /// A control as scripts name it: `draw:2`, `scheme:1`, `reverse`, `from`.
    pub fn named(s: &str) -> Option<HeatCtl> {
        let (k, n) = s.split_once(':').unwrap_or((s, ""));
        let i: usize = n.parse().unwrap_or(0);
        Some(match k {
            "draw" => HeatCtl::Draw(i),
            "scheme" => HeatCtl::Scheme(i),
            "reverse" => HeatCtl::Reverse,
            "log" => HeatCtl::Log,
            "labels" => HeatCtl::Labels,
            "auto" => HeatCtl::Auto,
            "data-grid" => HeatCtl::DataGrid,
            _ => HeatCtl::Field(FIELDS.iter().find(|f| f.1 == k)?.0),
        })
    }
}

/// The heatmap the inspector is on.
struct Target<'a> {
    row: usize,
    layer: usize,
    plot: usize,
    graph: &'a Graph,
}

impl Target<'_> {
    fn plot(&self) -> &Plot {
        &self.graph.layers[self.layer].plots[self.plot]
    }
    fn map(&self) -> Option<&ColorMap> {
        self.plot().style.color_map.as_ref()
    }
}

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// The controls and the captions of the panel in `ins`.
struct Panel {
    controls: Vec<(HeatCtl, Rect)>,
    captions: Vec<(Point, &'static str)>,
    end: f64,
}

fn panel(ins: Rect, made: bool, xyz: bool) -> Panel {
    let x = ins.x + INSPECTOR_PAD;
    let w = ins.width - 2.0 * INSPECTOR_PAD;
    let mut y = content_top(ins.y + INSPECTOR_PAD);
    let mut controls = Vec::new();
    let mut captions = Vec::new();
    let mut caption = |y: &mut f64, s: &'static str| {
        captions.push((Point { x, y: *y + 8.0 }, s));
        *y += 18.0;
    };
    let cell = |i: usize, n: usize, y: f64| {
        let cw = (w - 4.0 * (n - 1) as f64) / n as f64;
        r(x + i as f64 * (cw + 4.0), y, cw, 26.0)
    };
    caption(&mut y, "Draw");
    controls.extend((0..4).map(|i| (HeatCtl::Draw(i), cell(i, 4, y))));
    y += 30.0;
    controls.push((HeatCtl::Labels, cell(0, 1, y)));
    y += 38.0;
    caption(&mut y, "Colours");
    for i in 0..SCHEMES.len() {
        controls.push((
            HeatCtl::Scheme(i),
            cell(i % 2, 2, y + (i / 2) as f64 * 40.0),
        ));
        if let Some(c) = controls.last_mut() {
            c.1.height = 36.0;
        }
    }
    y += 124.0;
    controls.push((HeatCtl::Reverse, cell(0, 2, y)));
    controls.push((HeatCtl::Log, cell(1, 2, y)));
    y += 38.0;
    let mut field = |y: &mut f64, f: HeatField| {
        // The label stands on the left, the box on the right.
        controls.push((HeatCtl::Field(f), r(x + 96.0, *y, w - 96.0, 26.0)));
        *y += 30.0;
    };
    caption(&mut y, "Levels");
    for f in [
        HeatField::Count,
        HeatField::From,
        HeatField::To,
        HeatField::Step,
    ] {
        field(&mut y, f);
    }
    let auto = y;
    y += 34.0;
    for f in [HeatField::CutLow, HeatField::CutHigh, HeatField::Centre] {
        field(&mut y, f);
    }
    let mut grid = None;
    if xyz || !made {
        y += 8.0;
        caption(&mut y, "Grid");
        for f in [HeatField::Columns, HeatField::Rows] {
            field(&mut y, f);
        }
        grid = Some(y);
        y += 34.0;
    }
    y += 8.0;
    field(&mut y, HeatField::Title);
    controls.push((HeatCtl::Auto, cell(0, 1, auto)));
    if let Some(g) = grid {
        controls.push((HeatCtl::DataGrid, cell(0, 1, g)));
    }
    Panel {
        controls,
        captions,
        end: y,
    }
}

impl Viewer {
    /// A click inside the frame of a heatmap, where nothing else is, takes its plot.
    pub(crate) fn heat_hit(&self, tab: usize, at: Point, hit: Hit) -> Hit {
        if hit != Hit::Nothing {
            return hit;
        }
        let (Some(Window::Graph(g)), Some(view)) = (self.window(tab), self.graphs.get(&tab)) else {
            return hit;
        };
        let inside = |layer: usize| {
            let axes = view.geom.axes.iter().filter(|a| a.layer == layer);
            let mut x = None;
            let mut y = None;
            for a in axes {
                match a.kind {
                    AxisKind::X => x = Some((a.a.x.min(a.b.x), a.a.x.max(a.b.x))),
                    AxisKind::Y => y = Some((a.a.y.min(a.b.y), a.a.y.max(a.b.y))),
                }
            }
            x.zip(y)
                .is_some_and(|((l, r), (t, b))| (l..=r).contains(&at.x) && (t..=b).contains(&at.y))
        };
        for (l, layer) in g.layers.iter().enumerate().rev() {
            let mapped = layer
                .plots
                .iter()
                .position(|p| p.kind == PlotKind::ColorMap);
            if let Some(k) = mapped.filter(|_| inside(l)) {
                return Hit::Plot(l, k);
            }
        }
        hit
    }

    fn heat_target(&self) -> Option<Target<'_>> {
        let Selection::Plot { graph, layer, plot } = self.sel else {
            return None;
        };
        let Some(Window::Graph(g)) = self.window(graph) else {
            return None;
        };
        let p = g.layers.get(layer)?.plots.get(plot)?;
        (p.kind == PlotKind::ColorMap).then_some(Target {
            row: graph,
            layer,
            plot,
            graph: g,
        })
    }

    /// Whether the inspector shows a heatmap's controls instead of a plot's line and symbols.
    pub(crate) fn heat_selected(&self) -> bool {
        self.style.tab == crate::plotstyleview::PlotTab::Style && self.heat_target().is_some()
    }

    fn heat_panel(&self, ins: Rect) -> Option<Panel> {
        let t = self.heat_target()?;
        let heat = t.plot().heat.as_deref();
        Some(panel(
            ins,
            heat.is_some(),
            heat.is_some_and(|h| h.xyz.is_some()),
        ))
    }

    pub(crate) fn heat_ctl_box(&self, ctl: HeatCtl) -> Option<Rect> {
        let pn = self.heat_panel(self.detail_inspector()?)?;
        pn.controls.iter().find(|c| c.0 == ctl).map(|c| c.1)
    }

    fn heat_value(&self, t: &Target<'_>, f: HeatField) -> String {
        let scale = t.graph.layers[t.layer].color_scale.as_ref();
        if f == HeatField::Title {
            return scale.map_or(String::new(), |s| s.title.clone());
        }
        let map = t.map();
        let Some(heat) = t.plot().heat.as_deref() else {
            return match (f, map) {
                (HeatField::Count, Some(m)) => m.fills.len().to_string(),
                (HeatField::From, Some(m)) => m
                    .levels
                    .first()
                    .map_or_else(String::new, |&v| crate::processview::short_number(v)),
                (HeatField::To, Some(m)) => m
                    .levels
                    .last()
                    .map_or_else(String::new, |&v| crate::processview::short_number(v)),
                _ => String::new(),
            };
        };
        let size = heat.xyz.as_ref().and_then(|z| z.size);
        let ends = map.and_then(|m| Some((*m.levels.first()?, *m.levels.last()?)));
        match (f, heat.levels) {
            (HeatField::Count, _) => map.map_or(String::new(), |m| m.fills.len().to_string()),
            (HeatField::From, _) => {
                ends.map_or(String::new(), |e| crate::processview::short_number(e.0))
            }
            (HeatField::To, _) => {
                ends.map_or(String::new(), |e| crate::processview::short_number(e.1))
            }
            (HeatField::Step, Levels::Step(s)) => crate::processview::short_number(s),
            (HeatField::Step, _) => String::new(),
            (HeatField::CutLow, _) => crate::processview::short_number(heat.clip.0),
            (HeatField::CutHigh, _) => crate::processview::short_number(heat.clip.1),
            (HeatField::Centre, _) => crate::processview::short_number(heat.centre),
            (HeatField::Columns, _) => size.map_or("from data".into(), |s| s.0.to_string()),
            (HeatField::Rows, _) => size.map_or("from data".into(), |s| s.1.to_string()),
            (HeatField::Title, _) => String::new(),
        }
    }

    /// Why a control does nothing, or `None`.
    pub(crate) fn heat_refusal(&self, ctl: HeatCtl) -> Option<&'static str> {
        let t = self.heat_target()?;
        let has_scale = t.graph.layers[t.layer].color_scale.is_some();
        if ctl == HeatCtl::Field(HeatField::Title) && !has_scale {
            return Some("The graph has no colour scale.");
        }
        let Some(heat) = t.plot().heat.as_deref() else {
            return match ctl {
                HeatCtl::Scheme(_) | HeatCtl::Reverse => None,
                HeatCtl::Field(HeatField::Title) => {
                    Some("The title of this colour scale belongs to the file and stays.")
                }
                _ => Some(
                    "This heatmap is the file's own: its colours can change, its levels and \
                     way of drawing stay as Origin stored them.",
                ),
            };
        };
        match ctl {
            HeatCtl::Labels if !matches!(heat.draw, HeatDraw::Lines | HeatDraw::FilledLines) => {
                Some("Only contour lines take values; draw Lines or Both.")
            }
            HeatCtl::Field(HeatField::Centre) if heat.scheme != Scheme::BlueRed => {
                Some("Only the diverging map, Blue to red, has a middle value.")
            }
            HeatCtl::Field(HeatField::Step) if heat.log => {
                Some("A logarithmic scale takes a number of bands, not a step.")
            }
            HeatCtl::Field(HeatField::Columns | HeatField::Rows) | HeatCtl::DataGrid
                if heat.xyz.is_none() =>
            {
                Some("A matrix has its own grid.")
            }
            _ => None,
        }
    }

    fn heat_tip_text(ctl: HeatCtl) -> String {
        match ctl {
            HeatCtl::Draw(i) => [
                "One coloured cell per value.",
                "Filled contour bands between the levels.",
                "Contour lines in the level colours.",
                "Filled bands with black contour lines.",
            ][i.min(3)]
            .into(),
            HeatCtl::Scheme(i) => {
                let s = SCHEMES[i.min(5)];
                let how = match s {
                    Scheme::BlueRed => "two colours around a middle value",
                    _ => "even in lightness, safe for colour-blind readers",
                };
                format!("{}: {how}.", scheme_name(s))
            }
            HeatCtl::Reverse => "Run the colour map the other way.".into(),
            HeatCtl::Log => "Space the levels by ratio instead of by difference.".into(),
            HeatCtl::Labels => "Write the level on the contour lines.".into(),
            HeatCtl::Auto => "Choose round levels from the data again.".into(),
            HeatCtl::DataGrid => {
                "Take the grid from the data, or 100 x 100 when the points form none.".into()
            }
            HeatCtl::Field(f) => match f {
                HeatField::Count => format!("How many bands, 1 to {MAX_BANDS}."),
                HeatField::From => "The lowest level.".into(),
                HeatField::To => "The highest level.".into(),
                HeatField::Step => "A level at every multiple of this number.".into(),
                HeatField::CutLow => {
                    "Percent of the values below the lowest level, taken as the lowest colour."
                        .into()
                }
                HeatField::CutHigh => {
                    "Percent of the values above the highest level, taken as the highest colour."
                        .into()
                }
                HeatField::Centre => "The value drawn white.".into(),
                HeatField::Columns | HeatField::Rows => {
                    format!("Grid to interpolate on, 2 to {MAX_SIDE}.")
                }
                HeatField::Title => "The title of the colour scale.".into(),
            },
        }
    }

    pub(crate) fn heat_tooltip(&self, ins: Rect, pos: Point) -> Option<String> {
        if !self.heat_selected() {
            return None;
        }
        let pn = self.heat_panel(ins)?;
        let ctl = pn.controls.iter().find(|c| layout::contains(c.1, pos))?.0;
        Some(match self.heat_refusal(ctl) {
            Some(why) => why.into(),
            None => Self::heat_tip_text(ctl),
        })
    }

    pub(crate) fn draw_heat_panel(&self, p: &mut Painter<'_>, ins: Rect) {
        self.draw_card_header(p, ins);
        self.draw_plot_tabs(p, ins);
        let (Some(t), Some(pn)) = (self.heat_target(), self.heat_panel(ins)) else {
            return;
        };
        let th = p.th;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        for &(at, text) in &pn.captions {
            p.text(at.x, at.y, text, 12.0, true, th.muted, HAlign::Left);
        }
        let heat = t.plot().heat.as_deref();
        // A heatmap of the file keeps no choices: its colours say which map they are.
        let file = heat
            .is_none()
            .then(|| t.map().and_then(shown_scheme))
            .flatten();
        for &(ctl, b) in &pn.controls {
            let off = self.heat_refusal(ctl).is_some();
            let ink = if off { th.muted } else { th.text };
            let mid = b.y + b.height / 2.0;
            let chip = |p: &mut Painter<'_>, on: bool, text: &str| {
                p.round(b, 6.0, Some(th.field), Some(th.line));
                if on {
                    segment(p, paint::inset(b, 1.0), true, false);
                }
                p.text(
                    b.x + b.width / 2.0,
                    mid,
                    text,
                    12.0,
                    on,
                    ink,
                    HAlign::Center,
                );
            };
            match ctl {
                HeatCtl::Draw(i) => chip(
                    p,
                    heat.is_some_and(|h| h.draw == DRAWS[i]),
                    draw_name(DRAWS[i]),
                ),
                HeatCtl::Reverse => chip(
                    p,
                    heat.map_or(file.is_some_and(|f| f.1), |h| h.reverse),
                    "Reverse",
                ),
                HeatCtl::Log => chip(p, heat.is_some_and(|h| h.log), "Logarithmic"),
                HeatCtl::Labels => chip(p, heat.is_some_and(|h| h.labels), "Values on lines"),
                HeatCtl::Auto => chip(
                    p,
                    heat.is_some_and(|h| h.levels == Levels::Auto),
                    "Automatic levels",
                ),
                HeatCtl::DataGrid => chip(
                    p,
                    heat.and_then(|h| h.xyz.as_ref())
                        .is_some_and(|z| z.size.is_none()),
                    "Grid from the data",
                ),
                HeatCtl::Scheme(i) => {
                    let s = SCHEMES[i];
                    let on = heat.map_or(file.is_some_and(|f| f.0 == s), |h| h.scheme == s);
                    let edge = if on { th.accent } else { th.line };
                    p.round(b, 6.0, Some(th.field), Some(edge));
                    let bar = r(b.x + 6.0, b.y + 5.0, b.width - 12.0, 11.0);
                    for k in 0..24 {
                        let part = r(
                            bar.x + k as f64 * bar.width / 24.0,
                            bar.y,
                            bar.width / 24.0 + 0.5,
                            bar.height,
                        );
                        p.fill(part, col(scheme_color(s, f64::from(k) / 23.0)));
                    }
                    p.text(
                        b.x + b.width / 2.0,
                        b.y + 26.0,
                        scheme_name(s),
                        11.0,
                        on,
                        ink,
                        HAlign::Center,
                    );
                }
                HeatCtl::Field(f) => {
                    let label = FIELDS.iter().find(|d| d.0 == f).map_or("", |d| d.2);
                    p.text(x, mid, label, 12.0, false, th.muted, HAlign::Left);
                    match &self.style.heat {
                        Some((open, edit)) if *open == f => self.edit_box(p, b, edit, false),
                        _ => {
                            p.round(b, 5.0, Some(th.field), Some(th.line));
                            let v = self.heat_value(&t, f);
                            crate::inspector::short(
                                p,
                                paint::inset(b, 6.0),
                                &v,
                                12.5,
                                false,
                                ink,
                                HAlign::Left,
                            );
                        }
                    }
                }
            }
            if off {
                p.round(b, 6.0, Some(Color { a: 140, ..th.side }), None);
            }
        }
        let mut y = pn.end + 4.0;
        if let Some(note) = &self.style.note {
            for line in paint::wrap_width(note, w, &|s| p.text_width(s, 12.0, false)) {
                p.text(x, y + 8.0, &line, 12.0, false, th.warn, HAlign::Left);
                y += 17.0;
            }
        }
        // The scroll measure sees the panel's end.
        p.fill(r(x, y, 1.0, 8.0), Color { a: 0, ..th.side });
    }

    /// A click in the inspector on a heatmap control.
    pub(crate) fn heat_press(&mut self, ins: Rect, pos: Point) -> bool {
        if !self.heat_selected() {
            return false;
        }
        let Some(pn) = self.heat_panel(ins) else {
            return false;
        };
        let Some(&(ctl, _)) = pn.controls.iter().find(|c| layout::contains(c.1, pos)) else {
            return false;
        };
        self.heat_do(ctl);
        true
    }

    pub(crate) fn heat_do(&mut self, ctl: HeatCtl) {
        self.style.note = None;
        if let Some(why) = self.heat_refusal(ctl) {
            self.style.note = Some(why.into());
            return;
        }
        match ctl {
            HeatCtl::Draw(i) => self.heat_change("Heatmap drawing", |p| {
                if let Some(h) = &mut p.heat {
                    h.draw = DRAWS[i.min(3)];
                }
            }),
            HeatCtl::Scheme(i) => {
                let s = SCHEMES[i.min(5)];
                self.heat_change("Colour map", |p| match &mut p.heat {
                    Some(h) => h.scheme = s,
                    None => {
                        if let Some(m) = &p.style.color_map {
                            p.style.color_map = Some(recolor(m, s));
                        }
                    }
                })
            }
            HeatCtl::Reverse => self.heat_change("Reverse colour map", |p| match &mut p.heat {
                Some(h) => h.reverse = !h.reverse,
                None => p.style.color_map = p.style.color_map.as_ref().map(reversed),
            }),
            HeatCtl::Log => self.heat_change("Logarithmic colour scale", |p| {
                if let Some(h) = &mut p.heat {
                    h.log = !h.log;
                    if matches!(h.levels, Levels::Step(_)) {
                        h.levels = Levels::Auto;
                    }
                }
            }),
            HeatCtl::Labels => self.heat_change("Contour values", |p| {
                if let Some(h) = &mut p.heat {
                    h.labels = !h.labels;
                }
            }),
            HeatCtl::Auto => self.heat_change("Automatic levels", |p| {
                if let Some(h) = &mut p.heat {
                    h.levels = Levels::Auto;
                }
            }),
            HeatCtl::DataGrid => self.heat_change("Heatmap grid", |p| {
                if let Some(z) = p.heat.as_mut().and_then(|h| h.xyz.as_mut()) {
                    z.size = None;
                }
            }),
            HeatCtl::Field(f) => {
                let Some(t) = self.heat_target() else {
                    return;
                };
                let mut text = self.heat_value(&t, f);
                if text == "from data" {
                    text.clear();
                }
                let edit = TextEdit::new(&text);
                self.style.heat = Some((f, edit));
            }
        }
    }

    /// Changes the selected heatmap by `f`, as one undoable step: the plot with its colours made
    /// anew, the labels of its colour scale and the note on its grid.
    fn heat_change(&mut self, what: &str, f: impl FnOnce(&mut Plot)) {
        let Some(t) = self.heat_target() else {
            return;
        };
        let (row, layer, plot) = (t.row, t.layer, t.plot);
        let before = t.plot().clone();
        let mut after = before.clone();
        f(&mut after);
        let objects = Objects::of(&t.graph.layers[layer]);
        let mut changed = objects.clone();
        let edit = if after.heat.is_some() {
            let data = ProjectData::from_project(&self.project);
            match heatgraph::colored(&data, &after) {
                Ok((p, labels, field)) => {
                    after = p;
                    if let Some(s) = changed.color_scale.as_mut().filter(|s| s.plot == plot) {
                        s.labels = labels;
                    }
                    put_note(&mut changed.texts, heatgraph::grid_note(&field));
                }
                Err(why) => {
                    self.style.note = Some(format!("{}{}.", why[..1].to_uppercase(), &why[1..]));
                    return;
                }
            }
            PlotEdit::Data {
                plot,
                before: Box::new(before.clone()),
                after: Box::new(after.clone()),
            }
        } else {
            PlotEdit::Style {
                plot,
                before: Box::new(before.style.clone()),
                after: Box::new(after.style.clone()),
            }
        };
        let mut edits = Vec::new();
        if after != before {
            edits.push(edit);
        }
        if changed != objects {
            edits.push(PlotEdit::Objects {
                before: Box::new(objects),
                after: Box::new(changed),
            });
        }
        self.style_commit(row, layer, edits, what, None);
    }

    /// Applies what was typed and closes the field.
    pub(crate) fn commit_heat_edit(&mut self) {
        let Some((f, edit)) = self.style.heat.take() else {
            return;
        };
        self.style.note = None;
        let text = edit.text.trim().to_string();
        let Some(t) = self.heat_target() else {
            return;
        };
        let shown = self.heat_value(&t, f);
        if text == shown || (text.is_empty() && shown == "from data") {
            return;
        }
        if f == HeatField::Title {
            let (row, layer) = (t.row, t.layer);
            let objects = Objects::of(&t.graph.layers[layer]);
            let mut changed = objects.clone();
            if let Some(s) = changed.color_scale.as_mut() {
                s.title = text;
            }
            let edit = PlotEdit::Objects {
                before: Box::new(objects),
                after: Box::new(changed),
            };
            self.style_commit(row, layer, vec![edit], "Colour scale title", None);
            return;
        }
        let ends = t
            .map()
            .and_then(|m| Some((*m.levels.first()?, *m.levels.last()?, m.fills.len())));
        let Ok(value) = crate::edit::parse_number(&text) else {
            self.style.note = Some(format!("\"{text}\" is not a number."));
            return;
        };
        let whole = |max: usize| {
            (value.fract() == 0.0 && value >= 1.0 && value <= max as f64).then_some(value as usize)
        };
        let count = match f {
            HeatField::Count => whole(MAX_BANDS),
            HeatField::Columns | HeatField::Rows => whole(MAX_SIDE).filter(|&n| n >= 2),
            _ => Some(0),
        };
        let Some(count) = count else {
            self.style.note = Some(Self::heat_tip_text(HeatCtl::Field(f)));
            return;
        };
        self.heat_change("Heatmap levels", |p| {
            let Some(h) = &mut p.heat else {
                return;
            };
            let (lo, hi, n) = ends.unwrap_or((0.0, 1.0, 10));
            let n = match h.levels {
                Levels::Between { count, .. } | Levels::Count(count) => count,
                _ => n,
            };
            match f {
                HeatField::Count => {
                    h.levels = match h.levels {
                        Levels::Between { from, to, .. } => Levels::Between { from, to, count },
                        _ => Levels::Count(count),
                    }
                }
                HeatField::From => {
                    h.levels = Levels::Between {
                        from: value,
                        to: hi,
                        count: n,
                    }
                }
                HeatField::To => {
                    h.levels = Levels::Between {
                        from: lo,
                        to: value,
                        count: n,
                    }
                }
                HeatField::Step => h.levels = Levels::Step(value),
                HeatField::CutLow => h.clip.0 = value,
                HeatField::CutHigh => h.clip.1 = value,
                HeatField::Centre => h.centre = value,
                HeatField::Columns | HeatField::Rows => {
                    if let Some(Xyz { size, .. }) = &mut h.xyz {
                        let side = exodus_plot::DEFAULT_SIDE;
                        let mut s = size.unwrap_or((side, side));
                        if f == HeatField::Columns {
                            s.0 = count;
                        } else {
                            s.1 = count;
                        }
                        *size = Some(s);
                    }
                }
                HeatField::Title => {}
            }
        });
    }

    pub(crate) fn heat_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let Some((_, edit)) = self.style.heat.as_mut() else {
            return false;
        };
        if mods.cmd && key == crate::view::KEY_Z {
            edit.revert();
            return true;
        }
        match edit.key(text, key, mods.shift, mods.cmd) {
            Outcome::Edited => true,
            Outcome::Ignored => false,
            Outcome::Commit | Outcome::Next { .. } => {
                self.commit_heat_edit();
                true
            }
            Outcome::Cancel => {
                self.style.heat = None;
                true
            }
        }
    }
}

/// Puts the grid note into the texts of a layer, takes it away, or updates it where it stands.
/// The map whose colours `map` shows, and whether the other way round.
fn shown_scheme(map: &ColorMap) -> Option<(Scheme, bool)> {
    SCHEMES.into_iter().find_map(|s| {
        let plain = recolor(map, s);
        if plain == *map {
            Some((s, false))
        } else {
            (reversed(&plain) == *map).then_some((s, true))
        }
    })
}

fn put_note(texts: &mut Vec<TextLabel>, note: Option<TextLabel>) {
    let at = texts.iter().position(heatgraph::is_note);
    match (at, note) {
        (Some(i), Some(n)) => texts[i].text = n.text,
        (Some(i), None) => {
            texts.remove(i);
        }
        (None, Some(n)) => texts.push(n),
        (None, None) => {}
    }
}
