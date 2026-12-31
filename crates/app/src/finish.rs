//! The inspector of what finishes a figure: a text's colour, angle, box and font; a drawn
//! object's colour, width, dash, fill and arrow heads; a layer's frame and the page size in
//! millimetres. Every press is one undo step, on every selected object of the kind.

use crate::objects::{Btn, Objects, Which};
use crate::plotstyle::dash_for;
use crate::selection::Selection;
use crate::shapes;
use crate::textedit::{self, Outcome, TextEdit};
use crate::view::Viewer;
use exodus_model::{
    ArrowHead, Font, Rect, Rgba, ShapeKind, TextFrame, TextLabel, Window, indexed_color,
};
use exodus_scene::{HAlign, Point, Rect as Area};

/// Points in a millimetre.
const MM: f64 = 72.0 / 25.4;
/// Origin's palette colours offered as swatches.
const SWATCHES: u8 = 12;
/// Column widths journals ask for, in millimetres.
const PRESETS: [u16; 3] = [85, 114, 174];
/// Set with `\f:Name(...)` inside the text: the file's font field names no monospaced font.
const COURIER: &str = "Courier New";
/// Line style codes offered, with their names.
const DASHES: [(u8, &str); 4] = [(0, "Solid"), (1, "Dash"), (2, "Dot"), (3, "Dash dot")];

/// A number of a layer or the page typed in millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    X,
    Y,
    Width,
    Height,
    PageWidth,
    PageHeight,
}

const FIELDS: [(Field, &str, &str); 6] = [
    (Field::X, "x", "Left"),
    (Field::Y, "y", "Top"),
    (Field::Width, "w", "Width"),
    (Field::Height, "h", "Height"),
    (Field::PageWidth, "pw", "Page width"),
    (Field::PageHeight, "ph", "Page height"),
];

/// A control of this inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctl {
    Color(u8),
    Thinner,
    Thicker,
    Dash(u8),
    Fill(Option<u8>),
    /// The head at the beginning (`false`) or end of a line: none, filled, open, bar.
    Head(bool, u8),
    Ellipse(bool),
    Rotate,
    Outline,
    Backing(Option<u8>),
    /// The whole text in Courier New.
    Courier,
    /// The font the file keeps for the text: `None` is the default font.
    FileFont(Option<Font>),
    Type(Field),
    Page(u16),
    /// The transparency slider (`transparency.rs`).
    Alpha,
    Inset,
    DeleteLayer,
    /// The frame of the next layer is selected.
    NextLayer,
}

impl Ctl {
    /// A control named as scripts do: `obj:color:3`, `obj:width:+`, `obj:dash:1`,
    /// `obj:fill:none`, `obj:head-end:1`, `obj:shape:ellipse`, `obj:rotate`, `obj:outline`,
    /// `obj:backing:7`, `obj:font:times`, `obj:field:w`, `obj:page:85`, `obj:inset`,
    /// `obj:delete-layer`, `obj:next-layer`.
    pub fn named(s: &str) -> Option<Ctl> {
        let (what, arg) = s.split_once(':').unwrap_or((s, ""));
        let n = || arg.parse::<u8>().ok();
        let colour = || match arg {
            "none" => Some(None),
            _ => n().map(Some),
        };
        Some(match what {
            "color" => Ctl::Color(n()?),
            "width" if arg == "-" => Ctl::Thinner,
            "width" if arg == "+" => Ctl::Thicker,
            "dash" => Ctl::Dash(n()?),
            "fill" => Ctl::Fill(colour()?),
            "head-begin" => Ctl::Head(false, n()?),
            "head-end" => Ctl::Head(true, n()?),
            "shape" => Ctl::Ellipse(arg == "ellipse"),
            "rotate" => Ctl::Rotate,
            "outline" => Ctl::Outline,
            "backing" => Ctl::Backing(colour()?),
            "font" => match arg {
                "default" => Ctl::FileFont(None),
                "arial" => Ctl::FileFont(Some(Font::Arial)),
                "times" => Ctl::FileFont(Some(Font::TimesNewRoman)),
                "courier" => Ctl::Courier,
                _ => return None,
            },
            "field" => Ctl::Type(FIELDS.iter().find(|f| f.1 == arg)?.0),
            "page" => Ctl::Page(arg.parse().ok()?),
            "alpha" => Ctl::Alpha,
            "inset" => Ctl::Inset,
            "delete-layer" => Ctl::DeleteLayer,
            "next-layer" => Ctl::NextLayer,
            _ => return None,
        })
    }

