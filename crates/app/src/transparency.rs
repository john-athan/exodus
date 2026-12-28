//! The transparency sliders of the inspector: one for each part a plot has (line, symbols,
//! fill), one for a drawn line, a box's fill and a text's background.
//!
//! Transparency is the alpha of the part's colour in the model. A drag previews the graph and
//! is one undo step when the pointer lets go. Drawn objects and text boxes are written into
//! the file (header 0x6F of the object). Where Origin keeps a plot's transparency has not been
//! found, so it is kept only for graphs made here, which stay beside the file while they use it.

use crate::finish::Ctl as ObjCtl;
use crate::objects::{Btn, Objects, Which};
use crate::paint::{self, Painter};
use crate::plotstyle::{self, Prop};
use crate::plotstyleview::Ctl;
use crate::selection::Selection;
use crate::view::{Drag, Viewer};
use exodus_model::{PlotKind, PlotStyle, Rgba, ShapeKind, Window};
use exodus_scene::{HAlign, Point, Rect};

/// The height of a slider's row.
pub const ROW: f64 = 24.0;
const LABEL_W: f64 = 58.0;
const VALUE_W: f64 = 38.0;
/// The alpha an area is filled with when its style sets none.
const AREA_ALPHA: u8 = 110;

/// Why a plot of a graph in the file takes no transparency.
pub const NOT_STORED: &str = "Where Origin stores a plot's transparency has not been found, so it cannot be written into the file. A graph made in Exodus keeps it beside the file.";

/// A part of a plot that can be seen through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Line,
    Symbols,
    Fill,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Line => "line",
            Part::Symbols => "symbols",
            Part::Fill => "fill",
        }
    }

    pub fn named(s: &str) -> Option<Part> {
        [Part::Line, Part::Symbols, Part::Fill]
            .into_iter()
            .find(|p| p.name() == s)
    }
}

/// The parts a plot draws in colours of their own.
pub fn parts(kind: PlotKind, style: &PlotStyle) -> Vec<Part> {
    use PlotKind::*;
    match kind {
        Line => vec![Part::Line],
        LineSymbol => vec![Part::Line, Part::Symbols],
        Scatter => vec![Part::Symbols],
        Area | StackedArea => vec![Part::Line, Part::Fill],
        // The outline of a column is black.
        Column | Bar | StackedColumn => vec![Part::Fill],
        Box if style.fill.is_some() => vec![Part::Line, Part::Fill],
        Box => vec![Part::Line],
        _ => Vec::new(),
    }
}

/// The colour the fill of a plot is drawn in.
fn fill_of(kind: PlotKind, s: &PlotStyle) -> Rgba {
    s.fill.unwrap_or(if kind == PlotKind::Area {
        Rgba(s.color.0, s.color.1, s.color.2, AREA_ALPHA)
    } else {
        s.color
    })
}

/// How see-through `part` is drawn, in percent.
pub fn of(kind: PlotKind, s: &PlotStyle, part: Part) -> u8 {
    match part {
        Part::Line => s.color,
        Part::Symbols if kind == PlotKind::LineSymbol => s.symbol_color.unwrap_or(s.color),
        Part::Symbols => s.color,
        Part::Fill => fill_of(kind, s),
    }
    .transparency()
}

/// Makes `part` see-through by `percent`, leaving the other parts as they look.
pub fn set(kind: PlotKind, s: &mut PlotStyle, part: Part, percent: u8) {
    match part {
        Part::Line => {
            // Symbols that follow the line, and a fill that follows it, keep what they had.
            if kind == PlotKind::LineSymbol && s.symbol_color.is_none() {
                s.symbol_color = Some(s.color);
            }
            if parts(kind, s).contains(&Part::Fill) && s.fill.is_none() {
                s.fill = Some(fill_of(kind, s));
            }
            s.color = s.color.seen_through(percent);
        }
        Part::Symbols => {
            if kind == PlotKind::LineSymbol {
                let c = s.symbol_color.unwrap_or(s.color).seen_through(percent);
                s.symbol_color = Some(c);
            } else {
                s.color = s.color.seen_through(percent);
            }
            s.symbol_fill = s.symbol_fill.map(|c| c.seen_through(percent));
        }
        Part::Fill => s.fill = Some(fill_of(kind, s).seen_through(percent)),
    }
    if s.symbol_color == Some(s.color) {
        s.symbol_color = None;
    }
}

