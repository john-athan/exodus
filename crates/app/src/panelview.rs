//! The window's side of figures with several layers (`panels.rs`): a second Y axis, an inset,
//! removing a layer, and the sheet that makes one figure of panels from columns or graphs.

use crate::layout;
use crate::paint::Painter;
use crate::panels::{self, Arrange, Cell, PageWidth, WIDTHS};
use crate::platform::{Cursor, Event, MouseButton, Redraw};
use crate::plotstyle::{Figure, PlotEdit};
use crate::selection::Selection;
use crate::view::Viewer;
use exodus_model::{Graph, Window, WindowId};
use exodus_plot::{ProjectData, layout_with_warnings};
use exodus_scene::{HAlign, Rect, Scene};

/// The sheet that makes a figure of panels: its cells, the choices and the preview.
pub struct FigureStrip {
    cells: Vec<Cell>,
    pub how: Arrange,
    /// What the figure is made of, for the heading.
    from: String,
    pub graph: Graph,
    scene: Result<Scene, String>,
    hover: Option<Pick>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Columns(usize),
    Gap(u8),
    Shared,
    Letters,
    KeepText,
    Width(usize),
    Create,
    Cancel,
}

pub struct FigureRects {
    panel: Rect,
    preview: Rect,
    /// Each control with its label.
    pub picks: Vec<(Pick, Rect, String)>,
    captions: Vec<(f64, f64, &'static str)>,
}

const GAPS: [&str; 4] = ["None", "Small", "Medium", "Large"];

impl Viewer {
    /// Puts the layers and page of `after` on the graph at `row`: one undoable step.
    pub(crate) fn figure_commit(&mut self, row: usize, after: Graph, label: &str) -> bool {
        let Some(Window::Graph(g)) = self.window(row) else {
            return false;
        };
        let (before, after) = (Figure::of(g), Figure::of(&after));
        if before == after {
            return false;
        }
        // What is selected or chosen names layers and plots by their places.
        self.sel = Selection::None;
        self.style.group = None;
        self.style_commit(
            row,
            0,
            vec![PlotEdit::Whole {
                before: Box::new(before),
                after: Box::new(after),
            }],
            label,
            None,
        )
    }

    fn graph_at(&self, row: usize) -> Option<&Graph> {
        match self.window(row) {
            Some(Window::Graph(g)) => Some(g),
            _ => None,
        }
    }

    /// Moves a plot to the second Y axis, or back when it is on it.
    pub(crate) fn second_y_toggle(&mut self, row: usize, layer: usize, plot: usize) {
        let Some(g) = self.graph_at(row) else {
            return;
        };
        let back = panels::is_second_y(g, layer);
        let made = if back {
            panels::first_y(&self.project, g, layer, plot)
        } else {
            panels::second_y(&self.project, g, layer, plot, &self.metrics)
        };
        let Some(was) = g.layers.get(layer).and_then(|l| l.plots.get(plot)).cloned() else {
            return;
        };
        match made {
            Ok(after) => {
                let at = after
                    .layers
                    .iter()
                    .enumerate()
                    .find_map(|(l, x)| Some((l, x.plots.iter().position(|p| *p == was)?)));
                let label = if back {
                    "Move plot to the first Y axis"
                } else {
                    "Plot on a second Y axis"
                };
                if self.figure_commit(row, after, label)
                    && let Some((layer, plot)) = at
                {
                    self.sel = Selection::Plot {
                        graph: row,
                        layer,
                        plot,
                    };
                }
            }
            Err(e) => self.flash = Some(format!("Second Y axis: {e}")),
        }
    }

    pub(crate) fn add_inset(&mut self, row: usize, layer: usize) {
        let Some(g) = self.graph_at(row) else {
            return;
        };
        // Points chosen by dragging over the graph set what the inset shows.
        let range = match &self.sel {
            Selection::Rows { book, sheet, rows } => g
                .layers
                .get(layer)
                .and_then(|l| panels::range_of_rows(&self.project, l, *book, sheet, rows)),
            _ => None,
        };
        match panels::inset(&self.project, g, layer, range) {
            Ok(after) => {
                self.figure_commit(row, after, "Add inset");
            }
            Err(e) => self.flash = Some(format!("Inset: {e}")),
        }
    }

