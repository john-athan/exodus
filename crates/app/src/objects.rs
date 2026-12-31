//! Texts and the legend on a graph page: add (the T key, then a click), edit in place (double
//! click), move (drag), resize (plus and minus), delete (Backspace), and what Save writes of
//! them.
//!
//! Every action is one undo step: a [`PlotEdit::Objects`] of the style command, which holds the
//! texts and the legend of the layer as they were and as they are. Save finds what changed by
//! comparing the project with the file's (`text_steps`), the way it does for plot styles.
//!
//! In the one-line field a line break shows as the pilcrow; Shift-Return types one. Cmd-B and
//! Cmd-I wrap the selection in Origin's bold and italic escapes.

use crate::edit::Command;
use crate::figure;
use crate::interact::ProjectAxes;
use crate::layout;
use crate::platform::Modifiers;
use crate::plotstyle::{PlotEdit, StyleChange};
use crate::save::{Step, TextOp};
use crate::selection::Selection;
use crate::shapes::{self, Handle, Tool};
use crate::split::PaneId;
use crate::textedit::{self, Outcome, TextEdit};
use crate::view::{Drag, Viewer};
use exodus_model::{ColorScale, Graph, Layer, Picture, Rgba, Shape, ShapeKind, TextLabel, Window};
use exodus_scene::{Point, Rect};

/// The pilcrow stands for a line break in the one-line field.
const BREAK: &str = "\u{b6}";
/// The size a new text gets, in points.
const NEW_SIZE: f64 = 12.0;
const KEY_B: u16 = 11;
const KEY_I: u16 = 34;

/// Which object of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Legend,
    Text(usize),
    /// A drawn object (`shapes.rs`).
    Shape(usize),
    /// The layer's frame.
    Frame,
}

// The layers (by graph id) whose texts the person changed. Save compares texts only there: a
// layer's texts also hold point labels, which follow the cells and are not edits. The legend
// holds none and is compared always, whoever changed it (a fit adds a line to it).
// One per thread: the windows run on one thread, and each test on its own.
thread_local! {
    static TOUCHED: std::cell::RefCell<std::collections::BTreeSet<(exodus_model::WindowId, usize)>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// A new document starts with none touched.
pub fn forget_touched() {
    TOUCHED.with_borrow_mut(std::collections::BTreeSet::clear);
}

fn touched(id: exodus_model::WindowId, layer: usize) -> bool {
    TOUCHED.with_borrow(|t| t.contains(&(id, layer)))
}

/// Says that the texts or legend of a layer were changed by the person.
pub(crate) fn mark_touched(id: exodus_model::WindowId, layer: usize) {
    TOUCHED.with_borrow_mut(|t| t.insert((id, layer)));
}

/// What of one layer is edited on the page (texts, legend, drawn objects, the frame and what
/// moves with it): what an undo step swaps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Objects {
    pub texts: Vec<TextLabel>,
    pub legend: Option<TextLabel>,
    pub shapes: Vec<Shape>,
    pub frame: exodus_model::Rect,
    pub color_scale: Option<ColorScale>,
    pub pictures: Vec<Picture>,
}

impl Objects {
    pub fn of(l: &Layer) -> Objects {
        Objects {
            texts: l.texts.clone(),
            legend: l.legend.clone(),
            shapes: l.shapes.clone(),
            frame: l.frame,
            color_scale: l.color_scale.clone(),
            pictures: l.pictures.clone(),
        }
    }

    pub fn put(&self, l: &mut Layer) {
        l.texts = self.texts.clone();
        l.legend = self.legend.clone();
        l.shapes = self.shapes.clone();
        l.frame = self.frame;
        l.color_scale = self.color_scale.clone();
        l.pictures = self.pictures.clone();
    }

    pub fn label(&self, w: Which) -> Option<&TextLabel> {
        match w {
            Which::Legend => self.legend.as_ref(),
            Which::Text(i) => self.texts.get(i),
            Which::Shape(_) | Which::Frame => None,
        }
    }

    pub fn label_mut(&mut self, w: Which) -> Option<&mut TextLabel> {
        match w {
            Which::Legend => self.legend.as_mut(),
            Which::Text(i) => self.texts.get_mut(i),
            Which::Shape(_) | Which::Frame => None,
        }
    }
}

/// A text being typed into on the page.
#[derive(Clone, Debug)]
pub struct ObjEdit {
    pub pane: PaneId,
    pub graph: usize,
    pub layer: usize,
    /// `None`: a new text, not yet in the layer.
    pub which: Option<Which>,
    /// Where a new text goes, as fractions of the layer frame.
    pub at: (f64, f64),
    pub edit: TextEdit,
}

/// A press on an object that may become a move.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjDrag {
    pub layer: usize,
    pub which: Which,
    /// The page point pressed.
    pub grab: Point,
    /// The layer's objects at the press.
    pub start: Objects,
    /// The tree row of the graph.
    pub row: usize,
    /// The pointer went past the click slop: the object is moving.
    pub moved: bool,
    /// The press also selected a plot (a legend entry): a move selects the legend instead.
    pub from_entry: bool,
    /// What of the object is dragged.
    pub handle: Handle,
    /// A new object is being drawn: the layer's objects without it.
    pub drawn: Option<Objects>,
}

/// A button of the object inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Btn {
    Smaller,
    Larger,
    Edit,
    Delete,
    Regenerate,
    /// A control of `finish.rs`.
    Set(crate::finish::Ctl),
}

impl Btn {
    /// A button named as scripts do: `obj:smaller`, `obj:larger`, `obj:edit`, `obj:delete`,
    /// `obj:regenerate`.
    pub fn named(s: &str) -> Option<Btn> {
        Some(match s {
            "smaller" => Btn::Smaller,
            "larger" => Btn::Larger,
            "edit" => Btn::Edit,
            "delete" => Btn::Delete,
            "regenerate" => Btn::Regenerate,
            _ => Btn::Set(crate::finish::Ctl::named(s)?),
        })
    }
}