/// What a drag of an object's slider reaches, or why it cannot.
fn object_percent(o: &Objects, w: Which) -> Result<u8, &'static str> {
    match w {
        Which::Shape(i) => match o.shapes.get(i) {
            Some(s) if s.kind == ShapeKind::Line => Ok(s.color.map_or(0, Rgba::transparency)),
            Some(s) if s.kind != ShapeKind::Polygon => s
                .fill
                .map(Rgba::transparency)
                .ok_or("Only the fill of a box is seen through; this box has none."),
            _ => Err("A filled area or polygon is shown, not changed."),
        },
        Which::Text(_) | Which::Legend => o
            .label(w)
            .and_then(|t| t.frame)
            .and_then(|f| f.fill)
            .map(Rgba::transparency)
            .ok_or("Only a text's background is seen through; choose one first."),
        Which::Frame => Err("A layer has no transparency."),
    }
}

fn set_object(o: &mut Objects, w: Which, percent: u8) {
    if object_percent(o, w).is_err() {
        return;
    }
    let through = |c: &mut Option<Rgba>| *c = c.map(|c| c.seen_through(percent));
    match w {
        Which::Shape(i) => {
            if let Some(s) = o.shapes.get_mut(i) {
                if s.kind == ShapeKind::Line {
                    through(&mut s.color);
                } else {
                    through(&mut s.fill);
                }
            }
        }
        _ => {
            if let Some(f) = o.label_mut(w).and_then(|t| t.frame.as_mut()) {
                through(&mut f.fill);
            }
        }
    }
}

/// The track of the slider in row `b`.
pub fn rail(b: Rect) -> Rect {
    Rect {
        x: b.x + LABEL_W,
        y: b.y,
        width: (b.width - LABEL_W - VALUE_W).max(1.0),
        height: b.height,
    }
}

/// The percent at `x` on track `r`.
fn at(r: Rect, x: f64) -> u8 {
    (((x - r.x) / r.width.max(1.0)).clamp(0.0, 1.0) * 100.0).round() as u8
}

/// One slider in row `b`: its name, the track, the knob at `percent` and the number.
pub fn draw(p: &mut Painter<'_>, b: Rect, label: &str, percent: u8, off: bool) {
    let th = p.th;
    let r = rail(b);
    let mid = b.y + b.height / 2.0;
    p.text(b.x, mid, label, 12.0, false, th.muted, HAlign::Left);
    let track = |w: f64| Rect {
        x: r.x,
        y: mid - 2.0,
        width: w,
        height: 4.0,
    };
    p.round(track(r.width), 2.0, Some(th.field), Some(th.line));
    let x = r.x + r.width * f64::from(percent) / 100.0;
    let ink = if off { th.muted } else { th.accent };
    p.round(track((x - r.x).max(0.1)), 2.0, Some(ink), None);
    let knob = Rect {
        x: x - 6.0,
        y: mid - 6.0,
        width: 12.0,
        height: 12.0,
    };
    p.path(paint::round_path(knob, 6.0), Some(ink), None);
    let shown = if off {
        String::new()
    } else {
        format!("{percent} %")
    };
    p.text(
        b.x + b.width,
        mid,
        &shown,
        12.0,
        false,
        th.text,
        HAlign::Right,
    );
}

/// What a slider drag changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Plot(Part),
    Object,
}

impl Viewer {
    /// The label and value of the slider of the selected object, or why it is off.
    pub fn object_slider(&self) -> Option<(&'static str, Result<u8, &'static str>)> {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel
        else {
            return None;
        };
        let o = self.layer_objects(graph, layer)?;
        let label = match which {
            Which::Shape(i) if o.shapes.get(i)?.kind == ShapeKind::Line => "Line",
            Which::Shape(_) => "Fill",
            Which::Text(_) | Which::Legend => "Box",
            Which::Frame => return None,
        };
        let shown = match self.drag {
            Drag::Alpha {
                target: Target::Object,
                value,
                ..
            } => Ok(value),
            _ => object_percent(&o, which),
        };
        Some((label, shown))
    }

    /// The percent the slider of `part` shows for the selected plot.
    pub fn plot_slider(&self, kind: PlotKind, style: &PlotStyle, part: Part) -> u8 {
        match self.drag {
            Drag::Alpha {
                target: Target::Plot(p),
                value,
                ..
            } if p == part => value,
            _ => of(kind, style, part),
        }
    }

    /// The row of the slider under `pos`, and what it changes.
    fn slider_at(&self, ins: Rect, pos: Point) -> Option<(Target, Rect)> {
        let inside = |b: &Rect| crate::layout::contains(*b, pos);
        match self.sel {
            Selection::Plot { .. } => {
                let pn = self.style_panel(ins)?;
                self.style_controls(&pn)
                    .into_iter()
                    .find_map(|(c, b)| match c {
                        Ctl::Alpha(p) if inside(&b) && self.style_visible(c) => {
                            Some((Target::Plot(p), b))
                        }
                        _ => None,
                    })
            }
            Selection::Object { .. } => self
                .objs
                .buttons
                .borrow()
                .iter()
                .find(|(r, b)| *b == Btn::Set(ObjCtl::Alpha) && inside(r))
                .map(|(r, _)| (Target::Object, *r)),
            _ => None,
        }
    }

