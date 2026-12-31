//! The window's state and its input handling. Drawing is in `draw.rs`; geometry in
//! `layout.rs`, `split.rs` and `figure.rs`.

use crate::edit::{AxisId, Command, End, History};
use crate::figure::{self, FigureGeom, Hit, Placement, Zoom};
use crate::gridscroll::Target;
use crate::interact::{Editing, Refusal};
use crate::layout::{self, Chrome, Grid, PaneParts};
use crate::platform::{
    Action, App, Appearance, CoreTextMetrics, Cursor, Documents, Event, Frame, MenuState,
    Modifiers, MouseButton, Performed, Redraw, Request, ScrollPhase, Size, quit_after,
    run_documents,
};
use crate::rows::{self, Kind, Row};
use crate::selection::{Click, Selection};
use crate::split::{self, Divider, Edge, PaneId, Workspace};
use crate::table;
use crate::theme::{Mode, Theme};
use exodus_model::Axis;
use exodus_model::{Project, Severity, Window};
use exodus_plot::{DataSource, ProjectData};
use exodus_scene::{Point, Rect, Scene, TextMetrics};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// Columns whose headers are measured to size a grid's columns.
const HEAD_SCAN_COLS: usize = 200;
const KEY_W: u16 = 13;
pub const KEY_Z: u16 = 6;
const KEY_0: u16 = 29;
const KEY_I: u16 = 34;
const KEY_BACKSLASH: u16 = 42;
pub(crate) const KEY_ESC: u16 = 53;
const KEY_TAB: u16 = 48;
const KEY_LEFT: u16 = 123;
const KEY_RIGHT: u16 = 124;
const KEY_DOWN: u16 = 125;
const KEY_UP: u16 = 126;