#[derive(Default)]
pub struct ObjState {
    /// The buttons of the inspector as drawn in the last frame.
    pub buttons: std::cell::RefCell<Vec<(Rect, Btn)>>,
    /// The next click on a graph page puts a new text there.
    pub adding: bool,
    pub edit: Option<ObjEdit>,
    pub drag: Option<ObjDrag>,
    /// The next drag on a graph page draws an object.
    pub tool: Option<Tool>,
    /// Objects selected besides the selection's: the graph, layer and object they go with.
    pub also: Option<(usize, usize, Which, Vec<Which>)>,
    /// The guide lines the running drag snapped to: a vertical one's x, a horizontal one's y.
    pub guides: (Option<f64>, Option<f64>),
    /// A number of the frame or page being typed.
    pub field: Option<(crate::finish::Field, TextEdit)>,
    /// The next character typed replaces the number shown.
    pub replace: bool,
    /// Shift is held during a drag.
    pub shift: bool,
}

/// The text the field shows: line breaks as pilcrows.
fn field_text(t: &str) -> String {
    t.replace("\r\n", BREAK).replace('\n', BREAK)
}

fn scene_rect(r: exodus_model::Rect) -> Rect {
    Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

/// A rough size of a text, for where to look for it and for a box when the page has none.
fn guess(t: &TextLabel, frame: Rect) -> Rect {
    let size = if t.size > 0.0 { t.size } else { NEW_SIZE };
    let lines: Vec<&str> = t
        .text
        .split(['\n', '\r'])
        .filter(|l| !l.is_empty())
        .collect();
    let chars = lines
        .iter()
        .map(|l| l.chars().filter(|c| !"\\()".contains(*c)).count())
        .max()
        .unwrap_or(1) as f64;
    Rect {
        x: frame.x + t.x * frame.width,
        y: frame.y + t.y * frame.height,
        width: 0.55 * size * chars.max(1.0),
        height: 1.25 * size * (lines.len().max(1) as f64),
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = (
        (a.x + a.width).max(b.x + b.width),
        (a.y + a.height).max(b.y + b.height),
    );
    Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

impl Viewer {
    /// The page rectangle of an object of layer `layer` of graph `row`.
    pub fn object_box(&self, row: usize, layer: usize, w: Which) -> Option<Rect> {
        let Some(Window::Graph(g)) = self.window(row) else {
            return None;
        };
        let l = g.layers.get(layer)?;
        let f = Rect {
            x: l.frame.x,
            y: l.frame.y,
            width: l.frame.width,
            height: l.frame.height,
        };
        let t = match w {
            Which::Legend => l.legend.as_ref()?,
            Which::Text(i) => l.texts.get(i)?,
            Which::Shape(_) | Which::Frame => return shapes::page_box(g, layer, w).map(scene_rect),
        };
        if w == Which::Legend {
            let gv = self.graphs.get(&row)?;
            let mut rects = gv
                .geom
                .legend
                .iter()
                .filter(|(li, _, _)| *li == layer)
                .map(|(_, _, r)| *r);
            if let Some(first) = rects.next() {
                let u = rects.fold(first, union);
                return Some(crate::paint::inset(u, -4.0));
            }
            return Some(guess(t, f));
        }
        // A text the page drew: its rectangle from the scene.
        if let Some(scene) = self.graphs.get(&row).and_then(|g| g.scene.as_ref()) {
            let style = exodus_plot::Style::new(
                if t.size > 0.0 { t.size } else { NEW_SIZE },
                exodus_scene::FontFamily::Sans,
                exodus_scene::Color::BLACK,
            );
            let runs = exodus_plot::parse_rich_text(&t.text, &style).runs;
            if let Some(r) = figure::find_text(&scene.items, &runs, &self.metrics) {
                return Some(r);
            }
        }
        Some(guess(t, f))
    }

    /// The object under page point `q` of graph `row`, the topmost (texts over the legend).
    pub fn object_at(&self, row: usize, q: Point) -> Option<(usize, Which)> {
        let Some(Window::Graph(g)) = self.window(row) else {
            return None;
        };
        for (li, l) in g.layers.iter().enumerate().rev() {
            for i in (0..l.texts.len()).rev() {
                if let Some(r) = self.object_box(row, li, Which::Text(i))
                    && layout::contains(crate::paint::inset(r, -3.0), q)
                {
                    return Some((li, Which::Text(i)));
                }
            }
            if l.legend.is_some()
                && let Some(r) = self.object_box(row, li, Which::Legend)
                && layout::contains(r, q)
            {
                return Some((li, Which::Legend));
            }
        }
        None
    }

    /// The layer whose frame holds page point `q`, else the first.
    fn layer_at(g: &Graph, q: Point) -> usize {
        g.layers
            .iter()
            .position(|l| {
                layout::contains(
                    Rect {
                        x: l.frame.x,
                        y: l.frame.y,
                        width: l.frame.width,
                        height: l.frame.height,
                    },
                    q,
                )
            })
            .unwrap_or(0)
    }

    /// Runs `after` for layer `layer` of graph `row` as one undo step.
    pub fn objects_commit(
        &mut self,
        row: usize,
        layer: usize,
        before: Objects,
        after: Objects,
        label: &str,
    ) -> bool {
        if before == after {
            return false;
        }
        let edit = PlotEdit::Objects {
            before: Box::new(before),
            after: Box::new(after),
        };
        self.commit_layers(row, vec![(layer, edit)], label);
        true
    }

    /// Runs edits of several layers of graph `row` as one undo step.
    pub fn commit_layers(&mut self, row: usize, edits: Vec<(usize, PlotEdit)>, label: &str) {
        for (layer, _) in &edits {
            mark_touched(self.window_id(row), *layer);
        }
        let cmd = Command {
            tree: None,
            label: label.to_string(),
            changes: Vec::new(),
            fit: None,
            sheet: None,
            graph: None,
            style: Some(Box::new(StyleChange {
                graph: row,
                layer: 0,
                edits: vec![PlotEdit::Layers(edits)],
            })),
        };
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.relayout(&[row]);
        self.flash = Some(label.to_string());
    }

    pub fn layer_objects(&self, row: usize, layer: usize) -> Option<Objects> {
        match self.window(row) {
            Some(Window::Graph(g)) => g.layers.get(layer).map(Objects::of),
            _ => None,
        }
    }

    pub fn set_layer_objects(&mut self, row: usize, layer: usize, o: &Objects) {
        if let Some(Window::Graph(g)) = self
            .rows
            .get(row)
            .and_then(|r| crate::rows::window_mut(&mut self.project, r))
            && let Some(l) = g.layers.get_mut(layer)
        {
            o.put(l);
        }
    }

    // -- press, drag, release -----------------------------------------------------------------

    /// A press on a graph page. `true`: it was about an object (or the new text) and nothing else
    /// should happen.
    pub fn objects_press(
        &mut self,
        pane: PaneId,
        row: usize,
        body: Rect,
        pos: Point,
        clicks: u32,
        mods: Modifiers,
    ) -> bool {
        if self.objs.edit.is_some() {
            self.commit_obj_edit();
        }
        let Some(pl) = self.placement(pane, row, body) else {
            return false;
        };
        let q = pl.to_page(pos);
        self.objs.field = None;
        if let Some(tool) = self.objs.tool.take() {
            self.draw_press(pane, row, q, tool);
            return true;
        }
        if self.objs.adding {
            self.objs.adding = false;
            let Some(Window::Graph(g)) = self.window(row) else {
                return false;
            };
            let layer = Self::layer_at(g, q);
            let Some(l) = g.layers.get(layer) else {
                return true;
            };
            if !(l.frame.width > 0.0 && l.frame.height > 0.0) {
                return true;
            }
            let at = (
                (q.x - l.frame.x) / l.frame.width,
                (q.y - l.frame.y) / l.frame.height,
            );
            self.objs.edit = Some(ObjEdit {
                pane,
                graph: row,
                layer,
                which: None,
                at,
                edit: TextEdit::new(""),
            });
            self.sel = Selection::None;
            return true;
        }
        if mods.cmd {
            return false;
        }
        let (reach, _) = Self::reach(&pl);
        // A handle of what is selected wins over what lies under it.
        if !mods.shift
            && let Some((layer, which, k)) = self.shape_handle_at(row, q, reach)
        {
            return self.start_drag(pane, row, layer, which, q, Handle::At(k), false);
        }
        // Points and axis titles of the page win over a text or drawn object lying on them.
        let hit = self.graphs.get(&row).map(|gv| gv.geom.hit(q, reach, 26.0));
        let on_point = matches!(hit, Some(figure::Hit::Point(_)));
        let found = self.object_at(row, q).filter(|_| !on_point).or_else(|| {
            let Some(Window::Graph(g)) = self.window(row) else {
                return None;
            };
            if on_point {
                return None;
            }
            // An axis line wins over a filled shape around it: a band behind the data spans
            // the frame and would otherwise take every press on both x axes.
            let on_axis = self
                .graphs
                .get(&row)
                .is_some_and(|gv| matches!(gv.geom.hit(q, reach, 0.0), figure::Hit::Axis(_)));
            shapes::shape_at(g, q, reach)
                .filter(|&(l, i)| !on_axis || g.layers[l].shapes[i].fill.is_none())
                .map(|(l, i)| (l, Which::Shape(i)))
        });
        // Alt takes the layer's frame; a drag inside a selected frame moves it.
        let found = if mods.alt {
            let Some(Window::Graph(g)) = self.window(row) else {
                return false;
            };
            Some((Self::layer_at(g, q), Which::Frame))
        } else {
            found.or_else(|| {
                let Selection::Object {
                    graph,
                    layer,
                    which: Which::Frame,
                } = self.sel
                else {
                    return None;
                };
                let inside = self
                    .object_box(row, layer, Which::Frame)
                    .is_some_and(|r| layout::contains(r, q));
                (graph == row && inside && hit.is_none_or(|h| h == figure::Hit::Nothing))
                    .then_some((layer, Which::Frame))
            })
        };
        let Some((layer, which)) = found else {
            return false;
        };
        if mods.shift {
            return self.toggle_selected(row, layer, which);
        }
        let from_entry = matches!(hit, Some(figure::Hit::Plot(..))) && which == Which::Legend;
        if clicks >= 2 && matches!(which, Which::Text(_) | Which::Legend) {
            self.sel = Selection::Object {
                graph: row,
                layer,
                which,
            };
            self.begin_obj_edit(pane, row, layer, which);
            return true;
        }
        self.start_drag(pane, row, layer, which, q, Handle::Move, from_entry)
    }

    /// Selects `which` and begins a drag of it.
    #[allow(clippy::too_many_arguments)]
    fn start_drag(
        &mut self,
        pane: PaneId,
        row: usize,
        layer: usize,
        which: Which,
        q: Point,
        handle: Handle,
        from_entry: bool,
    ) -> bool {
        let Some(start) = self.layer_objects(row, layer) else {
            return false;
        };
        self.objs.drag = Some(ObjDrag {
            row,
            layer,
            which,
            grab: q,
            start,
            moved: false,
            from_entry,
            handle,
            drawn: None,
        });
        self.drag = Drag::Object { pane, graph: row };
        if from_entry {
            // A click on a legend entry still selects its plot; only a drag takes the legend.
            return false;
        }
        // Another object of a group selected together keeps the group.
        let also = self.also_selected();
        let primary = match self.sel {
            Selection::Object {
                graph,
                layer: l,
                which,
            } if graph == row && l == layer => Some(which),
            _ => None,
        };
        if let Some(p) = primary
            && also.contains(&which)
        {
            let mut more: Vec<Which> = also.into_iter().filter(|&w| w != which).collect();
            more.push(p);
            self.objs.also = Some((row, layer, which, more));
        } else if primary != Some(which) {
            self.objs.also = None;
        }
        self.sel = Selection::Object {
            graph: row,
            layer,
            which,
        };
        true
    }

    /// Shift-click: adds an object of the selection's kind and layer to it, or takes it out.
    fn toggle_selected(&mut self, row: usize, layer: usize, which: Which) -> bool {
        let kind = |w: Which| std::mem::discriminant(&w);
        match self.sel {
            Selection::Object {
                graph,
                layer: l,
                which: first,
            } if graph == row && l == layer && kind(first) == kind(which) && first != which => {
                let mut more = self.also_selected();
                match more.iter().position(|&w| w == which) {
                    Some(i) => {
                        more.remove(i);
                    }
                    None => more.push(which),
                }
                self.objs.also = Some((row, layer, first, more));
            }
            _ => {
                self.objs.also = None;
                self.sel = Selection::Object {
                    graph: row,
                    layer,
                    which,
                };
            }
        }
        true
    }

    pub fn object_drag(&mut self, pane: PaneId, row: usize, pos: Point) {
        let Some(mut d) = self.objs.drag.take() else {
            return;
        };
        let views = self.pane_views();
        let Some(v) = views.iter().find(|v| v.id == pane) else {
            self.objs.drag = Some(d);
            return;
        };
        let Some(pl) = self.placement(pane, row, v.parts.body) else {
            self.objs.drag = Some(d);
            return;
        };
        let q = pl.to_page(pos);
        let (dx, dy) = (q.x - d.grab.x, q.y - d.grab.y);
        if !d.moved && dx.hypot(dy) * pl.scale < 4.0 {
            self.objs.drag = Some(d);
            return;
        }
        d.moved = true;
        let boxed = self.object_box(row, d.layer, d.which);
        let also = self.also_selected();
        let Some(Window::Graph(g)) = self.window(row) else {
            self.objs.drag = Some(d);
            return;
        };
        if g.layers
            .get(d.layer)
            .is_some_and(|l| l.frame.width > 0.0 && l.frame.height > 0.0)
        {
            // The box of the object as it was pressed.
            let start_box = {
                let mut then = g.clone();
                d.start.put(&mut then.layers[d.layer]);
                shapes::page_box(&then, d.layer, d.which).or_else(|| {
                    let t = d.start.label(d.which)?;
                    let (b, l) = (boxed?, g.layers[d.layer].frame);
                    let now = Objects::of(&g.layers[d.layer]);
                    let n = now.label(d.which)?;
                    Some(exodus_model::Rect {
                        x: b.x + (t.x - n.x) * l.width,
                        y: b.y + (t.y - n.y) * l.height,
                        width: b.width,
                        height: b.height,
                    })
                })
            };
            let drag = shapes::Drag {
                layer: d.layer,
                which: d.which,
                also: &also,
                handle: d.handle,
                start: &d.start,
                boxed: start_box.unwrap_or_default(),
            };
            let shift = self.objs.shift;
            let (now, gx, gy) = shapes::dragged(g, &drag, (dx, dy), Self::reach(&pl).1, shift);
            self.objs.guides = (gx, gy);
            self.set_layer_objects(row, d.layer, &now);
            self.relayout(&[row]);
            self.sel = Selection::Object {
                graph: row,
                layer: d.layer,
                which: d.which,
            };
        }
        self.objs.drag = Some(d);
    }

    pub fn cancel_object_drag(&mut self) {
        if let Some(d) = self.objs.drag.take()
            && (d.moved || d.drawn.is_some())
        {
            let was = d.drawn.as_ref().unwrap_or(&d.start);
            self.set_layer_objects(d.row, d.layer, was);
            self.relayout(&[d.row]);
        }
    }

    pub fn object_release(&mut self) {
        let Some(d) = self.objs.drag.take() else {
            return;
        };
        self.objs.guides = (None, None);
        let row = d.row;
        if !d.moved {
            // A click while drawing draws nothing.
            if let Some(was) = d.drawn {
                self.set_layer_objects(row, d.layer, &was);
                self.sel = Selection::None;
                self.relayout(&[row]);
            }
            return;
        }
        let Some(after) = self.layer_objects(row, d.layer) else {
            return;
        };
        // The live move already changed the project: put the start back so the command's
        // before is true, then run it.
        let before = d.drawn.clone().unwrap_or(d.start);
        self.set_layer_objects(row, d.layer, &before);
        let what = match (d.which, d.handle, d.drawn.is_some()) {
            (_, _, true) => "Draw",
            (Which::Legend, ..) => "Move legend",
            (Which::Text(_), ..) => "Move text",
            (Which::Shape(_), Handle::Move, _) => "Move object",
            (Which::Shape(_), ..) => "Resize object",
            (Which::Frame, Handle::Move, _) => "Move layer",
            (Which::Frame, ..) => "Resize layer",
        };
        self.objects_commit(row, d.layer, before, after, what);
    }

    // -- edit in place ------------------------------------------------------------------------

    pub fn begin_obj_edit(&mut self, pane: PaneId, row: usize, layer: usize, which: Which) {
        let Some(o) = self.layer_objects(row, layer) else {
            return;
        };
        let Some(t) = o.label(which) else { return };
        self.objs.edit = Some(ObjEdit {
            pane,
            graph: row,
            layer,
            which: Some(which),
            at: (t.x, t.y),
            edit: TextEdit::new(&field_text(&t.text)),
        });
    }

    /// Applies what was typed: a new text, or a changed one.
    pub fn commit_obj_edit(&mut self) {
        let Some(e) = self.objs.edit.take() else {
            return;
        };
        let text = e.edit.text.replace(BREAK, "\n");
        let Some(before) = self.layer_objects(e.graph, e.layer) else {
            return;
        };
        let mut after = before.clone();
        let label = match e.which {
            None => {
                if text.trim().is_empty() {
                    return;
                }
                after.texts.push(TextLabel {
                    text,
                    x: e.at.0,
                    y: e.at.1,
                    size: NEW_SIZE,
                    color: Rgba(0, 0, 0, 255),
                    ..TextLabel::default()
                });
                self.sel = Selection::Object {
                    graph: e.graph,
                    layer: e.layer,
                    which: Which::Text(after.texts.len() - 1),
                };
                "Add text"
            }
            Some(w) => {
                let Some(t) = after.label_mut(w) else { return };
                if t.text == text || text.trim().is_empty() {
                    return;
                }
                t.text = text;
                match w {
                    Which::Legend => "Edit legend",
                    _ => "Edit text",
                }
            }
        };
        self.objects_commit(e.graph, e.layer, before, after, label);
    }

    pub fn cancel_obj_edit(&mut self) {
        self.objs.edit = None;
    }

    /// Where the field of a text being typed into is on screen.
    pub fn obj_field(&mut self) -> Option<Rect> {
        let e = self.objs.edit.clone()?;
        let views = self.pane_views();
        let v = views.iter().find(|v| v.id == e.pane)?;
        let pl = self.placement(e.pane, e.graph, v.parts.body)?;
        let Some(Window::Graph(g)) = self.window(e.graph) else {
            return None;
        };
        let l = g.layers.get(e.layer)?;
        let at = pl.to_screen(Point {
            x: l.frame.x + e.at.0 * l.frame.width,
            y: l.frame.y + e.at.1 * l.frame.height,
        });
        // Kept inside the pane while typing; the stored position is not touched.
        let body = v.parts.body;
        let width = 300.0_f64.min((body.width - 8.0).max(40.0));
        let height = 30.0;
        let x =
            at.x.round()
                .min(body.x + body.width - width - 4.0)
                .max(body.x + 4.0);
        let y = (at.y - 4.0)
            .round()
            .min(body.y + body.height - height - 4.0)
            .max(body.y + 4.0);
        Some(Rect {
            x,
            y,
            width,
            height,
        })
    }

    // -- keys ---------------------------------------------------------------------------------

    /// The keys of the page's texts: typing into one, T to add, plus and minus for the size,
    /// Backspace or Delete to remove what is selected. `true`: the key was taken.
    pub fn object_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if self.objs.edit.is_some() {
            return self.obj_edit_key(text, key, mods);
        }
        if self.finish_field_key(text, key, mods.shift, mods.cmd) {
            return true;
        }
        let on_graph = self
            .ws
            .focused()
            .current()
            .is_some_and(|t| matches!(self.window(t), Some(Window::Graph(_))));
        if (self.objs.adding || self.objs.tool.is_some()) && key == textedit::KEY_ESC {
            self.objs.adding = false;
            self.objs.tool = None;
            return true;
        }
        if !mods.cmd
            && !mods.alt
            && !mods.ctrl
            && on_graph
            && self.is_idle_for_keys()
            && let Some(tool) = Tool::of_key(text)
        {
            self.draw_tool(tool);
            return true;
        }
        if text == "t"
            && !mods.cmd
            && !mods.alt
            && !mods.ctrl
            && on_graph
            && self.is_idle_for_keys()
        {
            self.begin_add_text();
            return true;
        }
        match self.sel.clone() {
            Selection::Object {
                graph,
                layer,
                which,
            } => match key {
                textedit::KEY_BACKSPACE | textedit::KEY_DELETE => {
                    self.delete_object(graph, layer, which);
                    true
                }
                textedit::KEY_RETURN | textedit::KEY_ENTER
                    if matches!(which, Which::Text(_) | Which::Legend) =>
                {
                    if let Some(pane) = self.pane_of(graph) {
                        self.begin_obj_edit(pane, graph, layer, which);
                    }
                    true
                }
                _ if (text == "+" || text == "=") && !mods.cmd => {
                    self.resize_object(graph, layer, which, 1.0);
                    true
                }
                _ if text == "-" && !mods.cmd => {
                    self.resize_object(graph, layer, which, -1.0);
                    true
                }
                _ => false,
            },
            Selection::Plot { .. }
                if matches!(key, textedit::KEY_BACKSPACE | textedit::KEY_DELETE) && !mods.cmd =>
            {
                self.style_hide();
                true
            }
            _ => false,
        }
    }

    fn pane_of(&mut self, row: usize) -> Option<PaneId> {
        self.pane_views()
            .iter()
            .find(|v| v.tab == Some(row))
            .map(|v| v.id)
    }

    fn obj_edit_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let Some(e) = self.objs.edit.as_mut() else {
            return false;
        };
        if mods.cmd && key == crate::view::KEY_Z {
            e.edit.revert();
            return true;
        }
        if mods.cmd && (key == KEY_B || key == KEY_I) {
            let esc = if key == KEY_B { "\\b" } else { "\\i" };
            let chosen = e
                .edit
                .selection()
                .and_then(|(a, b)| e.edit.text.get(a..b))
                .unwrap_or("")
                .to_string();
            e.edit.insert(&format!("{esc}({chosen})"));
            return true;
        }
        if mods.shift && (key == textedit::KEY_RETURN || key == textedit::KEY_ENTER) {
            e.edit.insert(BREAK);
            return true;
        }
        match e.edit.key(text, key, mods.shift, mods.cmd) {
            Outcome::Edited => true,
            Outcome::Ignored => false,
            Outcome::Commit | Outcome::Next { .. } => {
                self.commit_obj_edit();
                true
            }
            Outcome::Cancel => {
                self.cancel_obj_edit();
                true
            }
        }
    }

    /// No other field or sheet is being typed into, so a plain letter is a command.
    /// The T key and Graph > Add Text: the next click on the page puts a text there.
    pub fn begin_add_text(&mut self) {
        self.objs.tool = None;
        self.objs.adding = true;
    }

    pub(crate) fn is_idle_for_keys(&self) -> bool {
        self.cell_edit.is_none() && self.editing.is_none() && self.field().is_none()
    }

    /// Deletes the selected object and those selected with it. A layer is not deleted.
    pub fn delete_object(&mut self, row: usize, layer: usize, which: Which) {
        let Some(before) = self.layer_objects(row, layer) else {
            return;
        };
        let mut after = before.clone();
        let mut all = vec![which];
        all.extend(self.also_selected());
        // From the highest place down, so the places of the others stay.
        all.sort_by_key(|w| match w {
            Which::Text(i) | Which::Shape(i) => std::cmp::Reverse(*i),
            _ => std::cmp::Reverse(0),
        });
        for w in all {
            match w {
                Which::Legend => after.legend = None,
                Which::Text(i) if i < after.texts.len() => {
                    after.texts.remove(i);
                }
                Which::Shape(i) if i < after.shapes.len() => {
                    after.shapes.remove(i);
                }
                _ => {}
            }
        }
        if which == Which::Frame {
            self.flash = Some("Layers are not added or deleted yet".into());
            return;
        }
        let what = match which {
            Which::Legend => "Delete legend",
            Which::Text(_) => "Delete text",
            _ => "Delete object",
        };
        if self.objects_commit(row, layer, before, after, what) {
            self.sel = Selection::None;
        }
    }

    pub fn resize_object(&mut self, row: usize, layer: usize, which: Which, by: f64) {
        let Some(before) = self.layer_objects(row, layer) else {
            return;
        };
        let mut after = before.clone();
        let Some(t) = after.label_mut(which) else {
            return;
        };
        let now = if t.size > 0.0 { t.size } else { NEW_SIZE };
        t.size = (now + by).clamp(4.0, 72.0);
        let what = match which {
            Which::Legend => "Legend size",
            _ => "Text size",
        };
        self.objects_commit(row, layer, before, after, what);
    }

    /// A legend that lists every plot of the layer, one `\l(n) %(n)` line each.
    pub fn regenerate_legend(&mut self, row: usize, layer: usize) {
        let Some(before) = self.layer_objects(row, layer) else {
            return;
        };
        let n = match self.window(row) {
            Some(Window::Graph(g)) => g.layers.get(layer).map_or(0, |l| l.plots.len()),
            _ => 0,
        };
        let text: Vec<String> = (1..=n).map(|i| format!("\\l({i}) %({i})")).collect();
        let mut after = before.clone();
        match &mut after.legend {
            Some(t) => t.text = text.join("\n"),
            None => {
                after.legend = Some(TextLabel {
                    text: text.join("\n"),
                    x: 0.6,
                    y: 0.1,
                    ..TextLabel::default()
                })
            }
        }
        self.objects_commit(row, layer, before, after, "Regenerate legend");
    }

    /// The inspector of a selected text or legend: what it says, its size, and what can be done.
    pub fn inspect_object(
        &self,
        p: &mut crate::paint::Painter<'_>,
        ins: Rect,
        row: usize,
        layer: usize,
        which: Which,
    ) {
        self.objs.buttons.borrow_mut().clear();
        let th = p.th;
        let Some(o) = self.layer_objects(row, layer) else {
            return;
        };
        let x = ins.x + layout::INSPECTOR_PAD;
        let w = ins.width - 2.0 * layout::INSPECTOR_PAD;
        let mut y = ins.y + layout::INSPECTOR_PAD;
        let more = self.also_selected().len();
        let shown = match which {
            Which::Legend => "Legend".to_string(),
            Which::Text(i) => format!("Text {}", i + 1),
            Which::Shape(i) => {
                let Some(s) = o.shapes.get(i) else { return };
                let name = match s.kind {
                    ShapeKind::Line if s.begin == s.end && s.end == Default::default() => "Line",
                    ShapeKind::Line => "Arrow",
                    ShapeKind::Rectangle => "Rectangle",
                    ShapeKind::Ellipse => "Ellipse",
                    ShapeKind::Polygon => "Area",
                };
                format!("{name} {}", i + 1)
            }
            Which::Frame => format!("Layer {}", layer + 1),
        };
        let shown = if more > 0 {
            format!("{shown} and {more} more")
        } else {
            shown
        };
        crate::draw::heading(p, x, &mut y, "Object", &shown);
        if let Some(t) = o.label(which) {
            let one_line: String = field_text(&t.text).chars().take(60).collect();
            crate::draw::kv(p, x, &mut y, w, "Text", &one_line);
            let size = if t.size > 0.0 { t.size } else { NEW_SIZE };
            crate::draw::kv(p, x, &mut y, w, "Size", &format!("{size:.0} pt"));
            y += 6.0;
            let row_of = |p: &mut crate::paint::Painter<'_>, y: &mut f64, items: &[(&str, Btn)]| {
                let n = items.len() as f64;
                let bw = (w - 6.0 * (n - 1.0)) / n;
                for (k, (label, b)) in items.iter().enumerate() {
                    let r = Rect {
                        x: x + k as f64 * (bw + 6.0),
                        y: *y,
                        width: bw,
                        height: 26.0,
                    };
                    p.round(r, 5.0, Some(th.field), Some(th.line));
                    p.text(
                        r.x + r.width / 2.0,
                        r.y + 17.0,
                        label,
                        12.0,
                        false,
                        th.text,
                        exodus_scene::HAlign::Center,
                    );
                    self.objs.buttons.borrow_mut().push((r, *b));
                }
                *y += 32.0;
            };
            row_of(
                p,
                &mut y,
                &[("Smaller", Btn::Smaller), ("Larger", Btn::Larger)],
            );
            row_of(p, &mut y, &[("Edit", Btn::Edit), ("Delete", Btn::Delete)]);
            if which == Which::Legend {
                row_of(p, &mut y, &[("Regenerate from plots", Btn::Regenerate)]);
            }
        }
        self.finish_controls(p, ins, row, layer, which, y);
    }

    /// A click on a button of the object inspector.
    pub fn press_object_panel(&mut self, pos: Point) -> bool {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel.clone()
        else {
            return false;
        };
        let hit = self
            .objs
            .buttons
            .borrow()
            .iter()
            .find(|(r, _)| layout::contains(*r, pos))
            .map(|(_, b)| *b);
        let Some(b) = hit else { return false };
        self.object_button(graph, layer, which, b);
        true
    }

    pub fn object_button(&mut self, graph: usize, layer: usize, which: Which, b: Btn) {
        match b {
            Btn::Smaller => self.resize_object(graph, layer, which, -1.0),
            Btn::Larger => self.resize_object(graph, layer, which, 1.0),
            Btn::Delete => self.delete_object(graph, layer, which),
            Btn::Regenerate => self.regenerate_legend(graph, layer),
            Btn::Set(c) => self.finish_control(c),
            Btn::Edit => {
                if let Some(pane) = self.pane_of(graph) {
                    self.begin_obj_edit(pane, graph, layer, which);
                }
            }
        }
    }

    /// The page decoration of a selected object: a ring round its box.
    pub fn draw_object_selection(
        &self,
        p: &mut crate::paint::Painter<'_>,
        pl: &figure::Placement,
        row: usize,
        accent: exodus_scene::Color,
    ) {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel
        else {
            self.draw_shape_selection(p, pl, row, accent);
            return;
        };
        if graph != row || !matches!(which, Which::Text(_) | Which::Legend) {
            self.draw_shape_selection(p, pl, row, accent);
            return;
        }
        let Some(b) = self.object_box(row, layer, which) else {
            return;
        };
        let a = pl.to_screen(Point { x: b.x, y: b.y });
        let z = pl.scale;
        let r = Rect {
            x: a.x - 3.0,
            y: a.y - 3.0,
            width: b.width * z + 6.0,
            height: b.height * z + 6.0,
        };
        p.round(r, 2.0, None, Some(accent));
        for w in self.also_selected() {
            if let Some(b) = self.object_box(row, layer, w) {
                let a = pl.to_screen(Point { x: b.x, y: b.y });
                let r = Rect {
                    x: a.x - 3.0,
                    y: a.y - 3.0,
                    width: b.width * z + 6.0,
                    height: b.height * z + 6.0,
                };
                p.round(r, 2.0, None, Some(accent));
            }
        }
        self.draw_shape_selection(p, pl, row, accent);
    }
}

