//! What every platform layer shares: what an application implements ([`App`]) and what it is
//! told ([`Event`]), asks ([`Request`]) and is asked ([`Action`], [`MenuState`]), plus the menu
//! bar as data ([`menu`]). No AppKit or Win32 type appears here, and nothing is unsafe, so
//! `exodus-platform-mac` and `exodus-platform-win` offer the same trait and the application
//! never knows which one it runs on.

pub mod menu;

use exodus_scene::{Point, Rect, Scene};
use std::ops::Range;
use std::path::PathBuf;

/// A size in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// Where a scroll event stands in its gesture (`NSEvent.phase` and `momentumPhase`), so the
/// app can tell one swipe from the next and the fingers from the glide after them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollPhase {
    /// A wheel, or a device that reports no phases: gestures are told apart by pauses.
    #[default]
    None,
    /// The fingers touched down or started moving: a new gesture.
    Begin,
    /// The fingers move, rest or lift.
    Fingers,
    /// The glide after the fingers lifted.
    Momentum,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Command on the Mac, the Windows key elsewhere.
    pub cmd: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

/// Preferences for interface surfaces. These never change the contents
/// of a worksheet or the colours on a figure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayOptions {
    pub contrast: bool,
    pub opaque: bool,
}

/// Positions are in scene coordinates: points, origin top-left, y down.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    MouseDown {
        pos: Point,
        button: MouseButton,
        mods: Modifiers,
        /// 1 for a single click, 2 for a double click, and so on.
        clicks: u32,
    },
    /// The host lost pointer capture. Drop a drag without committing it.
    PointerCancelled,
    MouseUp {
        pos: Point,
        button: MouseButton,
        mods: Modifiers,
    },
    /// Moved with no button held.
    MouseMove {
        pos: Point,
        mods: Modifiers,
    },
    /// Moved with `button` held.
    MouseDrag {
        pos: Point,
        button: MouseButton,
        mods: Modifiers,
    },
    /// Wheel or trackpad scroll. `dx`/`dy` follow the system's scroll direction setting, so
    /// positive `dy` means the content should move down on screen. With `precise` (trackpad)
    /// they are in points, otherwise (wheel) in lines.
    Scroll {
        pos: Point,
        dx: f64,
        dy: f64,
        precise: bool,
        mods: Modifiers,
        phase: ScrollPhase,
    },
    /// Pinch. `delta` is the change of the scale factor since the last event (0.1 is +10 %).
    Magnify {
        pos: Point,
        delta: f64,
        mods: Modifiers,
    },
    KeyDown {
        /// The characters the key produced, empty for pure modifier or function keys.
        text: String,
        /// The hardware key code of the platform.
        key: u16,
        mods: Modifiers,
        repeat: bool,
    },
    /// Text the system's input methods committed while [`App::text_field`] answered a box:
    /// a typed character, the result of a dead key (Option-e e gives "\u{e9}"), a word from
    /// an input method, an emoji from the picker. Never control characters.
    Text(String),
    /// Text an input method is still composing, shown at the caret and underlined until a
    /// [`Event::Text`] replaces it. `selected` is the part the input method marks, in
    /// characters of `text`. An empty `text` ends the composition without committing.
    Compose {
        text: String,
        selected: Range<usize>,
    },
    /// The drawing area changed size.
    Resize(Size),
    AppearanceChanged(Appearance),
    DisplayOptionsChanged(DisplayOptions),
    /// The system's Reduce Motion setting: sent once when the window opens and again whenever
    /// it changes. While true, things should arrive at once instead of moving there.
    ReduceMotionChanged(bool),
    /// The application became the active one again (the person came back to it).
    Activated,
    /// Data files the person chose in File > Import... or dropped on the window, to import into
    /// this window's project (files the application opens as documents get windows instead).
    Files(Vec<PathBuf>),
}

/// The pointer's shape. The window shows what [`App::cursor`] answers after each event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    /// Something that acts on a click: a tab, a badge, a button.
    PointingHand,
    OpenHand,
    ClosedHand,
    /// Text that can be edited.
    IBeam,
    /// A divider between panes side by side, or a handle that moves sideways.
    ResizeLeftRight,
    /// A divider between stacked panes, or a handle that moves up and down.
    ResizeUpDown,
    Crosshair,
}