static GRAPH_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The next layout's serial number.
pub(crate) fn next_serial() -> u64 {
    GRAPH_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A figure's items as placed in a pane at one scale and position: kept while nothing about
/// the layout or its place changed, so a still frame of a graph of a million points copies
/// them (one memory move) instead of scaling every point again.
pub struct PlacedFigure {
    pub key: (u64, u64, u64, u64),
    pub items: Vec<exodus_scene::Item>,
}

/// A laid-out graph, kept while the project is open.
pub struct GraphView {
    /// Unique for each layout, so a cache keyed by it never serves an older scene.
    pub serial: u64,
    pub scene: Option<Scene>,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    /// What the drawing says about the file, not about Exodus ([`Severity::Note`]).
    pub notes: Vec<String>,
    pub geom: FigureGeom,
    pub width: f64,
    pub height: f64,
    /// The worksheet its first plot comes from: tree row of the book, sheet index.
    pub linked: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragSrc {
    Tab { pane: PaneId, idx: usize },
    Tree { row: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    None,
    /// A window of the desk held by its title bar or (`grip`) an edge. `start` is where it was
    /// on screen, `frame` its frame, for Escape.
    Frame {
        pane: PaneId,
        grip: Option<crate::desk::Grip>,
        from: Point,
        start: Rect,
        frame: Rect,
        moved: bool,
    },
    Wipe {
        page: Rect,
        start: f64,
    },
    /// An anchor, peak or the threshold slider of the peak workspace.
    Curves(crate::peaksview::Held),
    /// The right edge of a worksheet column's header (`colwidth.rs`).
    ColumnEdge(crate::colwidth::Edge),
    /// A line or box being dragged on the picture of a matrix.
    Picture,
    /// A transparency slider (`transparency.rs`).
    Alpha {
        target: crate::transparency::Target,
        rail: Rect,
        value: u8,
    },
    LineWidth {
        row: usize,
        key: crate::trace::Key,
        rail: Rect,
        max: f64,
        value: f64,
    },
    /// Pressed on a tab or tree item; becomes a move past a few points. A tree item that is
    /// released without moving opens (`cmd`: as a new tab).
    Pending {
        src: DragSrc,
        from: Point,
        cmd: bool,
    },
    Moving {
        src: DragSrc,
        at: Point,
    },
    Divider(Divider),
    /// A press on a text or the legend of a page; the details are in `objs.drag`.
    Object {
        pane: PaneId,
        graph: usize,
    },
    /// An end handle of the selected axis, held. `start` is the axis when it was pressed
    /// (boxed: an axis is large, and a drag is moved around a lot).
    Handle {
        pane: PaneId,
        axis: AxisId,
        end: End,
        start: Box<Axis>,
    },
    /// The grid's scroll bar, held `grab` points below the top of its thumb.
    GridBar {
        grab: f64,
    },
    /// Option-drag over a figure: the rectangle becomes both axis ranges of its layer.
    Zoom {
        pane: PaneId,
        graph: usize,
        from: Point,
        at: Point,
    },
    /// A 3D graph held to turn it: where the press was and the angles then.
    Turn {
        graph: usize,
        at: Point,
        from: (f64, f64),
    },
    /// Over cells of a worksheet grid (or its headers): the selection spans to the pointer.
    Cells {
        key: GridKey,
        sheet: usize,
        shape: crate::gridsel::Shape,
    },
    /// Columns of a worksheet carried over the panes (a header drag that left its grid): a
    /// graph pane under the pointer takes them as plots.
    Columns {
        key: GridKey,
        sheet: usize,
        cols: Vec<usize>,
        at: Point,
    },
    /// Rubber band over a figure.
    Band {
        pane: PaneId,
        graph: usize,
        from: Point,
        at: Point,
        add: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Hover {
    #[default]
    None,
    Tree(usize),
    Warning(crate::projectreport::Item),
    Tool(crate::studio::Tool),
    PlotControl(crate::inspector::Control),
    Dock(crate::sourcedock::Target),
    Tab(PaneId, usize),
    /// A window of the desk, outside of what it shows.
    Desk(PaneId, crate::desk::Part),
    /// A minimized window; 0 is the chip that lists the rest.
    Chip(PaneId),
    Figure(PaneId, Hit),
    Row(PaneId, bool, usize),
    Badge(PaneId),
    Handle(PaneId, End),
    /// A number of a fit (card or report), and the box it sits in, for its tooltip.
    Fit(crate::fitview::FitHover, Rect),
    /// A statistic in the inspector, and the box it sits in: its tooltip has every digit.
    Stat(Rect, f64),
    /// A control of Describe or Compare, by its place among them (`analysisview.rs`).
    Analysis(usize),
    /// An item of the context menu, and of its open submenu.
    Menu(usize),
    MenuSub(usize),
    MenuBack,
}

/// Which grid of a pane: its body (a workbook tab) or the sheet linked under a graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GridKey {
    pub pane: PaneId,
    pub book: usize,
    pub linked: bool,
}

/// One pane as it is on screen this frame.
#[derive(Clone, Debug)]
pub struct PaneView {
    pub id: PaneId,
    pub rect: Rect,
    pub parts: PaneParts,
    /// Tree row of the window shown.
    pub tab: Option<usize>,
    pub tabs: Vec<(usize, Rect)>,
    pub focused: bool,
    /// The grid in the body or in the linked sheet: tree row of the book, sheet index.
    pub grid: Option<(GridKey, usize, Grid)>,
    /// The "X linked" toggle in the tab bar of a graph pane.
    pub badge: Option<Rect>,
    /// The tab lifted out of this strip by a drag: not drawn, the others close up.
    pub lifted: Option<usize>,
}

pub struct Viewer {
    pub studio: crate::studio::Studio,
    /// Names and notes being typed into the tree, and its order (`treeedit.rs`).
    pub tree: crate::treeedit::TreeState,
    pub file: String,
    pub project: Project,
    pub rows: Vec<Row>,
    pub reader_warnings: Vec<String>,
    /// What the reader says about the file itself ([`Severity::Note`]).
    pub reader_notes: Vec<String>,
    pub read_ms: f64,
    pub collapsed: BTreeSet<usize>,
    pub ws: Workspace,
    pub sel: Selection,
    /// The pane each new graph was split from (by graph name), so Undo and Redo of its
    /// creation return to exactly that pane.
    /// Placed items of the heavy figures on show (a graph with many points), by pane and graph.
    pub placed: HashMap<(PaneId, usize), PlacedFigure>,
    /// Points selected in the graph last drawn (layout serial, selection, count).
    pub point_count: std::cell::RefCell<Option<(u64, Selection, usize)>>,
    /// The plot strip's graphs and scenes by type, for the strip open now.
    /// The type whose graph and scene the open strip holds now.
    pub strip_shown: Option<exodus_model::PlotKind>,
    pub strip_cache: Vec<(
        exodus_model::PlotKind,
        exodus_model::Graph,
        Result<Scene, String>,
    )>,
    pub new_graph_from: std::collections::HashMap<String, PaneId>,
    pub anchor: Option<usize>,
    pub size: Size,
    pub system_dark: bool,
    pub mode: Mode,
    pub tree_scroll: f64,
    pub scroll: HashMap<GridKey, (f64, f64)>,
    pub inspector: bool,
    pub show_warnings: bool,
    pub graphs: HashMap<usize, GraphView>,
    pub hover: Hover,
    pub drag: Drag,
    /// The display scaling of the project's column widths, found once (`colwidth.rs`).
    pub(crate) width_scale: std::cell::OnceCell<f64>,
    /// Bring the first selected row into view in every grid at the next frame.
    pub reveal: bool,
    /// Document fonts: figures are laid out with these.
    pub metrics: CoreTextMetrics,
    /// Interface fonts: the chrome is measured with these.
    pub ui: CoreTextMetrics,
    pub history: History,
    pub editing: Option<Editing>,
    /// Texts and the legend on a page (`objects.rs`).
    pub objs: crate::objects::ObjState,
    pub refusal: Option<Refusal>,
    /// A handle drag's changes, applied but not yet recorded.
    pub live: Option<Command>,
    /// Graphs (tree rows) whose X axes move together.
    pub linked_x: BTreeSet<usize>,
    /// Zoom and pan chosen per pane and graph; absent means the page fits.
    pub zooms: HashMap<(PaneId, usize), Zoom>,
    /// Where the layout is saved; `None` saves nothing (offscreen renders of corpus files).
    pub layout_path: Option<PathBuf>,
    /// The layout text last read or written.
    pub saved_layout: String,
    /// Something the status bar must say until the next one (an ignored layout file).
    pub status_note: Option<String>,
    /// What the last command did, for the status bar.
    pub flash: Option<String>,
    pub cursor: Cursor,
    /// The zoom pill as drawn in the last frame.
    /// Offscreen render: draw stand-ins for the window buttons AppKit draws on screen.
    pub preview: bool,
    /// Every fit of the project.
    pub fits: crate::fitting::FitBook,
    /// Model and weights chosen for the next fit, before there is one.
    pub fit_draft: crate::fitview::Draft,
    /// The typed fit model of the card: its text, start values, and where it is shown.
    pub fit_custom: crate::fitview::CustomDraft,
    /// The Process panel and the peak workspace (`processview.rs`, `peaksview.rs`).
    pub curves: crate::processview::Curves,
    /// Pictures of matrices and the Image panel (`imageview.rs`, `imagepanel.rs`).
    pub images: crate::imagepanel::Images,
    /// The formula field of the card being typed into.
    pub formula_edit: Option<crate::fitview::FormulaEdit>,
    /// The Set Column Values form of the column inspector.
    pub set_values: Option<crate::valuesview::SetValues>,
    /// The formula last applied to each column this session, by workbook, sheet and column.
    /// A start value being typed into.
    pub param_edit: Option<crate::fitview::ParamEdit>,
    /// Why the last fit action did nothing, shown in the card until the next one.
    pub fit_refusal: Option<String>,
    /// How far each note pane (its text or fit report) is scrolled.
    pub report_scroll: HashMap<PaneId, f64>,
    /// How far each note pane could scroll when it was last drawn.
    pub note_max: HashMap<PaneId, f64>,
    /// The scroll gesture under way and what it moves (`gridscroll.rs`).
    pub gesture: crate::gridscroll::Gesture,
    /// The clock scroll gestures are timed on, when not the display's (scripts).
    pub input_clock: Option<f64>,
    /// The grid of panes was moved by its bar or a page key: the panes follow at once.
    pub grid_jumped: bool,
    /// The fit report's numbers as drawn in the last frame, for their tooltips.
    pub report_hits: Vec<(Rect, crate::fitview::FitHover)>,
    /// The folder whose workspace is shown (`folderview.rs`).
    pub folder: crate::folderview::FolderId,
    /// Where Origin left each window, by window name, for a folder's first arrangement.
    pub placements: HashMap<exodus_model::WindowId, crate::folders::Placement>,
    /// The plots each layer of the file's graphs kept hidden when it was opened; the hidden
    /// plots now are these with the history's hides and shows (`coldrop.rs`).
    pub hidden0: Vec<exodus_opj::HiddenPlots>,
    /// The other folders' workspaces, as they were left.
    pub shelved: std::collections::BTreeMap<crate::folderview::FolderId, crate::folderview::Shelf>,
    /// How folders are laid out, and each folder's arrangement in the other view.
    pub view: crate::desk::Arrangement,
    pub other_view: std::collections::BTreeMap<crate::folderview::FolderId, Workspace>,
    /// The folder Origin was left in, if the file says.
    pub left_in: Option<crate::folderview::FolderId>,
    /// Azimuth and elevation of the 3D graphs turned by dragging (`turn3d.rs`).
    pub turns: HashMap<exodus_model::WindowId, (f64, f64)>,
    /// Every axis range as the file has it, for a double click that resets a zoom.
    pub file_ranges: HashMap<AxisId, (f64, f64)>,
    /// A worksheet cell or column field being typed into (`sheetview.rs`).
    pub cell_edit: Option<crate::sheetview::CellEdit>,
    /// What a worksheet command refused or what else it touched, in the status bar until the
    /// next click or key.
    pub sheet_warning: Option<String>,
    /// What an exit that could not keep an open field dropped ("B[2] not changed: ..."): in the
    /// status bar until the next stored edit or a newer drop, not cleared by the next click or
    /// key, so a double click or click-then-type never hides it before it is drawn.
    pub lost_note: Option<String>,
    /// The sheet each workbook shows when the selection is elsewhere, by window id: the one
    /// last chosen by its tab, the inspector or the keyboard. Absent: the first.
    pub shown_sheets: HashMap<exodus_model::WindowId, usize>,
    /// The grid's context menu, while it is open.
    pub context_menu: Option<crate::sheetview::ContextMenu>,
    /// Counts changes to worksheet data, so cached statistics know when they are stale.
    pub data_rev: u64,
    /// Describe and Compare of the selected columns (`analysisview.rs`).
    pub analysis: crate::analysisview::AnalysisUi,
    /// The statistics as drawn in the last frame, for their tooltips.
    pub stat_hits: Vec<(Rect, f64)>,
    /// The plot style editor of the inspector (`plotstyleview.rs`).
    pub style: crate::plotstyleview::StyleUi,
    /// The axis format section: the break being added.
    pub fmt: crate::axisformat::FmtUi,
    /// What is on its way on screen (`animate.rs`).
    pub motion: crate::animate::Motion,
    /// Graphs made here: the plot strip, the ones not in the Origin file, their companion file
    /// (`plotstrip.rs`).
    pub newgraph: crate::plotstrip::NewGraphs,
    /// The file and what is unsaved in it (`saveview.rs`).
    pub save: crate::saveview::SaveState,
    /// The crash journal of this window (`recovery.rs`); `None` where none is kept.
    pub recovery: Option<crate::recovery::Recovery>,
    /// The export sheet and its last settings (`exportview.rs`).
    pub export: crate::exportview::ExportState,
    /// The import sheet and what imports made (`importview.rs`).
    pub import: crate::importview::ImportState,
    /// The cell formulas and links of the file, recomputed after every edit (`links.rs`).
    pub computed: crate::links::Computed,
    /// The analysis report trees the cell links of the file point into (`docs/worksheet.md`,
    /// "Report links").
    pub reports: exodus_opj::report::Reports,
    /// The worksheet columns that hold dates (book, sheet, column): shown and typed as dates
    /// (`dates.rs`).
    pub date_cols: std::collections::HashSet<(exodus_model::WindowId, String, String)>,
    /// The sheets whose hidden columns are shown on request.
    pub(crate) hidden_shown: std::collections::HashSet<(exodus_model::WindowId, String)>,
    /// The worksheet commands' state (`sheettools.rs`).
    pub tools: crate::sheettools::Tools,
    /// Per date column (book, sheet, column): whether all its dates fall in one year, as of
    /// [`Viewer::data_rev`]; the grid leaves the year out then (`dates::short`).
    pub one_year: OneYear,
    /// Per date column: whether any date has a time of day (00:00 aside), as of
    /// [`Viewer::data_rev`]; the grid then shows the time on every row.
    pub has_time: OneYear,
    /// Per date column: the most characters a cell of it shows, as of [`Viewer::data_rev`];
    /// the grid's columns are made that wide.
    pub date_chars: DateChars,
    /// Origin's own pictures of the graphs and where they are shown (`originview.rs`).
    pub origin: crate::originview::OriginState,
    /// The project search: field, index, results (`searchview.rs`).
    pub search: crate::searchview::SearchUi,
}

/// Per date column (book, sheet, column index): the data revision and the most characters a
/// cell shows.
pub type DateChars =
    std::cell::RefCell<HashMap<(exodus_model::WindowId, usize, usize), (u64, usize)>>;

/// Per date column (book, sheet, column index): the data revision and whether its dates fall in
/// one year.
pub type OneYear = std::cell::RefCell<HashMap<(exodus_model::WindowId, usize, usize), (u64, bool)>>;

pub fn tab_label(project: &Project, row: &Row) -> String {
    let Some(w) = rows::window(project, row) else {
        return row.text.clone();
    };
    let name = shown_name(project, w.id(), w.name());
    match w {
        Window::Workbook(b) => match b.sheets.first() {
            Some(s) if b.sheets.len() == 1 => format!("{name} \u{b7} {}", s.name),
            _ => name,
        },
        _ => name,
    }
}

/// A window's name as the window shows it: `Book1`, or `Book1 #2` when other windows share the
/// name (Origin allows that; copies of a book in other folders are common), numbered by file
/// order (window id). Title bar, tabs, the grid's caption, the inspector, undo labels and the
/// plots listed for a graph all use it, so two books of one name never look alike.
pub fn shown_name(project: &Project, id: exodus_model::WindowId, name: &str) -> String {
    let mut ids: Vec<exodus_model::WindowId> = project
        .root
        .all_windows()
        .into_iter()
        .filter(|w| w.name() == name)
        .map(Window::id)
        .collect();
    if ids.len() < 2 {
        return name.to_string();
    }
    ids.sort_unstable();
    match ids.iter().position(|&i| i == id) {
        Some(k) => format!("{name} #{}", k + 1),
        None => name.to_string(),
    }
}

impl Viewer {
    /// A window over a project made in memory (the offscreen checks build large sheets this
    /// way), named `name`.
    pub fn from_project(project: Project, name: &str) -> Viewer {
        Viewer::build(project, name.to_string(), Vec::new(), 0.0, HashMap::new())
    }

    pub fn load(file: &str) -> Result<Viewer, String> {
        Viewer::load_keeping(file).map(|(v, _)| v)
    }

    /// [`Viewer::load`], and the bytes it read: what a save edits.
    pub fn load_keeping(file: &str) -> Result<(Viewer, Vec<u8>), String> {
        let t0 = exodus_model::host::Instant::now();
        let bytes = std::fs::read(file).map_err(|e| format!("cannot read {file}: {e}"))?;
        Viewer::parse_bytes(file, bytes, t0)
    }

    /// [`Viewer::load_keeping`] for bytes already in hand.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn load_bytes(name: &str, bytes: Vec<u8>) -> Result<(Viewer, Vec<u8>), String> {
        Viewer::parse_bytes(name, bytes, exodus_model::host::Instant::now())
    }

    fn parse_bytes(
        file: &str,
        bytes: Vec<u8>,
        t0: exodus_model::host::Instant,
    ) -> Result<(Viewer, Vec<u8>), String> {
        let exodus_opj::ProjectFile {
            decoded,
            placements,
            current_folder,
            previews,
        } = exodus_opj::read_project_file(&bytes)
            .map_err(|e| format!("cannot read {file}: {e}"))?;
        let read_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let lines = |severity| {
            warning_lines(
                decoded
                    .warnings
                    .iter()
                    .filter(|w| w.severity == severity)
                    .map(|w| (w.subject.as_str(), w.message.as_str(), w.offset)),
            )
        };
        let (reader_warnings, reader_notes) = (lines(Severity::Gap), lines(Severity::Note));
        let placements = crate::folders::from_origin(&placements);
        let name = std::path::Path::new(file)
            .file_name()
            .map_or_else(|| file.to_string(), |n| n.to_string_lossy().into_owned());
        let hidden0 = decoded.hidden_plots;
        let mut v = Viewer::build(decoded.project, name, reader_warnings, read_ms, placements);
        v.reader_notes = reader_notes;
        v.hidden0 = hidden0;
        v.left_in = current_folder;
        v.fits = crate::fitsave::restore(&mut v.project);
        v.note_fit_books();
        v.rows = rows::flatten(&v.project);
        v.open_first_folder();
        v.origin = crate::originview::OriginState::new(previews);
        Ok((v, bytes))
    }

    fn build(
        project: Project,
        file: String,
        reader_warnings: Vec<String>,
        read_ms: f64,
        placements: HashMap<exodus_model::WindowId, crate::folders::Placement>,
    ) -> Viewer {
        // Every window has an id (a file's from the reader; one made in memory gets the next
        // free one), and every plot points at its book by id.
        let mut project = project;
        project.assign_window_ids();
        project.link_refs();
        let rows = rows::flatten(&project);
        let mut v = Viewer {
            tree: Default::default(),
            studio: crate::studio::Studio {
                reveal: true,
                ..Default::default()
            },
            placements,
            hidden0: Vec::new(),
            file,
            project,
            rows,
            reader_warnings,
            reader_notes: Vec::new(),
            read_ms,
            collapsed: BTreeSet::new(),
            ws: Workspace::new(None),
            sel: Selection::None,
            placed: HashMap::new(),
            strip_shown: None,
            strip_cache: Vec::new(),
            point_count: std::cell::RefCell::new(None),
            new_graph_from: std::collections::HashMap::new(),
            anchor: None,
            size: Size {
                width: 1440.0,
                height: 900.0,
            },
            system_dark: false,
            mode: Mode::initial(),
            tree_scroll: 0.0,
            scroll: HashMap::new(),
            inspector: true,
            show_warnings: false,
            graphs: HashMap::new(),
            hover: Hover::None,
            drag: Drag::None,
            width_scale: Default::default(),
            objs: crate::objects::ObjState::default(),
            reveal: false,
            metrics: CoreTextMetrics::new(),
            ui: CoreTextMetrics::interface(),
            history: History::default(),
            editing: None,
            refusal: None,
            live: None,
            linked_x: BTreeSet::new(),
            zooms: HashMap::new(),
            layout_path: None,
            saved_layout: String::new(),
            status_note: None,
            flash: None,
            cursor: Cursor::Arrow,
            preview: false,
            fits: crate::fitting::FitBook::default(),
            fit_draft: crate::fitview::Draft::default(),
            fit_custom: crate::fitview::CustomDraft::default(),
            curves: Default::default(),
            images: Default::default(),
            formula_edit: None,
            set_values: None,
            param_edit: None,
            style: Default::default(),
            fmt: Default::default(),
            fit_refusal: None,
            report_scroll: HashMap::new(),
            note_max: HashMap::new(),
            gesture: crate::gridscroll::Gesture::default(),
            input_clock: None,
            grid_jumped: false,
            report_hits: Vec::new(),
            folder: Vec::new(),
            shelved: std::collections::BTreeMap::new(),
            view: Default::default(),
            other_view: std::collections::BTreeMap::new(),
            left_in: None,
            turns: HashMap::new(),
            file_ranges: HashMap::new(),
            cell_edit: None,
            sheet_warning: None,
            lost_note: None,
            shown_sheets: HashMap::new(),
            context_menu: None,
            data_rev: 0,
            analysis: Default::default(),
            stat_hits: Vec::new(),
            motion: crate::animate::Motion::default(),
            newgraph: crate::plotstrip::NewGraphs::default(),
            save: crate::saveview::SaveState::default(),
            recovery: None,
            export: crate::exportview::ExportState::default(),
            import: crate::importview::ImportState::default(),
            computed: crate::links::Computed::default(),
            reports: exodus_opj::report::Reports::default(),
            date_cols: std::collections::HashSet::new(),
            hidden_shown: std::collections::HashSet::new(),
            tools: crate::sheettools::Tools::default(),
            one_year: std::cell::RefCell::new(HashMap::new()),
            has_time: std::cell::RefCell::new(HashMap::new()),
            date_chars: std::cell::RefCell::new(HashMap::new()),
            origin: Default::default(),
            search: Default::default(),
        };
        v.file_ranges = crate::bandzoom::file_ranges(&v.project, &v.rows);
        v.open_first_folder();
        v
    }

    /// Shows the folder the project opens in, arranged: the work area shows one folder.
    fn open_first_folder(&mut self) {
        self.folder = self.opening_folder();
        self.ws = self.arrange_folder(&self.folder);
        // Overview opens with the inspector tucked away. Refit once using the
        // width of that arrangement, which is only known after the first pass.
        self.refit_folder();
        self.collapse_folders();
        self.pin_opening_windows();
    }

    /// Opens `file` and, for the window, its saved layout, which is kept up to date from then on.
    pub fn open_with_layout(file: &str) -> Result<Viewer, String> {
        let (mut v, bytes) = Viewer::load_keeping(file)?;
        let path = std::path::Path::new(file);
        v.finish_open(
            path.canonicalize().unwrap_or_else(|_| path.to_path_buf()),
            bytes,
        );
        // Graphs made in Exodus join the tree before the layout file names them.
        v.load_matrices(std::path::Path::new(file));
        v.load_companion(&crate::graphstore::path_for(std::path::Path::new(file)));
        // A fit on a graph the file could not take is drawn by the graph read just now, so the
        // cards are made again. The first pass's folder goes, or it would stand there twice.
        if !v.newgraph.created.is_empty() {
            if let Some(i) = v.fits.folder.take() {
                v.project.root.folders.remove(i);
            }
            v.fits = crate::fitsave::restore(&mut v.project);
            v.rows = rows::flatten(&v.project);
            v.note_fit_books();
        }
        let path = crate::interact::layout_path_for(std::path::Path::new(file));
        // What is on screen now counts as saved: the file is written only once the layout
        // changes, so opening and closing never rewrites (or replaces an ignored) file.
        v.saved_layout = v.layout_text();
        v.read_layout(&path);
        v.layout_path = Some(path);
        Ok(v)
    }

    /// A window over the project in `bytes`, named `name`, with no file on disk behind it and
    /// so no layout or graph files beside it (the web page, which holds what it was given).
    /// Save hands the changed bytes back instead of writing them.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn from_bytes(name: &str, bytes: Vec<u8>) -> Result<Viewer, String> {
        let (mut v, bytes) = Viewer::load_bytes(name, bytes)?;
        v.finish_open(std::path::PathBuf::from(name), bytes);
        Ok(v)
    }

    /// A sample never owns the coincidentally named file in a working directory.
    pub fn example(name: &str, bytes: Vec<u8>) -> Result<Self, String> {
        let mut v = Self::from_bytes(name, bytes)?;
        v.save.example = true;
        // The sample greets with one graph whose data and picture are all there, not with the
        // window its author happened to leave in front.
        let first = (0..v.rows.len()).find(|&r| v.window_name(r).as_deref() == Some(SAMPLE_GRAPH));
        if let Some(row) = first {
            v.open_row(row, false);
        }
        v.focus_page();
        Ok(v)
    }

    /// What opening a project besides reading it needs: the values Origin computed, the date
    /// columns and the report sheets (each read from the bytes again, side by side), and the
    /// document the window saves into.
    pub(crate) fn finish_open(&mut self, path: std::path::PathBuf, bytes: Vec<u8>) {
        let project = &self.project;
        let ((computed, reports), dates) = exodus_model::host::join(
            || {
                exodus_model::host::join(
                    || crate::links::Computed::read(&bytes, project),
                    || exodus_opj::report::read_reports(&bytes),
                )
            },
            || crate::dates::columns(&bytes, project),
        );
        self.computed = computed;
        crate::colcalc::verify(&mut self.project.root);
        self.reports = reports;
        self.date_cols = dates;
        crate::objects::forget_touched();
        self.save.doc = Some(crate::saveview::Document { path, bytes });
        self.history
            .set_file_sheets(crate::save::sheet_names(&self.project));
    }

    pub fn theme(&self) -> Theme {
        Theme::new(self.mode.dark(self.system_dark), self.studio.display)
    }

    pub fn chrome(&self) -> Chrome {
        self.chrome_at(self.size)
    }

    pub fn visible_rows(&self) -> Vec<usize> {
        let mut rows = match self.search_keep() {
            Some(keep) => rows::visible_where(&self.rows, keep),
            None => rows::visible(&self.rows, &self.collapsed),
        };
        // Rank only siblings. The file's tree, IDs and saved tab order stay
        // untouched, even for two folders that reuse a window's short name.
        if !self.studio.first.is_empty() {
            for windows in rows.split_mut(|&i| !self.rows[i].is_window) {
                windows.sort_by_key(|&i| {
                    self.studio
                        .first
                        .get(&self.window_id(i))
                        .copied()
                        .unwrap_or(usize::MAX)
                });
            }
        }
        self.sort_rows(&mut rows);
        self.filter_rows(rows)
    }

    pub fn window(&self, row: usize) -> Option<&Window> {
        self.rows
            .get(row)
            .and_then(|r| rows::window(&self.project, r))
    }

    /// The id of the window at tree row `row` ([`WindowId::NONE`] for a folder or no row).
    pub fn window_id(&self, row: usize) -> exodus_model::WindowId {
        self.window(row).map(Window::id).unwrap_or_default()
    }

    /// The tree row of the window with id `id`.
    pub fn row_of(&self, id: exodus_model::WindowId) -> Option<usize> {
        rows::find_window(&self.project, &self.rows, id)
    }

    /// The book a column reference points into, by its shown name ([`shown_name`]).
    pub fn ref_label(&self, r: &exodus_model::ColumnRef) -> String {
        match self.ref_row(r).and_then(|row| self.window(row)) {
            Some(w) => shown_name(&self.project, w.id(), w.name()),
            None => r.book.clone(),
        }
    }

    /// The tree row of the window a column reference points into: by its book id, or for a
    /// reference without one (made before ids, `docs/companion-graphs.md`) the first of its name.
    pub fn ref_row(&self, r: &exodus_model::ColumnRef) -> Option<usize> {
        if !r.book_id.is_none() {
            return self.row_of(r.book_id);
        }
        (0..self.rows.len()).find(|&i| {
            self.rows[i].is_window
                && matches!(self.window(i), Some(Window::Workbook(b)) if b.name == r.book)
        })
    }

    /// Lays out the graph of tree row `row` once.
    pub fn ensure_graph(&mut self, row: usize) {
        if self.graphs.contains_key(&row) {
            return;
        }
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        if let Some(view) = self.origin_view(g) {
            self.graphs.insert(row, view);
            return;
        }
        let turned = self.turned(g);
        let g = turned.as_ref().unwrap_or(g);
        let data = ProjectData::from_project(&self.project);
        let t0 = exodus_model::host::Instant::now();
        let (laid, mut geom) = figure::layout(g, &data, &self.metrics);
        // A fitted curve is a line to click, not points to select.
        let curves = self.fit_curve_books();
        geom.points.retain(|q| {
            !g.layers[q.layer]
                .plots
                .get(q.plot)
                .is_some_and(|p| curves.contains(&p.y.book))
        });
        let linked = g.layers.iter().find_map(|l| l.plots.first()).and_then(|p| {
            let book = self.ref_row(&p.y)?;
            let w = self.window(book)?;
            Some((book, table::sheet_index(w, &p.y.sheet)))
        });
        // What one frame of an axis glide of this graph costs: a layout and its geometry.
        let cost = t0.elapsed().as_secs_f64() * 1000.0;
        let view = match laid {
            Ok(mut l) => {
                geom.legend = figure::legend_entries(
                    g,
                    &l.scene.items,
                    &|p| data.label(&p.y).unwrap_or_else(|| p.y.column.clone()),
                    &self.metrics,
                );
                crate::paint::merge_alike(&mut l.scene.items);
                let lines = |severity| {
                    l.warnings
                        .iter()
                        .filter(|w| w.severity == severity)
                        .map(|w| format!("{}: {}: {}", g.name, w.context, w.message))
                        .collect()
                };
                GraphView {
                    serial: next_serial(),
                    warnings: lines(Severity::Gap),
                    notes: lines(Severity::Note),
                    width: l.scene.width,
                    height: l.scene.height,
                    scene: Some(l.scene),
                    error: None,
                    geom,
                    linked,
                }
            }
            Err(e) => GraphView {
                serial: next_serial(),
                scene: None,
                error: Some(e.to_string()),
                warnings: Vec::new(),
                notes: Vec::new(),
                geom,
                width: g.width,
                height: g.height,
                linked,
            },
        };
        self.motion.frame_cost(row, cost);
        self.graphs.insert(row, view);
    }

    fn label_width(&self, row: usize) -> f64 {
        let label = tab_label(&self.project, &self.rows[row]);
        self.ui
            .width(&crate::paint::sans(&label, 13.0, true, self.theme().text))
    }

    /// The sheet of `book` a grid shows: the selected one if the selection is in that book,
    /// else the one last shown ([`Viewer::shown_sheets`]), else the first (the reader does not
    /// know which sheet the file had active).
    pub(crate) fn sheet_for(&self, book: usize) -> usize {
        if let Selection::Cells {
            book_row, sheet, ..
        } = &self.sel
            && *book_row == book
            && let Some(w) = self.window(book)
        {
            return table::sheet_index(w, sheet);
        }
        match (&self.sel, self.window(book)) {
            (Selection::Rows { book: b, sheet, .. }, Some(w @ Window::Workbook(wb)))
                if *b == wb.id =>
            {
                table::sheet_index(w, sheet)
            }
            _ => self
                .shown_sheets
                .get(&self.window_id(book))
                .copied()
                .filter(|&k| k < crate::sheettabs::sheet_names(self.window(book)).len())
                .unwrap_or(0),
        }
    }

    /// The grid of `book`'s sheet `sheet` in `area`; with `tabs`, a book of several sheets has
    /// its sheet tabs along the bottom.
    fn grid_for(
        &self,
        book: usize,
        sheet: usize,
        area: Rect,
        caption: bool,
        tabs: bool,
    ) -> Option<Grid> {
        let w = self.window(book)?;
        let t = table::of_window(w, sheet)?;
        // A worksheet shows one empty row after its last, to type into.
        let rows = t.rows + usize::from(t.editable);
        let mut g = Grid::new(area, caption, t.heads.len(), rows);
        if tabs && crate::sheettabs::sheet_names(Some(w)).len() > 1 {
            g = g.with_sheet_bar();
        }
        // Columns wide enough for the widest date shown, so none is cut short.
        let chars = (0..t.heads.len())
            .filter(|&c| self.is_date_col(book, sheet, c))
            .map(|c| self.date_chars(book, sheet, c))
            .max();
        if let Some(n) = chars {
            let s = "0".repeat(n);
            let text = self
                .ui
                .width(&crate::paint::mono(&s, 12.0, self.theme().text));
            g = g.widened(text + 24.0 + 4.0);
        }
        // And wide enough for the widest header, up to a sane maximum.
        let th = self.theme();
        let head = t
            .heads
            .iter()
            .take(HEAD_SCAN_COLS)
            .map(|h| {
                self.ui.width(&crate::paint::sans(
                    &crate::table::head_label(h),
                    12.0,
                    false,
                    th.text,
                ))
            })
            .fold(0.0_f64, f64::max);
        g = g.widened((head + 24.0 + 4.0).min(layout::GRID_MAX_HEAD_COL));
        // Dates are shown whole, whatever width the column has.
        let dates = |c: usize| {
            if !self.is_date_col(book, sheet, c) {
                return 0.0;
            }
            let s = "0".repeat(self.date_chars(book, sheet, c));
            let ink = self.theme().text;
            self.ui.width(&crate::paint::mono(&s, 12.0, ink)) + 28.0
        };
        Some(self.with_widths(book, sheet, g, dates))
    }

    /// Every pane where input finds it: at its target, whatever is still moving. Lays out the
    /// graphs it shows.
    pub fn pane_views(&mut self) -> Vec<PaneView> {
        self.pane_views_at(false)
    }

    /// Every pane as it is on screen now (`animated`) or at its target. Lays out the graphs it
    /// shows.
    pub fn pane_views_at(&mut self, animated: bool) -> Vec<PaneView> {
        let center = if animated {
            self.drawn_center()
        } else {
            self.chrome().center
        };
        let (mut panes, _) = self.ws.layout(self.chrome().center);
        if animated {
            for (id, r) in &mut panes {
                *r = self.motion.panes.shown_or(id, *r);
            }
        }
        // A scrolled workspace: panes wholly out of view are neither drawn nor laid out.
        panes.retain(|(_, r)| r.y < center.y + center.height && r.y + r.height > center.y);
        let several = !self.single();
        for (id, _) in &panes {
            if let Some(t) = self.ws.panes[id].current() {
                self.ensure_graph(t);
            }
        }
        if !several && let Some(row) = self.focused_graph() {
            self.refresh_traces(row)
        }
        let desk = self.ws.desk_on();
        let mut out = Vec::new();
        for (id, rect) in panes {
            let rect = if self.overview() && !desk {
                crate::paint::inset(rect, if rect.width < 275. { 5. } else { 9. })
            } else {
                rect
            };
            let pane = &self.ws.panes[&id];
            let tab = pane.current();
            let show_tabs =
                several || pane.tabs.len() > 1 || (self.ws.maximized.is_some() && !self.ws.cards);
            let kind = tab.map(|t| self.rows[t].kind);
            let dock = !several
                && kind == Some(Kind::Graph)
                && self.page_mode() == crate::studio::Page::Source;
            let mut parts = layout::pane_parts(rect, show_tabs, dock);
            if desk {
                let bar = crate::desk::title(rect);
                let e = crate::desk::EDGE;
                parts.bar = Some(bar);
                parts.body = crate::studio::rect(
                    rect.x + e,
                    rect.y + bar.height,
                    rect.width - 2. * e,
                    rect.height - bar.height - e,
                );
            } else if self.overview()
                && let Some(bar) = &mut parts.bar
            {
                let extra = 10.0f64.min(parts.body.height);
                bar.height += extra;
                parts.body.y += extra;
                parts.body.height -= extra;
            }
            if !several && kind == Some(Kind::Graph) {
                if animated {
                    parts = self.drawn_figure_parts(rect, show_tabs, dock);
                } else {
                    self.frame_figure(rect, &mut parts);
                }
            }
            // A book whose source file changed gives its top to the bar.
            let bar_h = if kind == Some(Kind::Workbook) {
                self.source_bar_height(tab).min(parts.body.height)
            } else {
                0.0
            };
            parts.body.y += bar_h;
            parts.body.height -= bar_h;
            // A tab dragged out of this strip leaves it: the others close up behind it.
            let lifted = match self.drag {
                Drag::Moving {
                    src: DragSrc::Tab { pane: p, idx },
                    ..
                } if animated && p == id => Some(idx),
                _ => None,
            };
            let tabs: Vec<(usize, Rect)> = match parts.bar {
                Some(bar) if desk => tab.map(|t| (t, bar)).into_iter().collect(),
                Some(bar) => {
                    let widths: Vec<f64> = pane.tabs.iter().map(|&t| self.label_width(t)).collect();
                    let mut rects = layout::tab_rects(bar, &widths);
                    if let Some(k) = lifted {
                        let shown: Vec<f64> = widths
                            .iter()
                            .enumerate()
                            .filter(|&(i, _)| i != k)
                            .map(|(_, w)| *w)
                            .collect();
                        let mut closed = layout::tab_rects(bar, &shown).into_iter();
                        for (i, r) in rects.iter_mut().enumerate() {
                            if i != k
                                && let Some(c) = closed.next()
                            {
                                *r = c;
                            }
                        }
                    }
                    pane.tabs.iter().copied().zip(rects).collect()
                }
                None => Vec::new(),
            };
            let grid = match kind {
                Some(Kind::Matrix) if tab.is_some_and(|t| self.shows_picture(t)) => None,
                Some(Kind::Workbook | Kind::Matrix) => {
                    let book = tab.expect("kind implies a tab");
                    let sheet = self.sheet_for(book);
                    self.grid_for(book, sheet, parts.body, !show_tabs, true)
                        .map(|g| {
                            (
                                GridKey {
                                    pane: id,
                                    book,
                                    linked: false,
                                },
                                sheet,
                                g,
                            )
                        })
                }
                _ => None,
            };
            let badge = match (kind, parts.bar) {
                (Some(Kind::Graph), Some(bar)) => {
                    // The icon alone, in a square as tall as the bar.
                    let w = layout::LINK_BADGE_W;
                    let end = match tabs.last() {
                        Some((_, r)) if !desk => r.x + r.width,
                        _ => bar.x + 80.0,
                    };
                    let r = Rect {
                        x: bar.x + bar.width
                            - w
                            - if self.overview() {
                                let issue = self.graph_issue(tab.expect("graph tab"));
                                self.bar_controls() + if issue.is_some() { 28. } else { 0. }
                            } else {
                                6.0
                            },
                        width: w,
                        height: bar.height - 1.0,
                        ..bar
                    };
                    (r.x > end + 8.0).then_some(r)
                }
                _ => None,
            };
            out.push(PaneView {
                id,
                rect,
                parts,
                tab,
                tabs,
                focused: id == self.ws.focus,
                grid,
                badge,
                lifted,
            });
        }
        out
    }

    /// Where graph `row` sits in the body of `pane`: as zoomed there, or fitted.
    pub fn placement(&self, pane: PaneId, row: usize, body: Rect) -> Option<Placement> {
        let g = self.graphs.get(&row)?;
        g.scene.as_ref()?;
        // The peak workspace keeps its residuals under the page.
        let body = Rect {
            height: (body.height - self.strip_height(row)).max(1.0),
            ..body
        };
        let fit = Placement::fit(g.width, g.height, body, layout::PAGE_MARGIN);
        Some(match self.zooms.get(&(pane, row)) {
            // A zoom at or below the fit is the fit: centred, nothing to pan.
            Some(z) if z.scale > fit.scale * 1.001 => z.placement(g.width, g.height, body),
            _ => fit,
        })
    }

    /// What a press at `p` on a figure hits: page tolerance from a fixed screen reach.
    pub(crate) fn figure_hit(
        &self,
        pane: PaneId,
        row: usize,
        body: Rect,
        p: Point,
    ) -> Option<(Hit, Placement)> {
        let pl = self.placement(pane, row, body)?;
        let g = self.graphs.get(&row)?;
        let q = pl.to_page(p);
        Some((g.geom.hit(q, 6.0 / pl.scale, 26.0), pl))
    }

    /// Where a dragged item would land at `p`: pane, edge and the zone to show.
    pub fn drop_target(&mut self, src: DragSrc, p: Point) -> Option<(PaneId, Edge, Rect)> {
        if self.ws.desk_on() {
            let DragSrc::Tree { row } = src else {
                return None;
            };
            return Some((self.ws.focus, Edge::Center, self.desk_drop(row, p)?));
        }
        let views = self.pane_views();
        let v = views.iter().find(|v| layout::contains(v.rect, p))?;
        let content = Rect {
            y: v.parts.body.y,
            height: v.rect.y + v.rect.height - v.parts.body.y,
            ..v.rect
        };
        let edge = match v.parts.bar {
            Some(bar) if layout::contains(bar, p) => Edge::Center,
            _ => split::drop_edge(content, p),
        };
        if let DragSrc::Tab { pane, .. } = src {
            let n = self.ws.panes.get(&pane).map_or(0, |x| x.tabs.len());
            if pane == v.id && (edge == Edge::Center || n == 1) {
                return None;
            }
        }
        Some((v.id, edge, split::drop_rect(content, edge)))
    }

    pub(crate) fn open_row(&mut self, row: usize, new_tab: bool) {
        if !self.rows.get(row).is_some_and(|r| r.is_window) {
            return;
        }
        if let Selection::Axis { graph, .. } = self.sel
            && graph != row
        {
            self.sel = Selection::None;
        }
        let folder = self.folder_of(row);
        if new_tab {
            let f = self.ws.focus;
            self.ws.add_tab(f, row);
        } else if let Some(f) = folder.filter(|f| *f != self.folder) {
            // A window of another folder: that folder comes on screen as if its row had been
            // clicked. A window of the root stands alone, not mixed into the grid.
            let root = f.is_empty() && self.view == crate::desk::Arrangement::Grid;
            self.switch_folder(f);
            if root {
                self.ws = Workspace::new(Some(row));
                self.ws.rearranged = true;
            }
            self.open_window(row);
        } else {
            self.open_window(row);
        }
        // A window opened in place of another takes the selection with the one it replaced:
        // Cmd-V must never write into a book that is no longer on screen.
        self.drop_selection_off_screen();
        // In a scrolled workspace the pane that shows it comes into view.
        let (center, f) = (self.chrome().center, self.ws.focus);
        self.ws.reveal(center, f);
        self.show_warnings = false;
        self.ensure_graph(row);
    }

    /// Shows window `row` in the workspace; a new one on the desk lies where Origin had it.
    fn open_window(&mut self, row: usize) {
        if self.ws.desk.is_some()
            && self.ws.find(row).is_none()
            && let Some(f) = self
                .placement_of(row)
                .as_ref()
                .and_then(crate::desk::frame_of)
        {
            self.ws.open_on_desk(row, Some(f));
        } else {
            self.ws.open(row);
        }
    }

    /// Lets the selection go when what it names is on no pane of the workspace. Menu commands
    /// read the selection, so one left on a window no longer shown would act out of sight.
    pub(crate) fn drop_selection_off_screen(&mut self) {
        let off_screen = match &self.sel {
            Selection::Axis { graph, .. }
            | Selection::Plot { graph, .. }
            | Selection::Object { graph, .. } => !self.ws.on_screen(*graph),
            Selection::Cells { book_row, .. } => !self.ws.on_screen(*book_row),
            Selection::Rows { book, sheet, .. } => !self
                .ws
                .shown()
                .into_iter()
                .filter_map(|id| self.ws.panes[&id].current())
                .any(|i| match self.window(i) {
                    Some(Window::Graph(g)) => g.layers.iter().flat_map(|l| &l.plots).any(|p| {
                        p.y.sheet == *sheet
                            && (p.y.book_id == *book
                                || p.y.book_id.is_none()
                                    && self
                                        .source_column(&p.y)
                                        .is_some_and(|c| self.window_id(c.book) == *book))
                    }),
                    Some(w) => w.id() == *book,
                    None => false,
                }),
            Selection::None => false,
        };
        if off_screen {
            self.sel = Selection::None;
        }
    }

    /// Cmd-\\ and Shift-Cmd-\\, and the tab's context menu: the focused pane's window again in a
    /// new pane at `edge`, unless the halves would be too small.
    pub(crate) fn split_focused(&mut self, edge: Edge) {
        let center = self.chrome().center;
        let f = self.ws.focus;
        if let Some(t) = self.ws.focused().current() {
            match self.ws.split_refusal(center, f, edge) {
                Some(why) => self.sheet_warning = Some(why),
                None => {
                    self.ws.split(f, edge, t);
                }
            }
        }
    }

    /// Focus to the next pane in reading order (`back`: the previous one). A field or a
    /// worksheet being edited took Tab before; Ctrl-Tab always comes here.
    fn cycle_pane(&mut self, back: bool) -> Redraw {
        if self.ws.desk_on() {
            self.show_warnings = false;
            return if self.ws.cycle_desk(back) {
                Redraw::Yes
            } else {
                Redraw::No
            };
        }
        let center = self.chrome().center;
        let order: Vec<PaneId> = self.ws.layout(center).0.iter().map(|(id, _)| *id).collect();
        let n = order.len();
        if n < 2 {
            return Redraw::No;
        }
        let k = order.iter().position(|&p| p == self.ws.focus).unwrap_or(0);
        self.ws.focus = order[if back { (k + n - 1) % n } else { (k + 1) % n }];
        self.ws.reveal(center, self.ws.focus);
        self.show_warnings = false;
        Redraw::Yes
    }

    /// Steps the focused pane through the windows of the tree, books and graphs alike, in the
    /// order the tree lists them.
    fn step(&mut self, dir: i32) {
        let vis = self.visible_rows();
        let cands: Vec<usize> = vis
            .iter()
            .copied()
            .filter(|&i| self.rows[i].is_window)
            .collect();
        let cur = self.ws.focused().current();
        let pos = cur.and_then(|c| cands.iter().position(|&i| i == c));
        let next = match (pos, dir > 0) {
            (None, _) => cands.first().copied(),
            (Some(k), true) => cands.get(k + 1).copied(),
            (Some(k), false) => k.checked_sub(1).and_then(|k| cands.get(k).copied()),
        };
        if let Some(n) = next {
            self.open_row(n, false);
            self.reveal_project_row(n);
        }
    }

    /// A press on our own title strip (the file name, outside the zoom pill) stands in for the
    /// title bar AppKit would otherwise see: a double click asks the platform for what System
    /// Settings says, any other press for a window drag.
    fn press_title(&mut self, pos: Point, clicks: u32) -> bool {
        if self.context_menu.is_some() || !layout::contains(self.chrome().title, pos) {
            return false;
        }
        self.save.requests.push(if clicks == 2 {
            Request::TitleDoubleClick
        } else {
            Request::WindowDrag
        });
        true
    }

    fn press(&mut self, pos: Point, mods: Modifiers, clicks: u32) {
        self.studio.keyboard = None;
        let sample = self.studio.pressed_sample.take();
        // A compact menu may cover the search field. Only its foreground
        // controls can receive the press, including a press to dismiss.
        if self.context_menu.is_some() {
            self.press_menu(pos);
            return;
        }
        if self.studio.traces.palette && self.palette_target(pos).is_none() {
            self.studio.traces.palette = false;
            return;
        }
        if self.shield_press(pos) {
            return;
        }
        if self.find_press(pos) {
            return;
        }
        if self.search_press(pos, clicks) {
            return;
        }
        let ch = self.chrome();
        if self.tree_press(pos, clicks) {
            return;
        }
        // The axis panel as the person saw it when the button went down: applying an open
        // field below can take its refusal note away and move every field under it up.
        let seen = self.refusal.clone();
        if mods.ctrl && !mods.cmd && self.open_context_menu(pos) {
            return;
        }
        // A click elsewhere applies what was typed into a sheet field; what cannot be stored
        // is left as it was, and the status bar says so.
        if self.cell_edit.is_some() {
            if self
                .cell_edit_box()
                .is_some_and(|r| layout::contains(r, pos))
            {
                self.place_cell_caret(pos);
                return;
            }
            self.commit_or_drop();
        }
        if self.analysis.edit.is_some()
            && !self
                .analysis
                .edit_at
                .is_some_and(|r| layout::contains(r, pos))
        {
            self.commit_value();
        }
        self.style_sync();
        if let Some((f, _)) = self.style.heat {
            let on_field = self
                .heat_ctl_box(crate::heatview::HeatCtl::Field(f))
                .is_some_and(|r| layout::contains(r, pos));
            if on_field {
                return;
            }
            self.commit_heat_edit();
        }
        if self.style.edit.is_some() {
            if self
                .style_field_box()
                .is_some_and(|r| layout::contains(r, pos))
            {
                self.place_style_caret(pos);
                return;
            }
            self.commit_style_edit();
        }
        // A click anywhere but the open field applies what was typed there. A refusal stays
        // on screen under its field; the field itself closes.
        if self.curves.edit.is_some() {
            let on_field = self
                .curves
                .hit(pos)
                .is_some_and(|n| self.curves.edit.as_ref().is_some_and(|(e, _)| e == n));
            if on_field {
                return;
            }
            self.commit_curves_edit();
        }
        if self.param_edit.is_some() {
            if self.param_field().is_some_and(|r| layout::contains(r, pos)) {
                self.place_param_caret(pos);
                return;
            }
            self.commit_param();
        }
        if self.formula_edit.is_some() {
            if self
                .formula_field()
                .is_some_and(|r| layout::contains(r, pos))
            {
                self.place_formula_caret(pos);
                return;
            }
            self.commit_or_drop_formula();
        }
        if self.editing.is_some() {
            let on_field = match self.editing.as_ref().and_then(|e| e.on_figure) {
                Some(_) => self
                    .figure_field()
                    .is_some_and(|r| layout::contains(r, pos)),
                None => match (self.detail_inspector(), self.editing.as_ref()) {
                    (Some(ins), Some(e)) => {
                        layout::contains(self.axis_panel_rects(ins, e.axis).field(e.field), pos)
                    }
                    _ => false,
                },
            };
            if on_field {
                self.place_caret(pos);
                return;
            }
            if !self.commit_edit() {
                self.editing = None;
            }
        }
        if clicks == 2
            && !mods.cmd
            && let Some(hit) = sample
            && self.double_sample(hit, pos, mods.shift)
        {
            return;
        }
        if let Some((tool, r)) = self.tool_at(pos) {
            self.activate_tool(tool, r);
            return;
        }
        if self.review_press(pos, clicks) {
            return;
        }
        if self.press_dock(pos, clicks) {
            return;
        }
        if self.press_title(pos, clicks) {
            return;
        }
        if !self.show_warnings && self.press_grid_bar(ch.center, pos) {
            return;
        }
        if let Some(ins) = ch.inspector
            && layout::contains(ins, pos)
        {
            if self.press_panel(ins, pos, mods.shift) {
                return;
            }
            if self.press_curves_panel(pos) {
                if let Some(crate::peaksview::Held::Slider(track)) = self
                    .curves
                    .rect("slider")
                    .filter(|r| layout::contains(*r, pos))
                    .map(crate::peaksview::Held::Slider)
                {
                    self.drag = Drag::Curves(crate::peaksview::Held::Slider(track));
                    self.slide_sensitivity(track, pos.x);
                }
                return;
            }
            let ins = self.detail_contents(ins);
            if !self.press_origin_toggle(pos)
                && !self.press_alpha(ins, pos)
                && !self.press_plot_style(ins, pos)
                && !self.press_object_panel(pos)
                && !self.press_fit_card(ins, pos)
                && !self.press_inspector_row(pos, mods.shift)
                && !self.press_sheet_inspector(ins, pos)
                && !self.press_inspector_sheet(ins, pos)
            {
                // Hit-test against what was drawn; what the commit decided about the note
                // holds again unless the press itself changed it.
                let now = std::mem::replace(&mut self.refusal, seen.clone());
                self.press_inspector(ins, pos);
                if self.refusal == seen {
                    self.refusal = now;
                }
            }
            return;
        }
        if layout::contains(ch.status, pos) {
            self.toggle_report();
            return;
        }
        if layout::contains(ch.tree, pos) {
            let nav = self.navigator(ch.tree);
            if let Some(row) = nav.hit(pos)
                && let Some(rr) = nav.get(row)
            {
                let depth = self.rows[row].depth.saturating_sub(1);
                if self.rows[row].kind == Kind::Folder {
                    // The disclosure triangle folds; the rest of the row shows the folder.
                    if pos.x < layout::tree_glyph(rr, depth).x + 22.0 {
                        if !self.collapsed.remove(&row) {
                            self.collapsed.insert(row);
                        }
                    } else {
                        self.collapsed.remove(&row);
                        self.switch_folder(self.rows[row].path.clone());
                        self.show_warnings = false;
                        self.studio.drawer = None;
                    }
                } else if clicks >= 2 && self.ws.desk_on() {
                    // The first click brought it to the front of the desk.
                    self.open_row(row, false);
                    self.focus_page();
                } else {
                    self.drag = Drag::Pending {
                        src: DragSrc::Tree { row },
                        from: pos,
                        cmd: mods.cmd,
                    };
                }
            }
            return;
        }
        if self.show_warnings && layout::contains(ch.center, pos) {
            self.press_warning(ch.center, pos);
            return;
        }
        if !layout::contains(ch.center, pos) || self.show_warnings {
            return;
        }
        if let Some(d) = self.ws.divider_at(ch.center, pos) {
            self.drag = Drag::Divider(d);
            return;
        }
        if self.press_desk(pos, clicks) {
            return;
        }
        let Some(v) = self.pane_at(pos) else {
            return;
        };
        self.ws.focus = v.id;
        if let Some((_, b)) = self.overview_warning(&v)
            && layout::contains(b, pos)
        {
            self.open_project_report(v.tab);
            return;
        }
        if self.overview()
            && v.tabs.len() == 1
            && v.parts.bar.is_some_and(|b| {
                layout::contains(b, pos) && (pos.x > b.x + b.width - 34. || clicks >= 2)
            })
        {
            self.focus_page();
            return;
        }
        if let (Some(b), Some(t)) = (v.badge, v.tab)
            && layout::contains(b, pos)
        {
            self.toggle_link(t);
            return;
        }
        if let Some(bar) = v.parts.bar
            && layout::contains(bar, pos)
        {
            if let Some(idx) = v.tabs.iter().position(|(_, r)| layout::contains(*r, pos)) {
                if clicks >= 2 {
                    self.ws.toggle_maximize(v.id);
                } else {
                    if let Some(p) = self.ws.panes.get_mut(&v.id) {
                        p.active = idx;
                    }
                    self.drag = Drag::Pending {
                        src: DragSrc::Tab { pane: v.id, idx },
                        from: pos,
                        cmd: false,
                    };
                }
            }
            return;
        }
        if let Some((key, sheet, g)) = v.grid.clone()
            && g.sheet_bar.is_some_and(|b| layout::contains(b, pos))
        {
            self.press_sheet_bar(key.book, sheet, &g, pos);
            return;
        }
        if let Some((key, sheet, g)) = v.grid.clone()
            && (layout::contains(g.body, pos) || layout::contains(g.head, pos))
        {
            self.press_grid(key, sheet, g, pos, mods, clicks);
            return;
        }
        if v.tab.is_some_and(|t| self.press_picture(t, pos)) {
            return;
        }
        let Some(tab) = v.tab else { return };
        if self.rows[tab].kind != Kind::Graph || !layout::contains(v.parts.body, pos) {
            return;
        }
        if !mods.cmd
            && !mods.alt
            && let Some(pl) = self.placement(v.id, tab, v.parts.body)
            && self.press_peaks(tab, pos, pl)
        {
            return;
        }
        // Option-drag draws a rectangle to zoom the axes to.
        if mods.alt && !mods.cmd && self.placement(v.id, tab, v.parts.body).is_some() {
            self.drag = Drag::Zoom {
                pane: v.id,
                graph: tab,
                from: pos,
                at: pos,
            };
            return;
        }
        if let Some((axis, end)) = self.handle_at(v.id, tab, v.parts.body, pos)
            && let Some(start) = self.axis_of(axis).cloned()
        {
            self.drag = Drag::Handle {
                pane: v.id,
                axis,
                end,
                start: Box::new(start),
            };
            return;
        }
        if self.objects_press(v.id, tab, v.parts.body, pos, clicks, mods) {
            return;
        }
        if self.press_turn(tab, pos, clicks) {
            return;
        }
        if clicks >= 2 && self.is_layout(tab) && self.open_placed(v.id, tab, v.parts.body, pos) {
            return;
        }
        let Some((hit, pl)) = self.figure_hit(v.id, tab, v.parts.body, pos) else {
            return;
        };
        let hit = self.heat_hit(tab, pl.to_page(pos), hit);
        // A title selects its axis; a double click types into it where it is.
        if !matches!(hit, Hit::Point(_))
            && let Some(id) = self.title_at(tab, pl.to_page(pos))
        {
            self.sel = Selection::Axis {
                graph: tab,
                layer: id.layer,
                kind: id.kind,
            };
            if clicks >= 2 {
                self.begin_edit(id, crate::edit::Field::Title, Some(v.id));
            }
            return;
        }
        let add = mods.shift || mods.cmd;
        match hit {
            // A double click on a point takes its whole plot.
            Hit::Point(i) if clicks >= 2 && !mods.cmd => {
                let pt = self.graphs[&tab].geom.points[i];
                self.click_plot(tab, pt.layer, pt.plot, mods.shift);
            }
            Hit::Plot(layer, plot) if self.single() && !add => {
                let key = crate::trace::Key { layer, plot };
                self.pick_trace(
                    tab,
                    key,
                    None,
                    self.page_mode() == crate::studio::Page::Source,
                );
                self.reveal_trace(key);
            }
            Hit::Plot(layer, plot) => self.click_plot(tab, layer, plot, mods.shift),
            Hit::Point(i) => {
                let g = &self.graphs[&tab];
                let pt = g.geom.points[i];
                if clicks == 1 && !mods.cmd {
                    self.studio.pressed_sample = Some(crate::probe::SampleClick {
                        at: pos,
                        window: self.window_id(tab),
                        mode: self.page_mode(),
                        key: crate::trace::Key::from(&pt),
                        serial: g.serial,
                    });
                }
                if add {
                    if let Some(Window::Graph(graph)) = self.window(tab) {
                        let y = &graph.layers[pt.layer].plots[pt.plot].y;
                        let (b, s) = (y.book_id, y.sheet.clone());
                        self.sel.click_row(b, &s, pt.row, Click::Toggle, None);
                    }
                } else if self.single() {
                    self.probe_at(tab, pt);
                    return;
                } else if let Some(Window::Graph(graph)) = self.window(tab) {
                    let mut sel = self.sel.clone();
                    sel.select_points(graph, &g.geom, &[i], false);
                    self.sel = sel;
                }
                self.anchor = Some(pt.row);
                self.reveal = true;
            }
            Hit::Axis(i) => {
                let ax = self.graphs[&tab].geom.axes[i];
                self.sel = Selection::Axis {
                    graph: tab,
                    layer: ax.layer,
                    kind: ax.kind,
                };
            }
            // A double click on the empty plot area puts its axes back to the file's ranges.
            Hit::Nothing if clicks >= 2 && !add => {
                self.reset_zoom(tab, pl.to_page(pos));
            }
            Hit::Nothing => {
                if !add {
                    self.sel = Selection::None;
                }
                if let Some(Window::Graph(g)) = self.window(tab)
                    && crate::figure::on_right_axis(g, pl.to_page(pos))
                {
                    self.flash = Some(crate::figure::RIGHT_Y_AXIS.into());
                }
                self.drag = Drag::Band {
                    pane: v.id,
                    graph: tab,
                    from: pos,
                    at: pos,
                    add,
                };
            }
        }
    }

    pub fn click_row(&mut self, book: usize, sheet: usize, row: usize, mods: Modifiers) {
        let Some(t) = self.window(book).and_then(|w| table::of_window(w, sheet)) else {
            return;
        };
        let how = if mods.shift {
            Click::Extend
        } else if mods.cmd {
            Click::Toggle
        } else {
            Click::Replace
        };
        self.sel
            .click_row(t.book_id, &t.sheet, row, how, self.anchor);
        if how != Click::Extend {
            self.anchor = Some(row);
        }
    }

    fn drag_to(&mut self, pos: Point) {
        match self.drag.clone() {
            Drag::Wipe { .. } => self.adjust_divider(pos),
            Drag::LineWidth { .. } => self.preview_width(pos),
            Drag::Alpha { .. } => self.drag_alpha(pos),
            Drag::Curves(held) => self.drag_curves(held, pos),
            Drag::ColumnEdge(_) => self.drag_column_edge(pos),
            Drag::Picture => self.drag_picture(pos),
            Drag::Pending { src, from, .. } => {
                if (pos.x - from.x).hypot(pos.y - from.y) > 5.0 {
                    self.drag = Drag::Moving { src, at: pos };
                }
            }
            Drag::Moving { src, .. } => self.drag = Drag::Moving { src, at: pos },
            Drag::Divider(d) => {
                let r = Workspace::ratio_for(&d, pos);
                self.ws.set_ratio(&d.path, r);
            }
            Drag::Cells {
                key,
                sheet,
                shape: crate::gridsel::Shape::Columns,
            } => self.drag_cells_or_columns(key, sheet, pos),
            Drag::Cells { key, sheet, .. } => self.drag_cells(key, sheet, pos),
            Drag::Columns {
                key, sheet, cols, ..
            } => self.drag_columns_to(key, sheet, cols, pos),
            Drag::GridBar { grab } => {
                let area = self.chrome().center;
                let max = self.ws.max_scroll(area);
                if let Some(b) = crate::gridscroll::bar(area, self.ws.scroll, max) {
                    self.ws.scroll = crate::gridscroll::scroll_for(&b, pos.y - grab, max);
                }
            }
            Drag::Handle {
                pane,
                axis,
                end,
                start,
            } => self.drag_handle(pane, axis, end, &start, pos),
            Drag::Zoom {
                pane, graph, from, ..
            } => {
                self.drag = Drag::Zoom {
                    pane,
                    graph,
                    from,
                    at: pos,
                }
            }
            Drag::Band {
                pane,
                graph,
                from,
                add,
                ..
            } => {
                self.drag = Drag::Band {
                    pane,
                    graph,
                    from,
                    at: pos,
                    add,
                }
            }
            Drag::Object { pane, graph } => self.object_drag(pane, graph, pos),
            Drag::Turn { graph, at, from } => self.drag_turn(graph, at, from, pos),
            Drag::Frame { .. } => self.drag_frame(pos),
            Drag::None => {}
        }
    }

    fn release(&mut self, pos: Point) {
        if matches!(self.drag, Drag::Wipe { .. }) {
            self.adjust_divider(pos)
        }
        if matches!(self.drag, Drag::LineWidth { .. }) {
            self.preview_width(pos)
        }
        if matches!(self.drag, Drag::ColumnEdge(_)) {
            self.drag_column_edge(pos)
        }
        self.drag_alpha(pos);
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        if matches!(drag, Drag::Picture) {
            self.drag_picture(pos);
            self.finish_picture();
        }
        match drag {
            Drag::LineWidth {
                row, key, value, ..
            } => self.finish_width(row, key, value),
            Drag::Alpha { target, value, .. } => self.finish_alpha(target, value),
            Drag::Handle { .. } => self.finish_handle(),
            Drag::ColumnEdge(e) => self.finish_column_edge(e),
            Drag::Columns {
                key, sheet, cols, ..
            } => self.drop_columns(key, sheet, &cols, pos),
            Drag::Object { .. } => self.object_release(),
            Drag::Frame { moved, .. } => self.ws.rearranged |= moved,
            Drag::Zoom {
                pane, graph, from, ..
            } => self.finish_zoom(pane, graph, from, pos),
            Drag::Pending {
                src: DragSrc::Tree { row },
                cmd,
                ..
            } => {
                self.open_from_project(row, cmd);
            }
            Drag::Moving {
                src: DragSrc::Tree { row },
                ..
            } if self.tree_drop(row, pos) => {}
            Drag::Moving {
                src: DragSrc::Tree { row },
                ..
            } if self.ws.desk_on() => self.drop_on_desk(row, pos),
            Drag::Moving { src, .. } => {
                let Some((pane, edge, _)) = self.drop_target(src, pos) else {
                    return;
                };
                let area = self.chrome().center;
                if let Some(why) = self.ws.split_refusal(area, pane, edge) {
                    self.sheet_warning = Some(why);
                    return;
                }
                match src {
                    DragSrc::Tab { pane: from, idx } => {
                        self.ws.move_tab(from, idx, pane, edge);
                    }
                    DragSrc::Tree { row } => {
                        // Dropped where it already is alone: nothing to split.
                        let alone = self.ws.panes[&pane].tabs == [row];
                        if !(alone && edge != Edge::Center) {
                            self.ws.split(pane, edge, row);
                        }
                    }
                }
            }
            Drag::Band {
                pane,
                graph,
                from,
                at,
                add,
            } => {
                if (at.x - from.x).abs() < 3.0 && (at.y - from.y).abs() < 3.0 {
                    return;
                }
                let views = self.pane_views();
                let Some(v) = views.iter().find(|v| v.id == pane) else {
                    return;
                };
                let Some(pl) = self.placement(pane, graph, v.parts.body) else {
                    return;
                };
                let (a, b) = (pl.to_page(from), pl.to_page(at));
                let r = Rect {
                    x: a.x.min(b.x),
                    y: a.y.min(b.y),
                    width: (a.x - b.x).abs(),
                    height: (a.y - b.y).abs(),
                };
                let g = &self.graphs[&graph];
                let hits = g.geom.points_in(r);
                if let Some(Window::Graph(gr)) = self.window(graph) {
                    let mut sel = self.sel.clone();
                    sel.select_points(gr, &g.geom, &hits, add);
                    self.sel = sel;
                    self.reveal = true;
                }
            }
            _ => {}
        }
    }

    fn hover_at(&mut self, pos: Point) -> Hover {
        let ch = self.chrome();
        if let Some(h) = self.menu_hover(pos) {
            self.menu_follow(h);
            return h;
        }
        if self.context_menu.is_some() || ch.shielded(pos) {
            return Hover::None;
        }
        if self.studio.traces.palette {
            return self
                .palette_target(pos)
                .map_or(Hover::None, Hover::PlotControl);
        }
        if let Some((tool, _)) = self.tool_at(pos) {
            return Hover::Tool(tool);
        }
        if self.show_warnings && layout::contains(ch.center, pos) {
            return self
                .report_hit(ch.center, pos)
                .map_or(Hover::None, Hover::Warning);
        }
        if self.page_mode() == crate::studio::Page::Compare && !layout::contains(ch.tree, pos) {
            return Hover::None;
        }
        if let Some(ins) = ch.inspector
            && layout::contains(ins, pos)
        {
            if let Some((cmd, _)) = self.panel_target(ins, pos) {
                return Hover::PlotControl(cmd);
            }
            if let Some(i) = self.analysis_at(pos) {
                return Hover::Analysis(i);
            }
            if self.plot_panel(ins).is_some() {
                return Hover::None;
            }
            if let Some(&(r, v)) = self
                .stat_hits
                .iter()
                .find(|(r, _)| layout::contains(*r, pos))
            {
                return Hover::Stat(r, v);
            }
            return self
                .fit_hover(self.detail_contents(ins), pos)
                .unwrap_or(Hover::None);
        }
        if let Some(&(r, h)) = self
            .report_hits
            .iter()
            .find(|(r, _)| layout::contains(*r, pos))
        {
            return Hover::Fit(h, r);
        }
        if layout::contains(ch.tree, pos) {
            return self
                .navigator(ch.tree)
                .hit(pos)
                .map_or(Hover::None, Hover::Tree);
        }
        if !layout::contains(ch.center, pos) || self.show_warnings {
            return Hover::None;
        }
        if let Some(d) = self.dock_at(pos) {
            return d.hit(pos).map_or(Hover::None, Hover::Dock);
        }
        if let Some(h) = self.desk_hover(pos) {
            return h;
        }
        let Some(v) = self.pane_at(pos) else {
            return Hover::None;
        };
        if let Some(i) = v.tabs.iter().position(|(_, r)| layout::contains(*r, pos)) {
            return Hover::Tab(v.id, i);
        }
        if v.badge.is_some_and(|b| layout::contains(b, pos)) {
            return Hover::Badge(v.id);
        }
        if let Some(t) = v.tab
            && let Some((_, end)) = self.handle_at(v.id, t, v.parts.body, pos)
        {
            return Hover::Handle(v.id, end);
        }
        if let Some((key, _, g)) = v.grid {
            let sy = self.scroll.get(&key).map_or(0.0, |s| s.1);
            if let Some(r) = g.row_at(pos, sy) {
                return Hover::Row(v.id, key.linked, r);
            }
        }
        match v.tab {
            Some(t) if layout::contains(v.parts.body, pos) => self
                .figure_hit(v.id, t, v.parts.body, pos)
                .map_or(Hover::None, |(h, _)| Hover::Figure(v.id, h)),
            _ => Hover::None,
        }
    }

    /// A press on the grid's scroll bar: the thumb is held, the track pages towards the
    /// press. Whether the bar took it.
    fn press_grid_bar(&mut self, area: Rect, pos: Point) -> bool {
        let max = self.ws.max_scroll(area);
        let Some(b) = crate::gridscroll::bar(area, self.ws.scroll, max) else {
            return false;
        };
        if !layout::contains(b.track, pos) {
            return false;
        }
        if pos.y >= b.thumb.y && pos.y < b.thumb.y + b.thumb.height {
            self.drag = Drag::GridBar {
                grab: pos.y - b.thumb.y,
            };
        } else {
            let page = crate::gridscroll::page(area);
            self.ws
                .scroll_by(area, if pos.y < b.thumb.y { -page } else { page });
            self.grid_jumped = true;
        }
        true
    }

    /// Scrolls what the gesture moves (`gridscroll.rs`, `docs/folders.md`). Its first moving
    /// event chooses ([`Viewer::scroll_target`]); the rest of the gesture, the glide after
    /// the fingers included, goes to the same target.
    fn scroll_by(&mut self, pos: Point, dx: f64, dy: f64, mods: Modifiers, phase: ScrollPhase) {
        let now = self.input_clock.unwrap_or_else(|| self.now());
        let latched = self.gesture.next(phase, mods, now);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        if self.search_scroll(pos, dy) {
            return;
        }
        let target = match latched {
            Some(t) => t,
            None => {
                let t = self.scroll_target(pos, dx, dy, mods);
                self.gesture.latch(t);
                t
            }
        };
        let center = self.chrome().center;
        match target {
            Target::Tree => self.tree_scroll -= dy,
            Target::Warnings => self.studio.report.scroll -= dy,
            Target::Inspector => self.panel_scroll(dy),
            Target::Dock => self.scroll_dock(dx, dy),
            Target::Nothing => {}
            Target::Grid => {
                self.ws.scroll_by(center, -dy);
            }
            Target::Zoom => {
                self.zoom_at(pos, (dy * 0.01).exp());
            }
            Target::Pan => {
                self.pan_at(pos, dx, dy);
            }
            Target::Note(pane) => {
                let max = self.note_max.get(&pane).copied().unwrap_or(f64::INFINITY);
                let s = self.report_scroll.entry(pane).or_insert(0.0);
                *s = (*s - dy).clamp(0.0, max);
            }
            Target::Sheet(key) => {
                let Some(g) = self.grid_under(key) else {
                    return;
                };
                let (mx, my) = g.max_scroll();
                let s = self.scroll.entry(key).or_insert((0.0, 0.0));
                *s = ((s.0 - dx).clamp(0.0, mx), (s.1 - dy).clamp(0.0, my));
            }
        }
    }

    /// The grid on screen under `key`.
    fn grid_under(&mut self, key: GridKey) -> Option<Grid> {
        self.pane_views()
            .into_iter()
            .find_map(|v| v.grid.filter(|(k, _, _)| *k == key).map(|(_, _, g)| g))
    }

    /// What a new scroll gesture at `pos` moves. While the grid of panes is taller than the
    /// work area: Option moves it anywhere; over a graph Cmd zooms, a graph the user zoomed
    /// into pans, a graph shown whole lets the grid move; a worksheet or note moves its
    /// content unless that is at its edge in the gesture's direction; everything else
    /// (gaps, tab bars, headers, empty panes) moves the grid. When the grid fits, every
    /// pane keeps its own scrolling.
    fn scroll_target(&mut self, pos: Point, dx: f64, dy: f64, mods: Modifiers) -> Target {
        let ch = self.chrome();
        if let Some(ins) = ch.inspector
            && layout::contains(ins, pos)
        {
            return Target::Inspector;
        }
        if layout::contains(ch.tree, pos) {
            return Target::Tree;
        }
        if ch.drawer.is_some() {
            return Target::Nothing;
        }
        if self.show_warnings && layout::contains(ch.center, pos) {
            return Target::Warnings;
        }
        if !layout::contains(ch.center, pos) {
            return Target::Nothing;
        }
        if self.page_mode() == crate::studio::Page::Compare {
            return Target::Nothing;
        }
        if self.dock_at(pos).is_some() {
            return Target::Dock;
        }
        if mods.alt {
            return Target::Grid;
        }
        let fits = self.ws.max_scroll(ch.center) <= 0.0;
        if let Some((pane, t, body)) = self.figure_under(pos)
            && self.rows[t].kind == Kind::Graph
        {
            return if mods.cmd {
                Target::Zoom
            } else if self.zoomed_in(pane, t, body) {
                Target::Pan
            } else {
                Target::Grid
            };
        }
        let views: Vec<PaneView> = self.pane_at(pos).into_iter().collect();
        for v in &views {
            if layout::contains(v.parts.body, pos)
                && v.tab.is_some_and(|t| self.rows[t].kind == Kind::Note)
            {
                let at = self.report_scroll.get(&v.id).copied().unwrap_or(0.0);
                let max = self.note_max.get(&v.id).copied().unwrap_or(0.0);
                return if fits || crate::gridscroll::can_move(at, max, dy) {
                    Target::Note(v.id)
                } else {
                    Target::Grid
                };
            }
        }
        for v in views {
            if let Some((key, _, g)) = v.grid {
                let area = Rect {
                    y: g.head.y,
                    height: g.body.y + g.body.height - g.head.y,
                    ..g.body
                };
                if layout::contains(area, pos) {
                    let (mx, my) = g.max_scroll();
                    let s = self.scroll.get(&key).copied().unwrap_or((0.0, 0.0));
                    let at = (s.0.clamp(0.0, mx), s.1.clamp(0.0, my));
                    return if fits || crate::gridscroll::can_move_2d(at, (mx, my), dx, dy) {
                        Target::Sheet(key)
                    } else {
                        Target::Grid
                    };
                }
            }
        }
        Target::Grid
    }

    /// Whether the user has zoomed the graph in `pane` past the size that shows it whole.
    fn zoomed_in(&self, pane: PaneId, t: usize, body: Rect) -> bool {
        let (Some(z), Some(g)) = (self.zooms.get(&(pane, t)), self.graphs.get(&t)) else {
            return false;
        };
        let fit = Placement::fit(g.width, g.height, body, layout::PAGE_MARGIN);
        z.scale > fit.scale * 1.001
    }

    /// Option-Page Up and Down page the grid of panes while no field takes keys.
    fn grid_page_key(&mut self, key: u16, mods: Modifiers) -> bool {
        use crate::gridscroll::{KEY_PAGE_DOWN, KEY_PAGE_UP};
        if !mods.alt || mods.cmd || mods.ctrl || (key != KEY_PAGE_UP && key != KEY_PAGE_DOWN) {
            return false;
        }
        if self.cell_edit.is_some() || self.field_mut().is_some() {
            return false;
        }
        let area = self.chrome().center;
        let page = crate::gridscroll::page(area);
        self.ws
            .scroll_by(area, if key == KEY_PAGE_UP { -page } else { page });
        self.grid_jumped = true;
        true
    }

    /// End pointer tracking without committing a live change, for both
    /// Escape and interruptions such as a second finger arriving.
    pub(crate) fn cancel_drag(&mut self) {
        match self.drag {
            Drag::Curves(_) => self.cancel_curves_drag(),
            Drag::Picture => self.images.picture.mark = None,
            Drag::Wipe { start, .. } => self.studio.compare.split = start,
            Drag::Object { .. } => self.cancel_object_drag(),
            Drag::Handle { .. } => self.revert_live(),
            Drag::Frame { pane, frame, .. } => {
                if let Some(d) = &mut self.ws.desk {
                    d.frames.insert(pane, frame);
                }
            }
            _ => {}
        }
        self.drag = Drag::None;
        self.studio.line_preview = None;
        self.studio.pressed_sample = None;
        self.hover = Hover::None;
        self.cursor = Cursor::Arrow;
    }

    fn key(&mut self, text: &str, key: u16, mods: Modifiers) -> Redraw {
        self.sheet_warning = None;
        if key == KEY_ESC && self.drag != Drag::None {
            self.cancel_drag();
            return Redraw::Yes;
        }
        if matches!(
            self.drag,
            Drag::LineWidth { .. } | Drag::Alpha { .. } | Drag::Wipe { .. }
        ) {
            return Redraw::Yes;
        }
        if self.context_menu.is_some() && self.menu_key(key, mods) {
            return Redraw::Yes;
        }
        if self.navigation_key(text, key, mods)
            || self.find_key(text, key, mods)
            || self.search_key(text, key, mods)
            || (!mods.cmd && !mods.ctrl && self.report_key(text, key, mods.shift))
            // A form of the selected axis comes before the tree, whose Return renames.
            || (self.axis_form_open() && self.fmt_key(text, key, mods))
            || self.tree_key(text, key, mods)
            || self.strip_key(text, key, mods)
            || self.analysis_key(text, key, mods)
            || self.style_key(text, key, mods)
            || self.fmt_key(text, key, mods)
            || self.curves_key(text, key, mods)
            || self.param_key(text, key, mods)
            || self.formula_key(text, key, mods)
            || self.form_key(text, key, mods)
            || self.edit_key(text, key, mods)
            || self.object_key(text, key, mods)
        {
            return Redraw::Yes;
        }
        if self.grid_page_key(key, mods) {
            return Redraw::Yes;
        }
        // Ctrl-Page Up and Down switch the sheet of the focused book (`sheettabs.rs`).
        if self.sheet_switch_key(key, mods) {
            return Redraw::Yes;
        }
        // Ctrl-Tab reaches the next pane even from a worksheet, where Tab moves the cell.
        if key == KEY_TAB && mods.ctrl {
            return self.cycle_pane(mods.shift);
        }
        if self.sheet_key(text, key, mods) || self.workspace_key(text, key, mods) {
            return Redraw::Yes;
        }
        let center = self.chrome().center;
        match key {
            KEY_Z if mods.cmd => self.undo(mods.shift),
            KEY_0 if !mods.alt && !mods.ctrl => self.fit_focused(),
            KEY_BACKSLASH if mods.cmd => {
                self.split_focused(if mods.shift {
                    Edge::Bottom
                } else {
                    Edge::Right
                });
            }
            KEY_LEFT | KEY_RIGHT | KEY_UP | KEY_DOWN if mods.cmd && mods.alt => {
                let edge = match key {
                    KEY_LEFT => Edge::Left,
                    KEY_RIGHT => Edge::Right,
                    KEY_UP => Edge::Top,
                    _ => Edge::Bottom,
                };
                self.ws.focus_towards(center, edge);
            }
            KEY_I if mods.cmd && mods.alt => self.toggle_inspector(),
            KEY_W if mods.cmd => self.close_focused_tab(),
            KEY_UP if !mods.cmd => {
                self.show_warnings = false;
                self.step(-1);
            }
            KEY_DOWN if !mods.cmd => {
                self.show_warnings = false;
                self.step(1);
            }
            KEY_TAB => return self.cycle_pane(mods.shift),
            KEY_ESC => {
                if self.refusal.is_some() || self.fit_refusal.is_some() {
                    self.refusal = None;
                    self.fit_refusal = None;
                } else if self.show_warnings {
                    self.show_warnings = false;
                } else if self.studio.traces.details && self.sel == Selection::None {
                    self.studio.traces.details = false;
                } else if self.sel != Selection::None {
                    self.sel = Selection::None;
                } else {
                    // Nothing to let go: a maximized pane stays (a double click on its tab
                    // shows the others), since Esc must not rearrange the window.
                    return Redraw::No;
                }
            }
            _ if text == "w" && !mods.cmd => {
                self.toggle_report();
            }
            _ => return Redraw::No,
        }
        Redraw::Yes
    }

    /// Handles one event at its target; `handle` (in `animview.rs`) wraps it with the
    /// transitions it starts. The window and the offscreen previews both come through there.
    pub fn handle_event(&mut self, event: Event) -> Redraw {
        if matches!(event, Event::PointerCancelled) {
            self.cancel_drag();
            return Redraw::Yes;
        }
        // What a step under way was made from stays as it is until it is in.
        if self.tree_running().is_some()
            && matches!(
                event,
                Event::MouseDown { .. }
                    | Event::KeyDown { .. }
                    | Event::Text(_)
                    | Event::Compose { .. }
                    | Event::Files(_)
            )
        {
            return Redraw::No;
        }
        if let Event::Files(paths) = &event
            && !self.import_open()
            && (self.newgraph.strip.is_none() && self.newgraph.figure.is_none())
            && !self.studio.guide
            && self.save.sheet.is_none()
            && !self.export_open()
        {
            self.open_import(paths.clone());
            return Redraw::Yes;
        }
        if let Some(r) = self.strip_event(&event) {
            return r;
        }
        if let Some(r) = self.import_sheet_event(&event) {
            return r;
        }
        if let Some(r) = self.export_sheet_event(&event) {
            return r;
        }
        if let Some(r) = self.save_sheet_event(&event) {
            return r;
        }
        if self.guide_event(&event) {
            return Redraw::Yes;
        }
        match event {
            Event::Resize(s) => {
                let before = self.chrome().center;
                self.size = s;
                self.studio.drawer = self.chrome().drawer;
                self.resize_focus();
                self.studio.reveal = true;
                let after = self.chrome().center;
                if (before.width, before.height) != (after.width, after.height) {
                    self.refit_folder();
                    if matches!(self.sel, Selection::Cells { .. }) {
                        self.reveal_cursor();
                    }
                }
                Redraw::Yes
            }
            Event::AppearanceChanged(a) => {
                self.system_dark = a == Appearance::Dark;
                Redraw::Yes
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                mods,
                clicks,
            } => {
                if self.context_menu.is_none()
                    && !self.studio.traces.palette
                    && self.chrome().drawer.is_none()
                {
                    // Hit-test before expiring the message. Otherwise the
                    // same press could edit a cell or select a point behind it.
                    if let Some(area) = self.toast_box().filter(|&b| layout::contains(b, pos)) {
                        self.activate_tool(crate::studio::Tool::Dismiss, area);
                        return Redraw::Yes;
                    }
                    if !self.show_warnings && self.source_bar_press(pos) {
                        return Redraw::Yes;
                    }
                }
                self.flash = None;
                self.sheet_warning = None;
                let before = self.sel.clone();
                self.press(pos, mods, clicks);
                self.sync_set_values();
                if self.sel != before {
                    self.follow_selection();
                }
                if let Some(c) = self.cursor_dragging() {
                    self.cursor = c;
                }
                self.persist_layout();
                Redraw::Yes
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Right,
                ..
            } => {
                self.sheet_warning = None;
                if self.context_menu.take().is_some()
                    || std::mem::take(&mut self.studio.traces.palette)
                    || self.shield_press(pos)
                {
                    return Redraw::Yes;
                }
                if self.cell_edit.is_some() {
                    self.commit_or_drop();
                }
                let before = self.sel.clone();
                self.open_context_menu(pos);
                if self.sel != before {
                    self.follow_selection();
                }
                Redraw::Yes
            }
            Event::MouseDrag {
                pos,
                button: MouseButton::Left,
                mods,
            } => {
                self.objs.shift = mods.shift;
                self.drag_to(pos);
                Redraw::Yes
            }
            Event::MouseUp {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let before = self.sel.clone();
                self.release(pos);
                if self.sel != before {
                    self.follow_selection();
                }
                self.hover = match self.hover_at(pos) {
                    // Closing a sheet or opening Source can put a different
                    // point under a stationary pointer. Inspect on a move.
                    Hover::Figure(_, Hit::Point(_)) => Hover::None,
                    other => other,
                };
                self.cursor = self.cursor_at(pos);
                self.persist_layout();
                Redraw::Yes
            }
            Event::MouseMove { pos, .. } => {
                let h = self.hover_at(pos);
                self.cursor = self.cursor_at(pos);
                if h == self.hover {
                    Redraw::No
                } else {
                    self.hover = h;
                    Redraw::Yes
                }
            }
            Event::Magnify { .. } | Event::Scroll { .. }
                if self.context_menu.is_some() || self.studio.traces.palette =>
            {
                Redraw::No
            }
            Event::Magnify { .. } if self.chrome().drawer.is_some() || self.show_warnings => {
                Redraw::No
            }
            Event::Magnify { pos, delta, .. } => {
                if self.zoom_at(pos, 1.0 + delta) {
                    Redraw::Yes
                } else {
                    Redraw::No
                }
            }
            Event::Scroll {
                pos,
                dx,
                dy,
                precise,
                mods,
                phase,
            } => {
                let k = if precise { 1.0 } else { 18.0 };
                self.scroll_by(pos, dx * k, dy * k, mods, phase);
                Redraw::Yes
            }
            Event::KeyDown {
                text, key, mods, ..
            } => {
                let r = self.key(&text, key, mods);
                self.persist_layout();
                r
            }
            Event::Text(text) => {
                if let Some(e) = self.field_mut() {
                    e.commit(&text);
                    return Redraw::Yes;
                }
                // A cell selected in the focused grid: typing starts there.
                if self.type_into_cell(&text) {
                    Redraw::Yes
                } else {
                    Redraw::No
                }
            }
            Event::Compose { text, selected } => {
                if self.field().is_none() && !text.is_empty() {
                    self.type_into_cell("");
                }
                match self.field_mut() {
                    Some(e) => {
                        e.compose(&text, selected);
                        Redraw::Yes
                    }
                    None => Redraw::No,
                }
            }
            _ => Redraw::No,
        }
    }
}

impl App for Viewer {
    fn accessibility_value(&self) -> String {
        self.describe_workspace().chars().take(900).collect()
    }
    fn drag_on_touch(&self, p: Point) -> bool {
        if self.show_warnings
            || self.studio.guide
            || self.context_menu.is_some()
            || self.studio.traces.palette
            || (self.newgraph.strip.is_some() || self.newgraph.figure.is_some())
            || self.export_open()
            || self.import_open()
            || self.save.sheet.is_some()
        {
            return false;
        }
        let ch = self.chrome();
        if let Some(ins) = ch.inspector
            && layout::contains(ins, p)
        {
            return matches!(
                self.panel_target(ins, p),
                Some((crate::inspector::Control::Width, _))
            );
        }
        if ch.drawer.is_none() && self.desk_handle(p) {
            return true;
        }
        ch.drawer.is_none()
            && self.studio.compare.slider
            && self
                .side_by_side(ch.center)
                .is_some_and(|s| layout::contains(s.page, p) || layout::contains(s.divider, p))
    }

    fn frame(&mut self, size: Size) -> Frame {
        self.size = size;
        self.paint()
    }

    fn window_frame(
        &mut self,
        size: Size,
        density: f64,
        available: &dyn Fn(u64) -> bool,
    ) -> (Frame, Vec<exodus_shell::Layer>) {
        let mut frame = self.frame(size);
        let m = &self.motion;
        let moving = matches!(self.drag, Drag::Frame { .. })
            || !m.off && (!m.panes.is_idle() || !m.slides.is_idle() || !m.inspector.is_idle());
        let layers = self
            .studio
            .pages
            .prepare(&mut frame, density, available, moving);
        (frame, layers)
    }

    fn event(&mut self, event: Event) -> Redraw {
        self.handle(event)
    }

    fn cursor(&self) -> Cursor {
        self.cursor
    }

    fn tooltip(&mut self, at: Point) -> Option<String> {
        self.tooltip_at(at)
    }

    fn title(&self) -> String {
        self.file.clone()
    }

    fn initial_size(&self) -> Size {
        Size {
            width: 1440.0,
            height: 900.0,
        }
    }

    fn menu_state(&mut self, action: Action) -> MenuState {
        self.menu_item(action)
    }

    fn perform(&mut self, action: Action, pasted: Option<&str>) -> Performed {
        if self.tree_running().is_some() {
            return Performed {
                redraw: Redraw::No,
                copied: None,
                copied_data: Vec::new(),
                close_window: false,
            };
        }
        let before = self.motion_before_action();
        let done = self.act(action, pasted);
        self.search_sync();
        self.motion_after(before);
        self.persist_layout();
        self.recovery_flush();
        done
    }

    fn animating(&self) -> bool {
        // Source files are looked at on events and when the application is activated, never
        // by a clock: an idle window does not wake.
        // A preview computed in the background is picked up by the frame clock.
        self.motion.animating()
            || self.analysis_pending()
            || self.curves.pending()
            || self.images.job.pending()
            || self.tree_running().is_some()
    }

    fn advance(&mut self, now: f64) -> Redraw {
        let moved = self.motion.tick(now);
        let stepped = self.tree_poll();
        // What a key press does once the step it asked for is in.
        if stepped {
            self.recovery_flush();
            self.ws.settle();
            self.search_sync();
            self.persist_layout();
        }
        let arrived = self.curves_poll() || stepped;
        let moved = self.analysis_poll() || moved;
        if moved || arrived {
            Redraw::Yes
        } else {
            Redraw::No
        }
    }

    fn text_field(&mut self) -> Option<Rect> {
        self.caret_box()
    }

    fn edited(&self) -> bool {
        Viewer::edited(self)
    }

    fn needs_asking(&self) -> bool {
        Viewer::needs_asking(self)
    }

    fn should_close(&mut self) -> bool {
        self.tree_wait();
        self.request_close()
    }

    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.save.requests)
    }

    fn project_delivered(&mut self, operation: u32, result: exodus_shell::Delivery) -> Redraw {
        let redraw = self.delivery_done(operation, result);
        self.recovery_flush();
        redraw
    }

    fn save_panel_done(&mut self, path: Option<PathBuf>, open: &[PathBuf]) -> Redraw {
        self.panel_done(path, open);
        self.recovery_flush();
        Redraw::Yes
    }
}