    fn tip(self) -> String {
        match self {
            Ctl::Color(_) => "Colour of the text, or of the line and outline".into(),
            Ctl::Thinner => "Thinner line, by 0.5 pt".into(),
            Ctl::Thicker => "Wider line, by 0.5 pt".into(),
            Ctl::Dash(c) => format!(
                "{} line",
                DASHES.iter().find(|d| d.0 == c).map_or("", |d| d.1)
            ),
            Ctl::Fill(None) => "No fill".into(),
            Ctl::Fill(Some(_)) => "Fill colour".into(),
            Ctl::Head(end, k) => format!(
                "{} at the {} of the line",
                ["No head", "A filled head", "An open head", "A bar"]
                    .get(usize::from(k))
                    .unwrap_or(&""),
                if end { "end" } else { "start" }
            ),
            Ctl::Ellipse(false) => "Draw as a rectangle".into(),
            Ctl::Ellipse(true) => "Draw as an ellipse".into(),
            Ctl::Rotate => "Turn a quarter turn to the left, around the middle".into(),
            Ctl::Outline => "A thin black box around the text, on or off".into(),
            Ctl::Backing(None) => "Clear background".into(),
            Ctl::Backing(Some(_)) => "Background colour of the text's box".into(),
            Ctl::Courier => format!("Set the whole text in {COURIER}"),
            Ctl::FileFont(None) => "The default font, drawn as Arial".into(),
            Ctl::FileFont(Some(Font::Arial)) => "Set the text in Arial".into(),
            Ctl::FileFont(Some(Font::TimesNewRoman)) => "Set the text in Times New Roman".into(),
            Ctl::Inset => {
                "A small layer in the freest corner, over the X range of the points you dragged a box around, else where the curves change most. Change it later with From and To of its X axis".into()
            }
            Ctl::DeleteLayer => {
                "Delete this layer and its plots. A graph keeps one layer; of a graph in the file only the last layer can go".into()
            }
            Ctl::NextLayer => "Select the frame of the next layer".into(),
            Ctl::Type(_) => "Type a value in millimetres, then press Return".into(),
            Ctl::Alpha => "How much shows through: 0 % is opaque. Drag. A box's outline and a text's letters stay opaque, as Origin draws them.".into(),
            Ctl::Page(w) => format!(
                "Page {w} mm wide, a journal's column width. Layers scale with it; texts keep their size in points"
            ),
        }
    }
}

/// The text inside a `\f:Name(...)` around all of `text`, if there is one.
fn without_font(text: &str) -> &str {
    if let Some(rest) = text.strip_prefix("\\f:")
        && let Some(open) = rest.find('(')
        && let Some(inner) = rest[open + 1..].strip_suffix(')')
    {
        let mut depth = 0i32;
        let balanced = inner.chars().all(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth >= 0
        });
        if balanced && depth == 0 {
            return inner;
        }
    }
    text
}

fn head_of(h: ArrowHead) -> u8 {
    match h {
        ArrowHead::None => 0,
        ArrowHead::Filled { .. } | ArrowHead::Chevron { .. } => 1,
        ArrowHead::Open { .. } => 2,
        ArrowHead::Bar { .. } => 3,
    }
}

fn head(kind: u8, was: ArrowHead) -> ArrowHead {
    let (width, length) = match was {
        ArrowHead::Filled { width, length }
        | ArrowHead::Open { width, length }
        | ArrowHead::Chevron { width, length } => (width, length),
        _ => (7.0, 10.0),
    };
    match kind {
        1 => ArrowHead::Filled { width, length },
        2 => ArrowHead::Open { width, length },
        3 => ArrowHead::Bar { width },
        _ => ArrowHead::None,
    }
}

/// The start point that keeps the middle of a text box of `size` (upright, page points) where
/// it is when the angle goes from `from` to `to` degrees.
fn turned(start: Point, size: (f64, f64), from: f64, to: f64) -> Point {
    let half = |deg: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        let (w, h) = (size.0 / 2.0, size.1 / 2.0);
        // Counter-clockwise on a page whose y grows downwards.
        (w * c + h * s, -w * s + h * c)
    };
    let (a, b) = (half(from), half(to));
    Point {
        x: start.x + a.0 - b.0,
        y: start.y + a.1 - b.1,
    }
}