/// Which fonts a scene's text is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fonts {
    /// The fonts a document names: Helvetica for sans, Times, Menlo, Symbol. Figures use these,
    /// so the screen matches the export.
    #[default]
    Document,
    /// The system interface fonts: sans is the system UI font (bold is its semibold), mono the
    /// system monospaced font. Window chrome uses these.
    Interface,
}

/// One frame of a window: a scene whose text is interface text, except the items in
/// `document`, which keep the fonts of the document they come from (the figures).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub scene: Scene,
    /// Item index ranges drawn with [`Fonts::Document`], in increasing order.
    pub document: Vec<Range<usize>>,
}

impl Frame {
    pub fn fonts_of(&self, item: usize) -> Fonts {
        if self.document.iter().any(|r| r.contains(&item)) {
            Fonts::Document
        } else {
            Fonts::Interface
        }
    }
}

/// What an event handler asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redraw {
    Yes,
    No,
}

/// Maps a kept bitmap onto the scene: a point `p` of it is drawn at
/// `(p.x * sx + dx, p.y * sy + dy)`, in scene points. Axis-aligned on purpose: a change of an
/// axis range moves and stretches the plot along each axis and nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub sx: f64,
    pub sy: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Mapping {
    pub const IDENTITY: Mapping = Mapping {
        sx: 1.0,
        sy: 1.0,
        dx: 0.0,
        dy: 0.0,
    };
}

/// A part of a frame drawn into or from a bitmap the window keeps between frames. A heavy plot
/// is kept once, sharp, and while its axis range glides the kept bitmap is drawn stretched
/// instead of laying the plot out again for every frame; the frame after the glide draws it
/// sharp again.
///
/// A key stays kept while every frame names it (in either form); a frame that does not name it
/// lets it go. Ranges are item indices of the frame's scene, in increasing order and not
/// overlapping; clips pushed inside a range must be popped inside it.
#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    /// Draws `items` into a bitmap covering `clip` at the window's pixel density, keeps it under
    /// `key` (replacing what was kept), and draws the bitmap in the items' place.
    Keep {
        key: u64,
        items: Range<usize>,
        clip: Rect,
    },
    /// Draws the bitmap kept under `key` through `map`, clipped to `clip`, just before item `at`
    /// (the scene's item count draws it last). The frame need not contain the kept items.
    Reuse {
        key: u64,
        at: usize,
        clip: Rect,
        map: Mapping,
    },
}

impl Layer {
    pub fn key(&self) -> u64 {
        match self {
            Layer::Keep { key, .. } | Layer::Reuse { key, .. } => *key,
        }
    }
}