/// Windows: makes `.opj` and `.opju` open with this program for the current user (or takes
/// that back). Returns the exit code.
#[cfg(windows)]
pub fn register_file_types(on: bool) -> i32 {
    // `.ogg` and `.ogm` are also Ogg media; Exodus is not made their program.
    let exts: Vec<String> = EXTENSIONS
        .iter()
        .filter(|e| !exodus_opj::kinds::SHARED_EXTENSIONS.contains(e))
        .map(|e| e.to_string())
        .collect();
    let ok = if on {
        crate::platform::register_file_types("Exodus", &exts)
    } else {
        crate::platform::unregister_file_types("Exodus", &exts)
    };
    if ok {
        0
    } else {
        eprintln!("exodus: could not change the file type registration");
        1
    }
}

/// The graph the bundled sample opens on.
const SAMPLE_GRAPH: &str = "Graph15";

/// The file name extensions Exodus opens.
pub const EXTENSIONS: [&str; 8] = exodus_opj::kinds::EXTENSIONS;

/// A window of the running application: it keeps a crash journal (scripts and checks do not).
fn recoverable(mut v: Viewer) -> Viewer {
    if let Some(dir) = crate::platform::recovery_dir() {
        v.attach_recovery(dir);
    }
    v
}

fn open_recoverable(file: &str) -> Result<Viewer, String> {
    Viewer::open_with_layout(file).map(recoverable)
}