impl Viewer {
    /// The other objects selected with the selection's, of the same kind (Shift-click).
    pub fn also_selected(&self) -> Vec<Which> {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel
        else {
            return Vec::new();
        };
        match &self.objs.also {
            Some((g, l, w, more)) if (*g, *l, *w) == (graph, layer, which) => more.clone(),
            _ => Vec::new(),
        }
    }

    /// Selects the frame of the layer in hand, else of the first one.
    pub fn select_layer(&mut self) {
        let Some(row) = self.ws.focused().current() else {
            return;
        };
        let layer = match self.sel {
            Selection::Object { graph, layer, .. } | Selection::Axis { graph, layer, .. }
                if graph == row =>
            {
                layer
            }
            _ => 0,
        };
        self.objs.also = None;
        self.sel = Selection::Object {
            graph: row,
            layer,
            which: Which::Frame,
        };
    }

    /// Changes every selected object as `f` says, as one step named `label`.
    pub(crate) fn change_selected(&mut self, label: &str, f: impl Fn(&mut Objects, Which)) {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel.clone()
        else {
            return;
        };
        let Some(before) = self.layer_objects(graph, layer) else {
            return;
        };
        let mut after = before.clone();
        let mut all = vec![which];
        all.extend(self.also_selected());
        for w in all {
            f(&mut after, w);
        }
        self.objects_commit(graph, layer, before, after, label);
    }

    pub fn finish_control(&mut self, c: Ctl) {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel.clone()
        else {
            return;
        };
        let colour = |k: u8| indexed_color(k).unwrap_or_default();
        match c {
            Ctl::Inset => self.add_inset(graph, layer),
            Ctl::DeleteLayer => self.delete_layer(graph, layer),
            Ctl::NextLayer => {
                let n = match self.window(graph) {
                    Some(Window::Graph(g)) => g.layers.len().max(1),
                    _ => 1,
                };
                self.objs.also = None;
                self.sel = Selection::Object {
                    graph,
                    layer: (layer + 1) % n,
                    which: Which::Frame,
                };
            }
            Ctl::Color(k) => self.change_selected("Colour", |o, w| {
                if let Which::Shape(i) = w {
                    if let Some(s) = o.shapes.get_mut(i) {
                        s.color = Some(crate::transparency::keeping(colour(k), s.color));
                    }
                } else if let Some(t) = o.label_mut(w) {
                    t.color = colour(k);
                }
            }),
            Ctl::Thinner | Ctl::Thicker => {
                let by = if c == Ctl::Thicker { 0.5 } else { -0.5 };
                self.change_selected("Line width", |o, w| {
                    if let Which::Shape(i) = w
                        && let Some(s) = o.shapes.get_mut(i)
                    {
                        let now = (s.width + by).clamp(0.5, 20.0);
                        // Dashes scale with the width, as Origin draws them.
                        let k = now.max(0.5) / s.width.max(0.5);
                        s.dash.iter_mut().for_each(|d| *d *= k);
                        s.width = now;
                    }
                })
            }
            Ctl::Dash(code) => self.change_selected("Line style", |o, w| {
                if let Which::Shape(i) = w
                    && let Some(s) = o.shapes.get_mut(i)
                {
                    s.dash = dash_for(code, s.width);
                }
            }),
            Ctl::Fill(k) => self.change_selected("Fill", |o, w| {
                if let Which::Shape(i) = w
                    && let Some(s) = o.shapes.get_mut(i)
                    && s.kind != ShapeKind::Line
                {
                    s.fill = k.map(|k| crate::transparency::keeping(colour(k), s.fill));
                }
            }),
            Ctl::Head(end, k) => self.change_selected("Arrow head", |o, w| {
                if let Which::Shape(i) = w
                    && let Some(s) = o.shapes.get_mut(i)
                    && s.kind == ShapeKind::Line
                {
                    if end {
                        s.end = head(k, s.end);
                    } else {
                        s.begin = head(k, s.begin);
                    }
                }
            }),
            Ctl::Ellipse(e) => self.change_selected("Shape", |o, w| {
                if let Which::Shape(i) = w
                    && let Some(s) = o.shapes.get_mut(i)
                    && matches!(s.kind, ShapeKind::Rectangle | ShapeKind::Ellipse)
                {
                    s.kind = if e {
                        ShapeKind::Ellipse
                    } else {
                        ShapeKind::Rectangle
                    };
                }
            }),
            Ctl::Rotate => self.turn_text(graph, layer, which),
            Ctl::Outline => self.change_selected("Text box", |o, w| {
                if let Some(t) = o.label_mut(w) {
                    let mut f = frame_of(t);
                    if f.border.take().is_none() {
                        (f.border, f.width) = (Some(Rgba(0, 0, 0, 255)), 1.0);
                    } else {
                        f.width = 0.0;
                    }
                    t.frame = Some(f);
                }
            }),
            Ctl::Backing(k) => self.change_selected("Text background", |o, w| {
                if let Some(t) = o.label_mut(w) {
                    let mut f = frame_of(t);
                    let new = match k {
                        Some(255) => Some(Rgba(255, 255, 255, 255)),
                        k => k.map(colour),
                    };
                    f.fill = new.map(|c| crate::transparency::keeping(c, f.fill));
                    t.frame = Some(f);
                }
            }),
            Ctl::Courier => self.change_selected("Font", |o, w| {
                if let Some(t) = o.label_mut(w)
                    && w != Which::Legend
                {
                    t.text = format!("\\f:{COURIER}({})", without_font(&t.text));
                }
            }),
            Ctl::FileFont(font) => self.change_selected("Font", |o, w| {
                if let Some(t) = o.label_mut(w) {
                    t.font = font;
                    // A font around the whole text would win over the chosen one.
                    t.text = without_font(&t.text).to_string();
                }
            }),
            Ctl::Type(f) => {
                let now = self.field_value(graph, layer, f);
                self.objs.field = Some((f, TextEdit::new(&format!("{now:.1}"))));
                self.objs.replace = true;
            }
            Ctl::Alpha => {}
            Ctl::Page(mm) => {
                let Some(Window::Graph(g)) = self.window(graph) else {
                    return;
                };
                let w = f64::from(mm) * MM;
                let h = g.height * w / g.width;
                self.set_page(graph, w, h);
            }
        }
    }