    /// Why layer `layer` of the graph at `row` cannot be deleted: a graph keeps a layer, and a
    /// layer the file holds goes only when the writer can take it out of the file.
    pub(crate) fn delete_layer_refusal(&self, row: usize, layer: usize) -> Option<String> {
        let g = self.graph_at(row)?;
        if g.layout.is_some() || g.layers.len() < 2 {
            return Some("A graph keeps at least one layer.".into());
        }
        if !self.newgraph.created.contains(&g.name) && layer + 1 != g.layers.len() {
            return Some(
                "Only the last layer of a graph in the file can be removed from it.".into(),
            );
        }
        None
    }

    pub(crate) fn delete_layer(&mut self, row: usize, layer: usize) {
        if let Some(why) = self.delete_layer_refusal(row, layer) {
            self.flash = Some(why);
            return;
        }
        let Some(g) = self.graph_at(row) else {
            return;
        };
        match panels::delete_layer(g, layer) {
            Ok(after) => {
                self.figure_commit(row, after, "Delete layer");
            }
            Err(e) => self.flash = Some(format!("Delete layer: {e}")),
        }
    }

    // -- several graphs into one figure ----------------------------------------------------

    /// Chooses the graph at tree row `row` for "Combine into One Figure", or lets it go.
    pub(crate) fn mark_graph(&mut self, row: usize) {
        let id = self.window_id(row);
        match self.newgraph.marked.iter().position(|&m| m == id) {
            Some(i) => {
                self.newgraph.marked.remove(i);
            }
            None => self.newgraph.marked.push(id),
        }
        let n = self.newgraph.marked.len();
        self.flash = Some(if n < 2 {
            format!(
                "{} chosen. Right-click another and choose Combine with Chosen.",
                crate::draw::plural(n, "graph", "graphs")
            )
        } else {
            format!("{n} graphs chosen. Right-click one and choose Combine into One Figure.")
        });
    }

    /// The marked graphs, in the order they were chosen.
    fn marked_graphs(&self) -> Vec<&Graph> {
        let all = self.project.root.all_windows();
        self.newgraph
            .marked
            .iter()
            .filter_map(|&id: &WindowId| {
                all.iter().find_map(|w| match w {
                    Window::Graph(g) if g.id == id => Some(g),
                    _ => None,
                })
            })
            .collect()
    }

    /// Why the marked graphs cannot be combined, or `None`.
    pub(crate) fn combine_refusal(&self) -> Option<String> {
        let g = self.marked_graphs();
        if g.len() < 2 {
            return Some("Choose two or more graphs in the sidebar first.".into());
        }
        g.iter()
            .find(|g| g.layout.is_some() || g.layers.iter().any(|l| l.space.is_some()))
            .map(|g| format!("{} cannot be a panel: it is a layout page or 3D.", g.name))
    }

    pub(crate) fn begin_combine(&mut self) {
        if let Some(why) = self.combine_refusal() {
            self.flash = Some(why);
            return;
        }
        let graphs = self.marked_graphs();
        let cells: Vec<Cell> = graphs.iter().flat_map(|g| panels::cells_of(g)).collect();
        let from = graphs
            .iter()
            .map(|g| g.name.clone())
            .collect::<Vec<_>>()
            .join(", ");
        let how = Arrange {
            columns: 2,
            shared_x: false,
            ..Arrange::default()
        };
        self.begin_figure(cells, how, from);
    }

    pub(crate) fn begin_figure(&mut self, cells: Vec<Cell>, how: Arrange, from: String) {
        self.context_menu = None;
        self.newgraph.strip = None;
        self.newgraph.figure = Some(FigureStrip {
            cells,
            how,
            from,
            graph: Graph::default(),
            scene: Err(String::new()),
            hover: None,
        });
        self.figure_relayout();
    }

    fn figure_relayout(&mut self) {
        let name = crate::newgraph::unique_name(&self.project);
        let id = self.project.next_window_id();
        let Some(s) = self.newgraph.figure.as_mut() else {
            return;
        };
        let mut graph = panels::arrange(&self.project, &s.cells, &s.how, &name, &self.metrics);
        graph.id = id;
        let data = ProjectData::from_project(&self.project);
        s.scene = layout_with_warnings(&graph, &data, &self.metrics)
            .map(|l| l.scene)
            .map_err(|e| e.to_string());
        s.graph = graph;
    }