/// What a menu item asks of the window it acts on. The menu bar is native; what the items do
/// and whether they are enabled is the application's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Undo,
    Redo,
    Cut,
    Copy,
    /// The text on the pasteboard comes with it.
    Paste,
    SelectAll,
    ToggleInspector,
    /// File > Export Graph...: the export sheet for the focused graph.
    ExportGraph,
    /// Edit > Copy Graph: the focused graph as PDF and PNG on the pasteboard.
    CopyGraph,
    FitPage,
    ZoomIn,
    ZoomOut,
    /// Close the open tab; with none open, the window.
    CloseTab,
    /// Plot the selected worksheet columns.
    Plot,
    /// Save the document to its file.
    Save,
    /// Save the document to a file chosen in the save panel.
    SaveAs,
    /// Graph > Add Text: the next click on the page puts a text label there (the T key).
    AddText,
    /// Graph > Draw Line, Arrow, Rectangle, Ellipse: the next drag draws one (L, A, R, O).
    DrawLine,
    DrawArrow,
    DrawRectangle,
    DrawEllipse,
    /// Graph > Layer and Page: selects the layer, to move and size it and the page.
    LayerAndPage,
    /// Edit > Find: the project search field at the top of the sidebar (Cmd-F).
    Find,
    /// File > Export Sheet as CSV...: the focused sheet or its selection.
    ExportCsv,
    /// The same, tab separated.
    ExportTsv,
    /// Edit > Copy With Labels: the selected cells with their header rows.
    CopyWithLabels,
    /// Data > Sort: the sheet by the selected columns, or the selected rows.
    SortAscending,
    SortDescending,
    /// Edit > Find and Replace in Sheet, and Go to Row.
    FindInSheet,
    GoToRow,
    /// Data > Mask and Unmask: the selected cells or points.
    Mask,
    Unmask,
    /// Data > Fill Down, Fill Series, Remove Duplicate Rows.
    FillDown,
    FillSeries,
    RemoveDuplicates,
    Transpose,
    /// Data > Insert Sheet: an empty sheet in the workbook shown.
    InsertSheet,
    /// Analysis > Describe Columns: statistics of the selected columns in the inspector.
    Describe,
    /// Analysis > Compare Columns: tests on the selected columns in the inspector.
    Compare,
    /// Analysis > Quality Control: control charts and capability of the selected columns.
    Quality,
    /// Analysis > Process: smooth, differentiate and more, on a plot or a Y column.
    Process,
    /// Analysis > Peaks: baseline, peaks and their fit on the graph.
    Peaks,
    /// File > New Workbook, New Folder, New Note.
    NewWorkbook,
    NewFolder,
    NewNote,
    /// Edit > Rename, Duplicate, Delete: of the window or folder chosen in the tree.
    Rename,
    Duplicate,
    DeleteItem,
}

impl Action {
    pub const ALL: [Action; 48] = [
        Action::Undo,
        Action::Redo,
        Action::Cut,
        Action::Copy,
        Action::Paste,
        Action::SelectAll,
        Action::ToggleInspector,
        Action::ExportGraph,
        Action::CopyGraph,
        Action::FitPage,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::CloseTab,
        Action::Plot,
        Action::Save,
        Action::SaveAs,
        Action::AddText,
        Action::DrawLine,
        Action::DrawArrow,
        Action::DrawRectangle,
        Action::DrawEllipse,
        Action::LayerAndPage,
        Action::Find,
        Action::ExportCsv,
        Action::ExportTsv,
        Action::CopyWithLabels,
        Action::SortAscending,
        Action::SortDescending,
        Action::FindInSheet,
        Action::GoToRow,
        Action::Mask,
        Action::Unmask,
        Action::FillDown,
        Action::FillSeries,
        Action::RemoveDuplicates,
        Action::Transpose,
        Action::InsertSheet,
        Action::Describe,
        Action::Compare,
        Action::Quality,
        Action::Process,
        Action::Peaks,
        Action::NewWorkbook,
        Action::NewFolder,
        Action::NewNote,
        Action::Rename,
        Action::Duplicate,
        Action::DeleteItem,
    ];
}

/// How a menu item shows for an [`Action`] right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuState {
    pub enabled: bool,
    /// Replaces the item's title ("Undo X range of 2 linked graphs").
    pub title: Option<String>,
    /// A check mark beside the item.
    pub checked: bool,
}

/// What performing an [`Action`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Performed {
    pub redraw: Redraw,
    /// Text for the pasteboard (Copy, Cut).
    pub copied: Option<String>,
    /// Typed data for the pasteboard (type identifier, bytes), replacing it: Copy Graph.
    pub copied_data: Vec<(&'static str, Vec<u8>)>,
    /// The window should close (Close Tab with no tab open).
    pub close_window: bool,
}

impl Performed {
    pub const NOTHING: Performed = Performed {
        redraw: Redraw::No,
        copied: None,
        copied_data: Vec::new(),
        close_window: false,
    };

    pub fn redraw() -> Performed {
        Performed {
            redraw: Redraw::Yes,
            ..Performed::NOTHING
        }
    }
}

/// Which application a document host should create. A bundled example has no
/// backing path and cannot collide with a real file of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open<'a> {
    Welcome,
    Example,
    File(&'a std::path::Path),
}