    /// The transparency slider of the selected object, at `y`.
    fn object_alpha(&self, p: &mut crate::paint::Painter<'_>, x: f64, y: &mut f64, w: f64) {
        let Some((label, value)) = self.object_slider() else {
            return;
        };
        p.text(
            x,
            *y + 8.0,
            "Transparency",
            11.0,
            false,
            p.th.muted,
            HAlign::Left,
        );
        *y += 18.0;
        let row = Area {
            x,
            y: *y,
            width: w,
            height: crate::transparency::ROW,
        };
        crate::transparency::draw(p, row, label, value.unwrap_or(0), value.is_err());
        self.objs
            .buttons
            .borrow_mut()
            .push((row, Btn::Set(Ctl::Alpha)));
        *y += crate::transparency::ROW + 6.0;
    }

    fn turn_text(&mut self, row: usize, layer: usize, which: Which) {
        let Some(boxed) = self.object_box(row, layer, which) else {
            return;
        };
        let frame = match self.window(row) {
            Some(Window::Graph(g)) => g.layers.get(layer).map(|l| l.frame),
            _ => None,
        };
        let Some(f) = frame.filter(|f| f.width > 0.0 && f.height > 0.0) else {
            return;
        };
        self.change_selected("Rotate text", |o, w| {
            if let Some(t) = o.label_mut(w)
                && t.rotation.rem_euclid(90.0) == 0.0
            {
                let upright = if (t.rotation / 90.0).rem_euclid(2.0) == 0.0 {
                    (boxed.width, boxed.height)
                } else {
                    (boxed.height, boxed.width)
                };
                let start = Point {
                    x: f.x + t.x * f.width,
                    y: f.y + t.y * f.height,
                };
                let to = (t.rotation + 90.0).rem_euclid(360.0);
                let p = turned(start, upright, t.rotation, to);
                (t.x, t.y, t.rotation) = ((p.x - f.x) / f.width, (p.y - f.y) / f.height, to);
            }
        });
    }

    fn field_value(&self, row: usize, layer: usize, f: Field) -> f64 {
        let Some(Window::Graph(g)) = self.window(row) else {
            return 0.0;
        };
        let r = g.layers.get(layer).map(|l| l.frame).unwrap_or_default();
        match f {
            Field::X => r.x / MM,
            Field::Y => r.y / MM,
            Field::Width => r.width / MM,
            Field::Height => r.height / MM,
            Field::PageWidth => g.width / MM,
            Field::PageHeight => g.height / MM,
        }
    }