/// `text` with the lines that name plot `gone` (from 1) left out and the plot numbers after it
/// moved down by one: what a legend or text says after that plot left the layer. `None` when
/// the text names no plot.
pub fn without_plot(text: &str, gone: usize) -> Option<String> {
    if !(text.contains("\\l(") || text.contains("\\L(") || text.contains("%(")) {
        return None;
    }
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        let mut kept = String::new();
        let mut drop = false;
        let mut rest = line;
        while let Some(at) = ["\\l(", "\\L(", "%("]
            .iter()
            .filter_map(|m| rest.find(m).map(|i| (i, m.len())))
            .min()
        {
            let (i, mlen) = at;
            let (head, tail) = rest.split_at(i + mlen);
            kept.push_str(head);
            let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
            let after = &tail[digits.len()..];
            match digits.parse::<usize>() {
                Ok(n) if after.starts_with(')') => {
                    if n == gone {
                        drop = true;
                    }
                    kept.push_str(&(if n > gone { n - 1 } else { n }).to_string());
                }
                _ => kept.push_str(&digits),
            }
            rest = after;
        }
        kept.push_str(rest);
        if !drop {
            out.push_str(&kept);
        }
    }
    Some(out)
}

impl Objects {
    /// These texts and legend after plot `gone` (from 0) left the layer.
    pub fn without_plot(&self, gone: usize) -> Objects {
        let fix = |t: &TextLabel| {
            let mut t = t.clone();
            if let Some(s) = without_plot(&t.text, gone + 1) {
                t.text = s;
            }
            t
        };
        Objects {
            texts: self.texts.iter().map(fix).collect(),
            legend: self.legend.as_ref().map(fix),
            ..self.clone()
        }
    }
}