/// Opens each of `files` in a window of its own and runs until the last window is closed (or
/// the application quits). Files opened later (File > Open, Open Recent, the Finder, the Dock,
/// a drop on a window) get windows of their own. From a shell, a file that cannot be read
/// ends the process with its reason before any window opens; in the bundle with no file, the
/// welcome window opens. Returns the exit code.
pub fn open_files(files: &[&str]) -> i32 {
    let mut initial: Vec<(PathBuf, Box<dyn App>)> = Vec::new();
    for file in files {
        match open_recoverable(file) {
            Ok(mut v) => {
                v.load_prefs(crate::sheettools::prefs_path());
                initial.push((PathBuf::from(file), Box::new(v)))
            }
            Err(e) => {
                crate::platform::startup_error(&e);
                return 1;
            }
        }
    }
    // For checks that must not leave a window open.
    if let Some(secs) = std::env::var("EXODUS_QUIT_AFTER")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
    {
        quit_after(secs);
    }
    let docs = Documents {
        name: "Exodus".into(),
        extensions: EXTENSIONS.iter().map(|e| e.to_string()).collect(),
        import_extensions: crate::imageimport::EXTENSIONS
            .iter()
            .chain(exodus_import::EXTENSIONS.iter())
            .map(|e| e.to_string())
            .collect(),
        initial,
        welcome_if_empty: true,
    };
    let open = |target: exodus_shell::Open<'_>| -> Result<Box<dyn App>, String> {
        use exodus_shell::Open;
        Ok(match target {
            Open::File(p) => {
                let mut v = open_recoverable(&p.to_string_lossy())?;
                v.load_prefs(crate::sheettools::prefs_path());
                Box::new(v)
            }
            Open::Welcome => Box::new(crate::welcome::Home::new()),
            #[cfg(not(target_arch = "wasm32"))]
            Open::Example => Box::new(recoverable(Viewer::example(
                "Urbach.opju",
                include_bytes!("../../../web/example.opju").to_vec(),
            )?)),
            #[cfg(target_arch = "wasm32")]
            Open::Example => return Err("The browser supplies the example.".into()),
        })
    };
    match run_documents(docs, open) {
        Ok(()) => 0,
        Err(e) => {
            crate::platform::startup_error(&e.to_string());
            1
        }
    }
}