/// What an application asks of its window besides a redraw. The window collects them with
/// [`App::requests`] after every event, menu action and answer it passes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    OpenPanel,
    OpenExample,
    /// Close the window now: what it held is saved, or the person chose not to save it.
    Close,
    /// The close or quit that [`App::should_close`] held up is called off.
    KeepOpen,
    /// Ask where to save, in the native save panel, offering only files ending in
    /// `extension`. The answer comes back through [`App::save_panel_done`].
    SavePanel {
        directory: Option<PathBuf>,
        name: String,
        extension: String,
    },
    /// The window's document is now the file at this path (after Save As).
    Moved(PathBuf),
    /// A double click on the application's own title strip: the platform does what the person
    /// chose in System Settings ("Double-click a window's title bar to"), see
    /// [`TitleDoubleClick`]. The full-size content view takes the click before AppKit's
    /// title bar sees it, so the application asks for it.
    TitleDoubleClick,
    /// A press on the title strip that is not a double click: the window follows the pointer
    /// until the button is up (`performWindowDragWithEvent:` with the press that asked).
    WindowDrag,
    /// Carry out a menu action as if its menu bar item had been chosen: the pasteboard is read
    /// for Paste and written with what Copy, Cut and Copy Graph made. The application's own
    /// context menus ask for Cut, Copy, Paste and Copy Graph this way, so they run the code of
    /// the menu bar item and nothing else.
    Perform(Action),
    /// Put this text on the pasteboard.
    CopyText(String),
}

/// What a double click on the title bar does, from the two global defaults
/// `AppleActionOnDoubleClick` (text: "Maximize", "Minimize", "None", also "Fill" on newer
/// systems) and, on older systems, `AppleMiniaturizeOnDoubleClick` (bool).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleDoubleClick {
    Zoom,
    Miniaturize,
    Nothing,
}

impl TitleDoubleClick {
    /// The text wins; the bool counts only when the text is absent; neither means zoom, as on
    /// a fresh system. A text this code does not know zooms too.
    pub fn from_defaults(action: Option<&str>, miniaturize: Option<bool>) -> TitleDoubleClick {
        match action {
            Some("Minimize") => TitleDoubleClick::Miniaturize,
            Some("None") => TitleDoubleClick::Nothing,
            Some(_) => TitleDoubleClick::Zoom,
            None if miniaturize == Some(true) => TitleDoubleClick::Miniaturize,
            None => TitleDoubleClick::Zoom,
        }
    }
}

/// Destination of a verified project handed to an asynchronous host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ProjectTarget {
    Original,
    SaveAs,
    /// A download which cannot replace the original, including partial copies.
    Download,
    /// Choose a distinct destination and continue editing that copy.
    Copy,
}

/// Only Written confirms the bytes have reached the chosen file and its stream closed.
#[derive(Debug)]
pub enum Delivery {
    Written(String),
    Downloaded(String),
    Cancelled,
    Failed(String),
}

pub trait App {
    /// A short, human-readable description of the current selection or
    /// keyboard target, independent of animated geometry and pointer hover.
    fn accessibility_value(&self) -> String {
        String::new()
    }
    /// A horizontal touch drag here moves a control. Elsewhere a swipe scrolls.
    fn drag_on_touch(&self, _pos: exodus_scene::Point) -> bool {
        false
    }

    fn project_delivered(&mut self, _operation: u32, _result: Delivery) -> Redraw {
        Redraw::No
    }