    /// A press on a slider starts a drag of it.
    pub fn press_alpha(&mut self, ins: Rect, pos: Point) -> bool {
        self.style_sync();
        if self.heat_selected() {
            return false;
        }
        let Some((target, row)) = self.slider_at(ins, pos) else {
            return false;
        };
        let refused = match target {
            Target::Plot(p) => self.style_refusal(Ctl::Alpha(p)),
            Target::Object => self
                .object_slider()
                .and_then(|(_, v)| v.err().map(str::to_string)),
        };
        if let Some(why) = refused {
            self.style.note = Some(why.clone());
            self.flash = Some(why);
            return true;
        }
        let rail = rail(row);
        self.drag = Drag::Alpha {
            target,
            rail,
            value: at(rail, pos.x),
        };
        self.draw_alpha_preview();
        true
    }

    pub fn drag_alpha(&mut self, pos: Point) {
        if let Drag::Alpha { rail, value, .. } = &mut self.drag {
            let now = at(*rail, pos.x);
            if *value != now {
                *value = now;
                self.draw_alpha_preview();
            }
        }
    }

    /// Lays the focused graph out as the drag has it, without changing it.
    fn draw_alpha_preview(&mut self) {
        let Drag::Alpha { target, value, .. } = self.drag else {
            return;
        };
        let (row, layer) = match self.sel {
            Selection::Plot { graph, layer, .. } | Selection::Object { graph, layer, .. } => {
                (graph, layer)
            }
            _ => return,
        };
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        let mut g = g.clone();
        let Some(l) = g.layers.get_mut(layer) else {
            return;
        };
        match (target, self.sel.clone()) {
            (Target::Plot(part), Selection::Plot { plot, .. }) => {
                if let Some(p) = l.plots.get_mut(plot) {
                    set(p.kind, &mut p.style, part, value);
                }
            }
            (Target::Object, Selection::Object { which, .. }) => {
                let mut o = Objects::of(l);
                for w in std::iter::once(which).chain(self.also_selected()) {
                    set_object(&mut o, w, value);
                }
                o.put(l);
            }
            _ => return,
        }
        let data = exodus_plot::ProjectData::from_project(&self.project);
        self.studio.line_preview = exodus_plot::layout(&g, &data, &self.metrics).ok();
    }

    /// The pointer let go: the value becomes one undo step.
    pub fn finish_alpha(&mut self, target: Target, value: u8) {
        self.studio.line_preview = None;
        match target {
            Target::Plot(part) => {
                self.style_run(Prop::Transparency, false, "Transparency", &move |s, k| {
                    if parts(k, s).contains(&part) {
                        set(k, s, part, value);
                    }
                });
            }
            Target::Object => self.change_selected("Transparency", |o, w| set_object(o, w, value)),
        }
    }
}

/// A colour of the palette put on a part that is see-through stays see-through.
pub fn keeping(c: Rgba, was: Option<Rgba>) -> Rgba {
    Rgba(c.0, c.1, c.2, was.map_or(255, |w| w.3))
}

/// Why a plot of a graph in the file (`file`) takes no transparency.
pub fn refusal(at: &plotstyle::Where<'_>) -> Option<String> {
    at.file.then(|| NOT_STORED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_and_alpha_are_one_to_one() {
        for t in 0..=100u8 {
            assert_eq!(Rgba(1, 2, 3, 255).seen_through(t).transparency(), t);
        }
        assert_eq!(Rgba(1, 2, 3, 255).seen_through(80).3, 51);
    }

    #[test]
    fn one_part_changes_and_the_others_look_as_before() {
        let red = Rgba(255, 0, 0, 255);
        let mut s = PlotStyle {
            color: red,
            ..PlotStyle::default()
        };
        set(PlotKind::LineSymbol, &mut s, Part::Line, 50);
        assert_eq!(of(PlotKind::LineSymbol, &s, Part::Line), 50);
        assert_eq!(of(PlotKind::LineSymbol, &s, Part::Symbols), 0);
        set(PlotKind::LineSymbol, &mut s, Part::Symbols, 50);
        assert_eq!(s.symbol_color, None);
        set(PlotKind::LineSymbol, &mut s, Part::Line, 0);
        assert_eq!(of(PlotKind::LineSymbol, &s, Part::Symbols), 50);

        let mut c = PlotStyle {
            color: red,
            ..PlotStyle::default()
        };
        set(PlotKind::Column, &mut c, Part::Fill, 30);
        assert_eq!((c.color, c.fill), (red, Some(red.seen_through(30))));
        let area = PlotStyle {
            color: red,
            ..PlotStyle::default()
        };
        assert_eq!(of(PlotKind::Area, &area, Part::Fill), 56);
    }
}