/// The reader's warnings as the warnings list shows them, one line per subject and message: a
/// warning given alike for several windows of one name (copies of a book or graph in other
/// folders) is one line that says how many, instead of the same line again and again.
pub fn warning_lines<'a>(
    warnings: impl IntoIterator<Item = (&'a str, &'a str, usize)>,
) -> Vec<String> {
    let mut seen: Vec<(&str, &str, usize, usize)> = Vec::new();
    for (subject, message, offset) in warnings {
        match seen.iter_mut().find(|e| e.0 == subject && e.1 == message) {
            Some(e) => e.3 += 1,
            None => seen.push((subject, message, offset, 1)),
        }
    }
    seen.into_iter()
        .map(|(subject, message, offset, n)| match n {
            1 => format!("{subject}: {message} (offset 0x{offset:x})"),
            n => format!("{subject} ({n} windows of this name): {message}"),
        })
        .collect()
}

impl Viewer {
    pub fn overview_warning(&self, v: &PaneView) -> Option<(usize, Rect)> {
        if !self.overview() || v.tabs.len() != 1 {
            return None;
        }
        let row = v.tab?;
        self.graph_issue(row)?;
        let b = v.parts.bar?;
        Some((
            row,
            crate::studio::rect(
                b.x + b.width - self.bar_controls() - 28.,
                b.y,
                26.,
                b.height,
            ),
        ))
    }