    /// The frame for a drawing area of `size` points. Called for every redraw.
    fn frame(&mut self, size: Size) -> Frame;
    fn event(&mut self, event: Event) -> Redraw;
    /// The pointer shape to show now; asked after every event.
    fn cursor(&self) -> Cursor {
        Cursor::Arrow
    }
    /// The tooltip for the point `at` of the window, in points from its top left corner; asked
    /// when the pointer rests there.
    fn tooltip(&mut self, _at: exodus_scene::Point) -> Option<String> {
        None
    }
    fn title(&self) -> String {
        "Exodus".to_string()
    }
    fn initial_size(&self) -> Size {
        Size {
            width: 900.0,
            height: 600.0,
        }
    }
    /// How the menu item of `action` shows now. Asked each time a menu opens and before a key
    /// equivalent fires.
    fn menu_state(&mut self, _action: Action) -> MenuState {
        MenuState::default()
    }
    /// Carries out `action`; `pasted` is the pasteboard's text for [`Action::Paste`].
    fn perform(&mut self, _action: Action, _pasted: Option<&str>) -> Performed {
        Performed::NOTHING
    }
    /// While a text field has the keyboard: where its caret (or the text being composed)
    /// sits, in scene coordinates. Keys then go through the system's input methods and arrive
    /// as [`Event::Text`] and [`Event::Compose`]; the candidate window opens below this box.
    fn text_field(&mut self) -> Option<Rect> {
        None
    }
    /// Whether something on screen is still on its way to where it belongs. While this answers
    /// true the window calls [`App::advance`] once per display refresh; when it answers false
    /// the clock stops and costs nothing until it answers true again. Asked after every event,
    /// menu action, frame tick and draw.
    fn animating(&self) -> bool {
        false
    }
    /// One display frame while [`App::animating`]: `now` is the time this frame reaches the
    /// screen, in seconds of [`media_time`](crate::media_time). Animations are measured on it,
    /// not on the wall clock.
    fn advance(&mut self, _now: f64) -> Redraw {
        Redraw::No
    }
    /// Interactive drawing can reuse bitmaps backed by the window.
    /// Offscreen readers of `frame` always get the full scene.
    fn window_frame(
        &mut self,
        size: Size,
        _density: f64,
        _available: &dyn Fn(u64) -> bool,
    ) -> (Frame, Vec<Layer>) {
        (self.frame(size), self.layers())
    }
    /// Which parts of the frame just made are drawn into or from kept bitmaps. Asked right
    /// after every [`App::frame`].
    fn layers(&mut self) -> Vec<Layer> {
        Vec::new()
    }
    /// Whether the document has changes its file does not hold: the close button shows its
    /// dot. Asked after every event and menu action.
    fn edited(&self) -> bool {
        false
    }
    /// Whether closing now would lose something, so [`App::should_close`] would ask: unsaved
    /// changes, a field being typed into, changes that last only for the session. Quitting
    /// asks each window that answers true. Defaults to [`App::edited`].
    fn needs_asking(&self) -> bool {
        self.edited()
    }
    /// The window is about to close (its close button, Close Window, quitting). `true` lets it
    /// close; `false` keeps it open while the application asks the person, and a later
    /// [`Request::Close`] or [`Request::KeepOpen`] says how that ended.
    fn should_close(&mut self) -> bool {
        true
    }
    /// What the application asks of the window now; each request is handed over once.
    fn requests(&mut self) -> Vec<Request> {
        Vec::new()
    }
    /// The save panel asked for by [`Request::SavePanel`] closed: the file chosen, or `None`
    /// when it was cancelled. `open` names the files the other windows show.
    fn save_panel_done(&mut self, _path: Option<PathBuf>, _open: &[PathBuf]) -> Redraw {
        Redraw::No
    }
}

#[cfg(test)]
mod title_tests {
    use super::TitleDoubleClick::{self, *};

    #[test]
    fn the_double_click_setting_maps_to_what_it_does() {
        let f = TitleDoubleClick::from_defaults;
        assert_eq!(f(Some("Maximize"), None), Zoom);
        assert_eq!(f(Some("Fill"), None), Zoom);
        assert_eq!(f(Some("Minimize"), None), Miniaturize);
        assert_eq!(f(Some("None"), None), Nothing);
        // Missing means the system default.
        assert_eq!(f(None, None), Zoom);
        // The old bool counts only without the text.
        assert_eq!(f(None, Some(true)), Miniaturize);
        assert_eq!(f(None, Some(false)), Zoom);
        assert_eq!(f(Some("Maximize"), Some(true)), Zoom);
        assert_eq!(f(Some("None"), Some(true)), Nothing);
        assert_eq!(f(Some("Minimize"), Some(false)), Miniaturize);
    }
}