// -- Save -----------------------------------------------------------------------------------

/// The file stores a place in whole page units and a size in whole steps of the layer's
/// factor, so a place or size read back differs from the one written by up to that much.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.006
}

fn same_size(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.75
}

fn same_place(a: &TextLabel, b: &TextLabel) -> bool {
    near(a.x, b.x) && near(a.y, b.y)
}

/// What [`TextOp::Add`] gives a new text before its box and angle are set.
fn added_as(t: &TextLabel) -> TextLabel {
    TextLabel {
        rotation: 0.0,
        frame: None,
        ..t.clone()
    }
}

/// The colour, box and angle steps of one text (`None`: the legend).
fn look_steps(g: &Graph, li: usize, at: Option<usize>, o: &TextLabel, n: &TextLabel) -> Vec<Step> {
    use crate::figsave::{FigureOp, step};
    let mut out = Vec::new();
    if o.color != n.color {
        out.push(step(g, li, FigureOp::TextColor(at, n.color)));
    }
    if o.font != n.font {
        out.push(step(g, li, FigureOp::TextFont(at, n.font)));
    }
    if o.frame != n.frame
        && let Some(f) = n.frame
        && (o.frame.is_some() || f.fill.is_some() || f.border.is_some())
    {
        out.push(step(g, li, FigureOp::TextBox(at, f)));
    }
    if o.rotation != n.rotation {
        out.push(step(g, li, FigureOp::TextTurn(at, n.x, n.y, n.rotation)));
    }
    out
}