    fn apply_field(&mut self, f: Field, text: &str) {
        let Selection::Object { graph, layer, .. } = self.sel.clone() else {
            return;
        };
        let text = text.trim().trim_end_matches("mm").trim();
        let Some(mm) = text
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && v.abs() < 2000.0)
        else {
            self.flash = Some(format!("{text:?} is not a length in millimetres"));
            return;
        };
        let positive = !matches!(f, Field::X | Field::Y);
        if positive && mm < 5.0 {
            self.flash = Some("A width or height is at least 5 mm".into());
            return;
        }
        let v = mm * MM;
        let Some(Window::Graph(g)) = self.window(graph) else {
            return;
        };
        match f {
            Field::PageWidth => {
                let h = g.height;
                self.set_page(graph, v, h);
            }
            Field::PageHeight => {
                let w = g.width;
                self.set_page(graph, w, v);
            }
            _ => {
                let Some(before) = self.layer_objects(graph, layer) else {
                    return;
                };
                let mut r: Rect = before.frame;
                match f {
                    Field::X => r.x = v,
                    Field::Y => r.y = v,
                    Field::Width => r.width = v,
                    Field::Height => r.height = v,
                    _ => {}
                }
                self.set_layer_box(graph, layer, r);
            }
        }
    }

    /// Puts layer `layer` into `r`; the layers of the same figure stay aligned with it.
    fn set_layer_box(&mut self, row: usize, layer: usize, r: Rect) {
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        if layer >= g.layers.len() {
            return;
        }
        let frames = crate::panels::aligned(g, layer, r);
        let moved: Vec<(usize, Objects, Rect)> = g
            .layers
            .iter()
            .zip(frames)
            .enumerate()
            .filter(|(_, (l, f))| l.frame != *f)
            .map(|(i, (l, f))| (i, Objects::of(l), f))
            .collect();
        match moved.len() {
            0 => {}
            1 if moved[0].0 == layer => {
                let before = moved[0].1.clone();
                let mut after = before.clone();
                shapes::reframe(&mut after, r);
                self.objects_commit(row, layer, before, after, "Layer frame");
            }
            _ => {
                let edits = moved
                    .into_iter()
                    .map(|(i, before, f)| {
                        let mut after = before.clone();
                        shapes::reframe(&mut after, f);
                        let edit = crate::plotstyle::PlotEdit::Objects {
                            before: Box::new(before),
                            after: Box::new(after),
                        };
                        (i, edit)
                    })
                    .collect();
                self.commit_layers(row, edits, "Layer frames");
            }
        }
    }

    /// Sets the page size in points; every layer keeps its share of the page.
    fn set_page(&mut self, row: usize, width: f64, height: f64) {
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        if g.layout.is_some() {
            self.flash = Some(crate::layoutpage::FIXED_PAGE.into());
            return;
        }
        let (w0, h0) = (g.width, g.height);
        if !(w0 > 0.0 && h0 > 0.0) || (w0, h0) == (width, height) {
            return;
        }
        let (kx, ky) = (width / w0, height / h0);
        let layers: Vec<Objects> = g.layers.iter().map(Objects::of).collect();
        let mut edits = vec![(
            0,
            crate::plotstyle::PlotEdit::Page {
                before: (w0, h0),
                after: (width, height),
            },
        )];
        for (li, before) in layers.into_iter().enumerate() {
            let mut after = before.clone();
            let r = before.frame;
            shapes::reframe(
                &mut after,
                Rect {
                    x: r.x * kx,
                    y: r.y * ky,
                    width: r.width * kx,
                    height: r.height * ky,
                },
            );
            edits.push((
                li,
                crate::plotstyle::PlotEdit::Objects {
                    before: Box::new(before),
                    after: Box::new(after),
                },
            ));
        }
        self.commit_layers(row, edits, "Page size");
    }

    /// The keys of a number being typed. `true`: taken.
    pub fn finish_field_key(&mut self, text: &str, key: u16, shift: bool, cmd: bool) -> bool {
        let Some((f, edit)) = self.objs.field.as_mut() else {
            return false;
        };
        let f = *f;
        // The first character typed replaces the value shown.
        if self.objs.replace
            && !cmd
            && !text.is_empty()
            && text.chars().all(|c| c.is_ascii_digit() || c == '-')
        {
            *edit = TextEdit::new("");
        }
        self.objs.replace = false;
        match edit.key(text, key, shift, cmd) {
            Outcome::Edited => true,
            Outcome::Ignored => key != textedit::KEY_ESC,
            Outcome::Commit | Outcome::Next { .. } => {
                let typed = edit.text.clone();
                self.objs.field = None;
                self.apply_field(f, &typed);
                true
            }
            Outcome::Cancel => {
                self.objs.field = None;
                true
            }
        }
    }

    /// The tooltip of the control under `pos`.
    pub fn finish_tooltip(&self, pos: Point) -> Option<String> {
        if !matches!(self.sel, Selection::Object { .. }) {
            return None;
        }
        let b = self
            .objs
            .buttons
            .borrow()
            .iter()
            .find(|(r, _)| crate::layout::contains(*r, pos))
            .map(|(_, b)| *b)?;
        Some(match b {
            Btn::Set(c) => c.tip(),
            Btn::Smaller => "Smaller text, by 1 pt (-)".into(),
            Btn::Larger => "Larger text, by 1 pt (+)".into(),
            Btn::Edit => "Edit the text on the page (Return)".into(),
            Btn::Delete => "Delete what is selected (Backspace)".into(),
            Btn::Regenerate => "Write the legend again, one line for each plot".into(),
        })
    }

    /// The controls below the heading of the inspector for the selected object, from `y` down.
    pub fn finish_controls(
        &self,
        p: &mut crate::paint::Painter<'_>,
        ins: Area,
        row: usize,
        layer: usize,
        which: Which,
        mut y: f64,
    ) {
        let th = p.th;
        let x = ins.x + crate::layout::INSPECTOR_PAD;
        let w = ins.width - 2.0 * crate::layout::INSPECTOR_PAD;
        let Some(o) = self.layer_objects(row, layer) else {
            return;
        };
        let push = |r: Area, b: Btn| self.objs.buttons.borrow_mut().push((r, b));
        let caption = |p: &mut crate::paint::Painter<'_>, y: &mut f64, s: &str| {
            p.text(x, *y + 8.0, s, 11.0, false, th.muted, HAlign::Left);
            *y += 20.0;
        };
        // A row of labelled buttons; `on` marks the one in effect.
        let buttons =
            |p: &mut crate::paint::Painter<'_>, y: &mut f64, items: &[(&str, Btn, bool)]| {
                let n = items.len() as f64;
                let bw = (w - 4.0 * (n - 1.0)) / n;
                for (k, (label, b, on)) in items.iter().enumerate() {
                    let r = Area {
                        x: x + k as f64 * (bw + 4.0),
                        y: *y,
                        width: bw,
                        height: 24.0,
                    };
                    let fill = if *on { th.selected } else { th.field };
                    let ink = if *on { th.selected_text } else { th.text };
                    p.round(r, 5.0, Some(fill), Some(th.line));
                    p.text(
                        r.x + bw / 2.0,
                        r.y + 12.0,
                        label,
                        11.0,
                        false,
                        ink,
                        HAlign::Center,
                    );
                    push(r, *b);
                }
                *y += 30.0;
            };
        // Palette swatches, with "none" first where there is one.
        let swatches = |p: &mut crate::paint::Painter<'_>,
                        y: &mut f64,
                        shown: Option<Option<Rgba>>,
                        none: Option<Ctl>,
                        of: &dyn Fn(u8) -> Ctl| {
            let cell = (w / 7.0).floor();
            let mut at = 0.0;
            let mut put = |p: &mut crate::paint::Painter<'_>, c: Option<Rgba>, ctl: Ctl| {
                let r = Area {
                    x: x + (at % 7.0) * cell,
                    y: *y + (at / 7.0_f64).floor() * 20.0,
                    width: cell - 4.0,
                    height: 16.0,
                };
                let fill = c.map(|c| exodus_scene::Color {
                    r: c.0,
                    g: c.1,
                    b: c.2,
                    a: 255,
                });
                let on =
                    shown.is_some_and(|s| s.map(|s| (s.0, s.1, s.2)) == c.map(|c| (c.0, c.1, c.2)));
                p.round(r, 3.0, fill, Some(if on { th.accent } else { th.line }));
                if on {
                    p.round(crate::paint::inset(r, -2.0), 4.0, None, Some(th.accent));
                }
                if c.is_none() {
                    p.line(
                        Point {
                            x: r.x + 2.0,
                            y: r.y + r.height - 2.0,
                        },
                        Point {
                            x: r.x + r.width - 2.0,
                            y: r.y + 2.0,
                        },
                        crate::paint::stroke(th.muted, 1.0),
                    );
                }
                push(r, Btn::Set(ctl));
                at += 1.0;
            };
            if let Some(c) = none {
                put(p, None, c);
            }
            for k in 0..SWATCHES {
                put(p, indexed_color(k), of(k));
            }
            *y += (at / 7.0_f64).ceil() * 20.0 + 6.0;
        };
        let set = |c: Ctl| Btn::Set(c);
        match which {
            Which::Text(_) | Which::Legend => {
                let Some(t) = o.label(which) else { return };
                caption(p, &mut y, "Colour");
                swatches(p, &mut y, Some(Some(t.color)), None, &Ctl::Color);
                let f = frame_of(t);
                let quarter = t.rotation.rem_euclid(90.0) == 0.0;
                let angle = format!("Turn ({:.0}\u{b0})", t.rotation);
                if quarter {
                    buttons(
                        p,
                        &mut y,
                        &[
                            (&angle, set(Ctl::Rotate), false),
                            ("Box", set(Ctl::Outline), f.border.is_some()),
                        ],
                    );
                } else {
                    buttons(p, &mut y, &[("Box", set(Ctl::Outline), f.border.is_some())]);
                }
                caption(p, &mut y, "Background");
                swatches(p, &mut y, Some(f.fill), Some(Ctl::Backing(None)), &|k| {
                    Ctl::Backing(Some(k))
                });
                self.object_alpha(p, x, &mut y, w);
                caption(p, &mut y, "Font");
                // A font around the whole text wins over the file's field.
                let wrapped = without_font(&t.text) != t.text;
                let field = |f: Option<Font>| !wrapped && t.font == f;
                let mut items = vec![
                    ("Default", set(Ctl::FileFont(None)), field(None)),
                    (
                        "Arial",
                        set(Ctl::FileFont(Some(Font::Arial))),
                        field(Some(Font::Arial)),
                    ),
                    (
                        "Times",
                        set(Ctl::FileFont(Some(Font::TimesNewRoman))),
                        field(Some(Font::TimesNewRoman)),
                    ),
                ];
                if matches!(which, Which::Text(_)) {
                    let on = t.text.starts_with(&format!("\\f:{COURIER}("));
                    items.push(("Courier", set(Ctl::Courier), on));
                }
                buttons(p, &mut y, &items);
            }
            Which::Shape(i) => {
                let Some(s) = o.shapes.get(i) else { return };
                if s.kind == ShapeKind::Polygon {
                    caption(p, &mut y, "A filled area or polygon is shown, not changed.");
                    return;
                }
                caption(p, &mut y, "Colour");
                swatches(p, &mut y, Some(s.color), None, &Ctl::Color);
                caption(p, &mut y, &format!("Line width {:.1} pt", s.width));
                buttons(
                    p,
                    &mut y,
                    &[
                        ("Thinner", set(Ctl::Thinner), false),
                        ("Wider", set(Ctl::Thicker), false),
                    ],
                );
                let drawn = |c: u8| {
                    let d = dash_for(c, s.width);
                    d.len() == s.dash.len()
                        && d.iter().zip(&s.dash).all(|(a, b)| (a - b).abs() < 0.05)
                };
                let dashes = DASHES.map(|(c, n)| (n, set(Ctl::Dash(c)), drawn(c)));
                buttons(p, &mut y, &dashes);
                if s.kind == ShapeKind::Line {
                    for (end, h, name) in [(false, s.begin, "Start"), (true, s.end, "End")] {
                        caption(p, &mut y, name);
                        let now = head_of(h);
                        let names = ["None", "Filled", "Open", "Bar"];
                        let items: Vec<(&str, Btn, bool)> = names
                            .iter()
                            .enumerate()
                            .map(|(k, n)| (*n, set(Ctl::Head(end, k as u8)), now == k as u8))
                            .collect();
                        buttons(p, &mut y, &items);
                    }
                    self.object_alpha(p, x, &mut y, w);
                } else {
                    let e = s.kind == ShapeKind::Ellipse;
                    buttons(
                        p,
                        &mut y,
                        &[
                            ("Rectangle", set(Ctl::Ellipse(false)), !e),
                            ("Ellipse", set(Ctl::Ellipse(true)), e),
                        ],
                    );
                    caption(p, &mut y, "Fill");
                    swatches(p, &mut y, Some(s.fill), Some(Ctl::Fill(None)), &|k| {
                        Ctl::Fill(Some(k))
                    });
                    self.object_alpha(p, x, &mut y, w);
                }
                buttons(p, &mut y, &[("Delete", Btn::Delete, false)]);
            }
            Which::Frame => {
                let layers = match self.window(row) {
                    Some(Window::Graph(g)) if g.layout.is_none() => g.layers.len(),
                    _ => 0,
                };
                if layers > 1 {
                    caption(p, &mut y, &format!("Layer {} of {layers}", layer + 1));
                    buttons(p, &mut y, &[("Next layer", set(Ctl::NextLayer), false)]);
                }
                if layers > 0 {
                    buttons(
                        p,
                        &mut y,
                        &[
                            ("Add inset", set(Ctl::Inset), false),
                            ("Delete layer", set(Ctl::DeleteLayer), false),
                        ],
                    );
                }
                for (f, _, name) in FIELDS {
                    if f == Field::PageWidth {
                        y += 6.0;
                        caption(p, &mut y, "Page width for a journal (mm)");
                        let names = PRESETS.map(|p| p.to_string());
                        let items: Vec<(&str, Btn, bool)> = names
                            .iter()
                            .zip(PRESETS)
                            .map(|(n, mm)| {
                                let now = self.field_value(row, layer, Field::PageWidth);
                                (
                                    n.as_str(),
                                    set(Ctl::Page(mm)),
                                    (now - f64::from(mm)).abs() < 0.2,
                                )
                            })
                            .collect();
                        buttons(p, &mut y, &items);
                        // Origin can scale them with the layer; which way a file asks for is
                        // not established, so they are kept.
                        p.text(
                            x,
                            y + 10.0,
                            "Text keeps its size in points.",
                            12.0,
                            false,
                            th.muted,
                            HAlign::Left,
                        );
                        y += 24.0;
                    }
                    p.text(x, y + 12.0, name, 12.0, false, th.muted, HAlign::Left);
                    let r = Area {
                        x: x + w * 0.45,
                        y,
                        width: w * 0.55,
                        height: 24.0,
                    };
                    let typing = self.objs.field.as_ref().filter(|(k, _)| *k == f);
                    let shown = match typing {
                        Some((_, e)) => format!("{}|", e.text),
                        None => format!("{:.1} mm", self.field_value(row, layer, f)),
                    };
                    let edge = if typing.is_some() { th.accent } else { th.line };
                    p.round(r, 5.0, Some(th.field), Some(edge));
                    p.text(
                        r.x + 8.0,
                        r.y + 12.0,
                        &shown,
                        12.0,
                        false,
                        th.text,
                        HAlign::Left,
                    );
                    push(r, set(Ctl::Type(f)));
                    y += 28.0;
                }
            }
        }
    }
}