    pub(crate) fn figure_rects(&self) -> Option<FigureRects> {
        let s = self.newgraph.figure.as_ref()?;
        let w = (self.size.width - 24.).clamp(420., 848.);
        let h = (self.size.height - 24.).clamp(320., 718.);
        let panel = Rect {
            x: (self.size.width - w) / 2.,
            y: (self.size.height - h) / 2.,
            width: w,
            height: h,
        };
        let left = panel.x + 20.;
        let mut picks = Vec::new();
        let mut captions = Vec::new();
        let mut row = |y: f64, x: f64, name: &'static str, items: Vec<(Pick, String)>| {
            captions.push((x, y + 13., name));
            let mut at = x + 62.;
            for (p, label) in items {
                let width = (label.len() as f64 * 7. + 18.).max(34.);
                picks.push((
                    p,
                    Rect {
                        x: at,
                        y,
                        width,
                        height: 26.,
                    },
                    label,
                ));
                at += width + 4.;
            }
        };
        let n = s.cells.len().min(4);
        let top = panel.y + 56.;
        row(
            top,
            left,
            "Columns",
            (1..=n).map(|c| (Pick::Columns(c), c.to_string())).collect(),
        );
        row(
            top + 32.,
            left,
            "Gap",
            (0..4)
                .map(|g| (Pick::Gap(g), GAPS[usize::from(g)].to_string()))
                .collect(),
        );
        row(
            top + 64.,
            left,
            "Width",
            WIDTHS
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    let label = match w {
                        PageWidth::Origin => "Origin page".to_string(),
                        PageWidth::Mm(mm) => format!("{mm} mm"),
                    };
                    (Pick::Width(i), label)
                })
                .collect(),
        );
        row(
            top + 96.,
            left,
            "Show",
            vec![
                (Pick::Shared, "Shared X".to_string()),
                (Pick::Letters, "Letters (a), (b)".to_string()),
                (Pick::KeepText, "Keep text size".to_string()),
            ],
        );
        let preview = Rect {
            x: left,
            y: top + 134.,
            width: w - 40.,
            height: h - 134. - 56. - 56.,
        };
        let by = panel.y + panel.height - 46.;
        let create = Rect {
            x: panel.x + w - 20. - 130.,
            y: by,
            width: 130.,
            height: 32.,
        };
        picks.push((Pick::Create, create, "Create".into()));
        picks.push((
            Pick::Cancel,
            Rect {
                x: create.x - 86.,
                width: 78.,
                ..create
            },
            "Cancel".into(),
        ));
        Some(FigureRects {
            panel,
            preview,
            picks,
            captions,
        })
    }

    fn figure_pick(&mut self, p: Pick) {
        let Some(s) = self.newgraph.figure.as_mut() else {
            return;
        };
        match p {
            Pick::Columns(n) => s.how.columns = n,
            Pick::Gap(g) => s.how.gap = g,
            Pick::Shared => s.how.shared_x = !s.how.shared_x,
            Pick::Letters => s.how.letters = !s.how.letters,
            Pick::KeepText => s.how.keep_text = !s.how.keep_text,
            Pick::Width(i) => s.how.width = WIDTHS[i],
            Pick::Cancel => {
                self.newgraph.figure = None;
                self.flash = Some("Figure cancelled".into());
                return;
            }
            Pick::Create => {
                self.create_figure();
                return;
            }
        }
        self.figure_relayout();
    }

    fn create_figure(&mut self) {
        let Some(s) = self.newgraph.figure.take() else {
            return;
        };
        if s.scene.is_err() {
            self.newgraph.figure = Some(s);
            return;
        }
        self.newgraph.marked.clear();
        let panels = crate::draw::plural(s.cells.len(), "panel", "panels");
        self.add_new_graph(s.graph, &format!("{panels} from {}", s.from));
    }

    /// While the sheet is open it takes every event a person makes.
    pub(crate) fn figure_event(&mut self, event: &Event) -> Option<Redraw> {
        self.newgraph.figure.as_ref()?;
        match event {
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let r = self.figure_rects()?;
                if let Some(p) = r.picks.iter().find(|p| layout::contains(p.1, *pos)) {
                    self.figure_pick(p.0);
                } else if !layout::contains(r.panel, *pos) {
                    self.figure_pick(Pick::Cancel);
                }
            }
            Event::MouseMove { pos, .. } => {
                let r = self.figure_rects()?;
                let hit = r
                    .picks
                    .iter()
                    .find(|p| layout::contains(p.1, *pos))
                    .map(|p| p.0);
                self.cursor = if hit.is_some() {
                    Cursor::PointingHand
                } else {
                    Cursor::Arrow
                };
                self.newgraph.figure.as_mut()?.hover = hit;
            }
            Event::KeyDown { key, .. } => match *key {
                crate::textedit::KEY_ESC => self.figure_pick(Pick::Cancel),
                crate::textedit::KEY_RETURN | crate::textedit::KEY_ENTER => {
                    self.figure_pick(Pick::Create)
                }
                _ => {}
            },
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => return None,
            _ => return Some(Redraw::No),
        }
        Some(Redraw::Yes)
    }

    /// What the control of the figure sheet under `pos` does.
    pub(crate) fn figure_tip(&self, pos: exodus_scene::Point) -> Option<String> {
        let s = self.newgraph.figure.as_ref()?;
        let r = self.figure_rects()?;
        let pick = r.picks.iter().find(|p| layout::contains(p.1, pos))?.0;
        Some(match pick {
            Pick::Columns(n) => {
                format!("{} side by side", crate::draw::plural(n, "panel", "panels"))
            }
            Pick::Gap(_) => "Room left between the panels, besides what their texts take".into(),
            Pick::Width(0) => "The page as wide as Origin's".into(),
            Pick::Width(_) => "A journal's column width, with text of 8 to 10 pt".into(),
            Pick::Shared => "One X range for all panels, labelled under the lowest one".into(),
            Pick::Letters => "A letter in the corner of each panel".into(),
            Pick::KeepText => {
                let small = s
                    .scene
                    .as_ref()
                    .ok()
                    .and_then(|x| crate::figfit::smallest_text(&x.items));
                let now =
                    small.map_or(String::new(), |v| format!(". Smallest text now: {v:.1} pt"));
                format!(
                    "On: text, symbols and lines keep their size. Off: they shrink with their panel{now}"
                )
            }
            Pick::Create => "Make the figure as a new graph (Return)".into(),
            Pick::Cancel => "Close without making it (Esc)".into(),
        })
    }

    pub(crate) fn draw_figure_strip(&self, p: &mut Painter<'_>) {
        let (Some(s), Some(r)) = (self.newgraph.figure.as_ref(), self.figure_rects()) else {
            return;
        };
        let th = p.th;
        self.modal(p, r.panel, 23.);
        let x = r.preview.x;
        p.text(
            x,
            r.panel.y + 34.,
            "Figure of Panels",
            20.,
            true,
            th.text,
            HAlign::Left,
        );
        let label = p.text_width("Figure of Panels", 20., true) + 18.;
        crate::inspector::short(
            p,
            Rect {
                x: x + label,
                y: r.panel.y + 4.,
                width: r.preview.width - label,
                height: 60.,
            },
            &s.from,
            13.,
            false,
            th.muted,
            HAlign::Left,
        );
        for &(cx, cy, name) in &r.captions {
            p.text(cx, cy, name, 12., false, th.muted, HAlign::Left);
        }
        for (pick, b, label) in &r.picks {
            let on = match *pick {
                Pick::Columns(n) => s.how.columns == n,
                Pick::Gap(g) => s.how.gap == g,
                Pick::Shared => s.how.shared_x,
                Pick::Letters => s.how.letters,
                Pick::KeepText => s.how.keep_text,
                Pick::Width(i) => s.how.width == WIDTHS[i],
                Pick::Create => false,
                Pick::Cancel => false,
            };
            // Create is the button of the New Graph strip.
            let ink = if *pick == Pick::Create && s.scene.is_ok() {
                p.primary(*b, s.hover == Some(*pick));
                th.on_accent
            } else {
                let fill = if on {
                    th.selected
                } else if s.hover == Some(*pick) {
                    th.inset
                } else {
                    th.field
                };
                p.round(*b, 7., Some(fill), Some(if on { th.link } else { th.line }));
                if on { th.link } else { th.text }
            };
            crate::inspector::short(p, *b, label, 12., on, ink, HAlign::Center);
        }
        p.round(r.preview, 14., Some(th.well), None);
        match &s.scene {
            Ok(scene) => {
                let page = crate::compare::fit(
                    scene.width,
                    scene.height,
                    crate::paint::inset(r.preview, 14.),
                );
                crate::compare::paper(p, scene, page)
            }
            Err(e) => p.text(
                r.preview.x + 16.,
                r.preview.y + 24.,
                &format!("The figure can't be drawn. {e}"),
                13.,
                false,
                th.warn,
                HAlign::Left,
            ),
        }
        p.text(
            x,
            r.preview.y + r.preview.height + 22.,
            "Creating it leaves the columns and graphs it is made of as they are.",
            12.,
            false,
            th.muted,
            HAlign::Left,
        );
    }
}