    /// The room the buttons take at the right of a title bar in the overview.
    pub(crate) fn bar_controls(&self) -> f64 {
        if self.ws.desk_on() { 60. } else { 35. }
    }

    /// Offer hover text only for controls that can receive the next press.
    pub fn tooltip_at(&mut self, pos: Point) -> Option<String> {
        if matches!(
            self.save.sheet,
            Some(crate::saveview::SaveSheet::Recovery(_))
        ) {
            return self.save_sheet_tip(pos);
        }
        if self.newgraph.figure.is_some() && self.context_menu.is_none() {
            return self.figure_tip(pos);
        }
        if self.context_menu.is_some()
            || self.drag != Drag::None
            || self.studio.guide
            || (self.newgraph.strip.is_some() || self.newgraph.figure.is_some())
            || self.import_open()
            || self.export_open()
            || self.save.sheet.is_some()
        {
            return None;
        }
        let chrome = self.chrome();
        if chrome.shielded(pos) {
            return None;
        }
        if !self.curves.hits.is_empty()
            && let Some(ins) = chrome.inspector
            && layout::contains(ins, pos)
            && let Some(t) = self.curves_tip(pos)
        {
            return Some(t);
        }
        if self.studio.traces.palette {
            return self.panel_description(self.palette_target(pos)?);
        }
        if let Some((tool, _)) = self.tool_at(pos) {
            return Some(self.tool_tip(tool));
        }
        if chrome.inspector.is_some_and(|r| layout::contains(r, pos))
            && let Some(tip) = self.analysis_tip(pos)
        {
            return Some(tip);
        }
        if let Some(ins) = chrome.inspector
            && layout::contains(ins, pos)
        {
            if self.page_mode() == crate::studio::Page::Compare {
                return None;
            }
            if self.plot_panel(ins).is_some() || self.panel_target(ins, pos).is_some() {
                return self.panel_tip(ins, pos);
            }
            let ins = self.detail_contents(ins);
            return self
                .finish_tooltip(pos)
                .or_else(|| self.heat_tooltip(ins, pos))
                .or_else(|| self.style_tooltip(ins, pos))
                .or_else(|| self.fmt_tooltip(ins, pos))
                .or_else(|| self.formula_tip(pos));
        }
        if self.show_warnings && layout::contains(chrome.center, pos) {
            return None;
        }
        if let Some(d) = self.dock_at(pos) {
            return self.dock_tip(&d, pos);
        }
        if let Some(tip) = self.finish_tooltip(pos) {
            return Some(tip);
        }
        if let Some(tip) = self.find_tooltip(pos) {
            return Some(tip);
        }
        if let Some(tip) = self.cell_tooltip(pos) {
            return Some(tip);
        }
        if let Some(tip) = self.search_tooltip(pos) {
            return Some(tip);
        }
        if layout::contains(chrome.tree, pos) {
            let nav = self.navigator(chrome.tree);
            let i = nav.hit(pos)?;
            let rr = nav.get(i)?;
            if let Some(a) = self.graph_issue(i)
                && pos.x >= rr.x + rr.width - 32.
            {
                return Some(a.explanation());
            }
            let current = self.ws.focused().current();
            let in_other = current != Some(i)
                && self.rows[i].is_window
                && self.ws.panes.values().any(|p| p.tabs.contains(&i));
            if in_other && pos.x >= rr.x + rr.width - layout::TREE_DOT_ZONE {
                return Some(layout::TREE_DOT_TIP.to_string());
            }
            if self.rows[i].is_window {
                return (!self.made_here(i)).then(|| self.window_tip(i));
            }
            let glyph = layout::tree_glyph(rr, self.rows[i].depth.saturating_sub(1));
            let x = crate::studio::mid(glyph).x;
            let name = &self.rows[i].text;
            let label = crate::paint::sans(name, 13., true, self.theme().text);
            return (pos.x < rr.x + rr.width - 36.
                && self.ui.width(&label) > rr.x + rr.width - x - 80.)
                .then(|| name.clone());
        }
        let v = self.pane_at(pos);
        if v.as_ref().is_none_or(|v| {
            let on = |r: Option<Rect>| r.is_some_and(|b| layout::contains(b, pos));
            !on(v.badge) && !on(self.overview_warning(v).map(|w| w.1))
        }) && let Some(tip) = self.desk_tip(pos)
        {
            return tip;
        }
        let v = v?;
        if let Some((i, b)) = self.overview_warning(&v)
            && layout::contains(b, pos)
        {
            return self.graph_issue(i).map(|a| a.explanation());
        }
        if v.badge.is_none_or(|b| !layout::contains(b, pos)) {
            if self.overview()
                && v.tabs.len() == 1
                && let Some(bar) = v.parts.bar
                && layout::contains(bar, pos)
            {
                let row = v.tab?;
                return Some(if !self.ws.desk_on() && pos.x > bar.x + bar.width - 34. {
                    format!("Focus on {}", self.row_labels(row).0)
                } else {
                    self.window_tip(row)
                });
            }
            if let Some((row, _)) = v.tabs.iter().find(|(_, b)| layout::contains(*b, pos)) {
                return Some(self.window_tip(*row));
            }
        }
        if let Some((key, sheet, g)) = v.grid.as_ref().map(|(k, s, g)| (*k, *s, g.clone()))
            && let Some(bar) = g.sheet_bar
            && layout::contains(bar, pos)
        {
            return self.sheet_tab_tip(key.book, sheet, bar, pos);
        }
        if let Some(tip) = self.origin_badge_tip(&v, pos) {
            return Some(tip);
        }
        let b = v.badge?;
        let t = v.tab?;
        if !layout::contains(b, pos) {
            return None;
        }
        let on = self.linked_x.contains(&t);
        Some(format!(
            "Link X, {}: while on, zooming or typing this graph's X range sets the X range of every other graph with the link on. Click to turn {}.",
            if on { "on" } else { "off" },
            if on { "off" } else { "on" },
        ))
    }
}