/// The steps that take the file's texts and legend of layer `li` to the window's.
pub fn text_steps(g: &Graph, li: usize, old: &Layer, new: &Layer) -> Vec<Step> {
    let step = |op| Step::Text {
        graph: g.name.clone(),
        graph_id: g.id,
        layer: li,
        op,
    };
    let by_hand = touched(g.id, li);
    let mut out = if by_hand {
        label_steps(g, li, &step, old, new)
    } else {
        Vec::new()
    };
    match (&old.legend, &new.legend) {
        (Some(_), None) => out.push(step(TextOp::DeleteLegend)),
        (None, Some(n)) => out.push(step(TextOp::AddLegend(n.clone()))),
        (Some(o), Some(n)) => {
            // A fit's line follows the text without the blanks at its end; a fit taken back
            // brings them again, and they are no edit.
            let blanks_only = o.text.trim_end() == n.text.trim_end();
            if o.text != n.text && (by_hand || !blanks_only) {
                out.push(step(TextOp::LegendText(n.text.clone())));
            }
            if !same_place(o, n) && o.rotation == n.rotation {
                out.push(step(TextOp::LegendMove(n.x, n.y)));
            }
            if !same_size(o.size, n.size) {
                out.push(step(TextOp::LegendSize(n.size)));
            }
            out.extend(look_steps(g, li, None, o, n));
        }
        (None, None) => {}
    }
    out
}