fn frame_of(t: &TextLabel) -> TextFrame {
    t.frame.unwrap_or(TextFrame {
        border: None,
        width: 0.0,
        fill: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_around_the_whole_text_is_replaced_not_nested() {
        assert_eq!(without_font("\\f:Arial(2\\+(2) (a))"), "2\\+(2) (a)");
        assert_eq!(
            without_font("\\f:Arial(a) and \\f:Arial(b)"),
            "\\f:Arial(a) and \\f:Arial(b)"
        );
        assert_eq!(without_font("plain"), "plain");
    }

    #[test]
    fn a_quarter_turn_keeps_the_middle() {
        let p = turned(Point { x: 10.0, y: 10.0 }, (40.0, 10.0), 0.0, 90.0);
        // The middle was (30, 15); read upwards the start is below and left of it.
        assert!((p.x - 25.0).abs() < 1e-9 && (p.y - 35.0).abs() < 1e-9);
    }

    #[test]
    fn controls_have_names() {
        assert_eq!(Ctl::named("color:3"), Some(Ctl::Color(3)));
        assert_eq!(Ctl::named("head-end:1"), Some(Ctl::Head(true, 1)));
        assert_eq!(Ctl::named("field:pw"), Some(Ctl::Type(Field::PageWidth)));
        assert_eq!(Ctl::named("fill:none"), Some(Ctl::Fill(None)));
    }
}