/// Splits a warning line into its subject, message and offset text.
pub fn split_warning(line: &str) -> (String, String, Option<String>) {
    let (rest, offset) = match line.rsplit_once(" (offset ") {
        Some((a, b)) if b.ends_with(')') => (a, Some(b.trim_end_matches(')').to_string())),
        _ => (line, None),
    };
    match rest.split_once(": ") {
        Some((subject, msg)) if !subject.contains(" made in Exodus") && subject.len() < 80 => {
            (subject.to_string(), msg.to_string(), offset)
        }
        _ => (String::new(), rest.to_string(), offset),
    }
}

#[cfg(test)]
mod warning_tests {
    #[test]
    fn a_warning_for_copies_of_one_window_is_one_line_with_a_count() {
        let w = "text may be in a double-byte code page";
        let lines = super::warning_lines([
            ("nativ0305", w, 0x10),
            ("Graph1", w, 0x20),
            ("Graph1", w, 0x30),
            ("Graph1", w, 0x40),
            ("Book1", "other", 0x50),
        ]);
        assert_eq!(
            lines,
            vec![
                format!("nativ0305: {w} (offset 0x10)"),
                format!("Graph1 (3 windows of this name): {w}"),
                "Book1: other (offset 0x50)".to_string(),
            ]
        );
    }
}