/// The steps for the free texts of a layer.
fn label_steps(
    g: &Graph,
    li: usize,
    step: &dyn Fn(TextOp) -> Step,
    old: &Layer,
    new: &Layer,
) -> Vec<Step> {
    let mut deletes = Vec::new();
    let mut changes = Vec::new();
    let mut adds = Vec::new();
    // Pair each file text with the next window text it still is (same words or same place);
    // a file text nothing pairs with was deleted, a window text left over was added.
    // As many texts as the file has: each is the one at its place (an edit, a move, a resize).
    let same_count = old.texts.len() == new.texts.len();
    let mut j = 0;
    let mut pairs = Vec::new();
    for (i, o) in old.texts.iter().enumerate() {
        match new.texts.get(j) {
            Some(n) if same_count || n.text == o.text || same_place(n, o) => {
                pairs.push((i, j));
                j += 1;
            }
            _ => deletes.push(i),
        }
    }
    for n in new.texts.iter().skip(j) {
        adds.push(step(TextOp::Add(TextLabel {
            rotation: 0.0,
            ..n.clone()
        })));
    }
    // Deletions highest first, so each place is the file's own; the changes then count the
    // texts that stay.
    let mut out: Vec<Step> = deletes
        .iter()
        .rev()
        .map(|&i| step(TextOp::Delete(i)))
        .collect();
    for (k, &(i, jj)) in pairs.iter().enumerate() {
        let (o, n) = (&old.texts[i], &new.texts[jj]);
        if o.text != n.text {
            changes.push(step(TextOp::Text(k, n.text.clone())));
        }
        if !same_place(o, n) && o.rotation == n.rotation {
            changes.push(step(TextOp::Move(k, n.x, n.y)));
        }
        if !same_size(o.size, n.size) {
            changes.push(step(TextOp::Size(k, n.size)));
        }
        changes.extend(look_steps(g, li, Some(k), o, n));
    }
    // A new text is added upright and plain; its box and angle follow.
    let kept = pairs.len();
    for (k, n) in new.texts.iter().skip(j).enumerate() {
        adds.extend(look_steps(g, li, Some(kept + k), &added_as(n), n));
    }
    out.extend(changes);
    out.extend(adds);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(text: &str, x: f64) -> TextLabel {
        TextLabel {
            text: text.into(),
            x,
            y: 0.5,
            size: 12.0,
            ..TextLabel::default()
        }
    }

    fn layer(texts: Vec<TextLabel>, legend: Option<TextLabel>) -> Layer {
        Layer {
            texts,
            legend,
            ..Layer::default()
        }
    }

    /// A fit adds its line without the person touching the legend: it is written all the same.
    /// Point labels, which follow the cells, are not.
    #[test]
    fn a_legend_changed_by_a_fit_is_written() {
        let old = layer(vec![t("label", 0.1)], Some(t("\\l(1) %(1)", 0.6)));
        let new = layer(
            vec![t("label 2", 0.1)],
            Some(t("\\l(1) %(1)\n\\l(2) %(2)", 0.6)),
        );
        let steps = text_steps(&Graph::default(), 0, &old, &new);
        assert!(
            matches!(
                steps.as_slice(),
                [Step::Text { op: TextOp::LegendText(l), .. }] if l.ends_with("\\l(2) %(2)")
            ),
            "{} steps",
            steps.len()
        );
    }

    fn ops(old: &Layer, new: &Layer) -> Vec<TextOp> {
        mark_touched(Graph::default().id, 0);
        text_steps(&Graph::default(), 0, old, new)
            .into_iter()
            .filter_map(|s| match s {
                Step::Text { op, .. } => Some(op),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn nothing_changed_nothing_written() {
        let l = layer(vec![t("a", 0.1), t("b", 0.2)], Some(t("L", 0.6)));
        assert!(ops(&l, &l.clone()).is_empty());
    }

    #[test]
    fn an_added_text_is_one_add_and_a_deleted_one_one_delete() {
        let old = layer(vec![t("a", 0.1), t("b", 0.2)], None);
        let added = layer(vec![t("a", 0.1), t("b", 0.2), t("c", 0.3)], None);
        assert_eq!(ops(&old, &added), vec![TextOp::Add(t("c", 0.3))]);
        let deleted = layer(vec![t("b", 0.2)], None);
        assert_eq!(ops(&old, &deleted), vec![TextOp::Delete(0)]);
    }

    #[test]
    fn a_moved_resized_and_edited_text_are_changes_in_place() {
        let old = layer(vec![t("a", 0.1), t("b", 0.2)], Some(t("L", 0.6)));
        let mut new = old.clone();
        new.texts[1].x = 0.4;
        new.texts[1].size = 14.0;
        new.texts[1].text = "bb".into();
        new.legend.as_mut().expect("legend").x = 0.7;
        assert_eq!(
            ops(&old, &new),
            vec![
                TextOp::Text(1, "bb".into()),
                TextOp::Move(1, 0.4, 0.5),
                TextOp::Size(1, 14.0),
                TextOp::LegendMove(0.7, 0.5),
            ]
        );
    }

    #[test]
    fn the_legend_is_added_and_deleted() {
        let old = layer(vec![], Some(t("L", 0.6)));
        let new = layer(vec![], None);
        assert_eq!(ops(&old, &new), vec![TextOp::DeleteLegend]);
        assert_eq!(ops(&new, &old), vec![TextOp::AddLegend(t("L", 0.6))]);
    }

    #[test]
    fn a_plot_that_leaves_takes_its_legend_line_and_renumbers_the_rest() {
        let l = "\\l(1) desorption\r\n\\l(2) adsorption\r\n\\l(3) %(3)";
        assert_eq!(
            without_plot(l, 1).as_deref(),
            Some("\\l(1) adsorption\r\n\\l(2) %(2)")
        );
        assert_eq!(
            without_plot(l, 3).as_deref(),
            Some("\\l(1) desorption\r\n\\l(2) adsorption\r\n")
        );
        assert_eq!(without_plot("Peak", 1), None);
    }

    #[test]
    fn a_line_break_shows_as_a_pilcrow() {
        assert_eq!(field_text("a\r\nb\nc"), "a\u{b6}b\u{b6}c");
    }
}
