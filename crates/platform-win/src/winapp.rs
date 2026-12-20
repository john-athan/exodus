//! The public way in: [`run`] and [`run_documents`], an [`App`] adapted to a window.

use crate::Error;
use crate::ffi::{self, Target};
use crate::gfx::{self, LayerCache};
use crate::window::{self, Host, Launch, Opener};
use exodus_scene::{Point, Rect};
use exodus_shell::{Action, App, Cursor, Event, MenuState, Performed, Redraw, Request, Size};
use std::path::PathBuf;

struct Adapter {
    app: Box<dyn App>,
    layers: LayerCache,
}

impl Adapter {
    fn new(app: Box<dyn App>) -> Adapter {
        Adapter {
            app,
            layers: LayerCache::new(),
        }
    }
}

impl Host for Adapter {
    fn title(&self) -> String {
        self.app.title()
    }
    fn initial_size(&self) -> Size {
        self.app.initial_size()
    }
    fn draw(&mut self, target: &Target, size: Size) {
        let (frame, layers) = self
            .app
            .window_frame(size, target.device_scale(), &|k| self.layers.contains(k));
        if let Err(e) = gfx::draw_frame_layers(&frame, &layers, &mut self.layers, target, size) {
            self.layers = LayerCache::new();
            eprintln!("exodus: cannot draw scene: {e}");
        }
    }
    fn device_lost(&mut self) {
        self.layers = LayerCache::new();
    }
    fn event(&mut self, event: Event) -> bool {
        self.app.event(event) == Redraw::Yes
    }
    fn cursor(&self) -> Cursor {
        self.app.cursor()
    }
    fn menu_state(&mut self, action: Action) -> MenuState {
        self.app.menu_state(action)
    }
    fn perform(&mut self, action: Action, pasted: Option<&str>) -> Performed {
        self.app.perform(action, pasted)
    }
    fn text_field(&mut self) -> Option<Rect> {
        self.app.text_field()
    }
    fn tooltip(&mut self, at: Point) -> Option<String> {
        self.app.tooltip(at)
    }
    fn animating(&self) -> bool {
        self.app.animating()
    }
    fn advance(&mut self, now: f64) -> bool {
        self.app.advance(now) == Redraw::Yes
    }
    fn edited(&self) -> bool {
        self.app.edited()
    }
    fn needs_asking(&self) -> bool {
        self.app.needs_asking()
    }
    fn should_close(&mut self) -> bool {
        self.app.should_close()
    }
    fn requests(&mut self) -> Vec<Request> {
        self.app.requests()
    }
    fn save_panel_done(&mut self, path: Option<PathBuf>, open: &[PathBuf]) -> bool {
        self.app.save_panel_done(path, open) == Redraw::Yes
    }
}

/// Opens a window for `app` and runs the message loop on the calling thread, which must be the
/// main thread. Closing the last window ends the process.
pub fn run(app: impl App + 'static) -> Result<(), Error> {
    let launch = Launch {
        name: app.title(),
        extensions: Vec::new(),
        import_extensions: Vec::new(),
        welcome_if_empty: false,
    };
    window::run(
        launch,
        None,
        vec![(None, Box::new(Adapter::new(Box::new(app))))],
    )
}

/// How a document application starts: see [`run_documents`].
pub struct Documents {
    /// The application's name in its menus and dialogs.
    pub name: String,
    /// File name extensions it opens, lower case without the dot.
    pub extensions: Vec<String>,
    /// File name extensions of data files it imports (lower case without the dot): File >
    /// Import... offers these, and they are taken when dropped on a window as [`Event::Files`].
    pub import_extensions: Vec<String>,
    /// Documents already opened, each with its file, one window each.
    pub initial: Vec<(PathBuf, Box<dyn App>)>,
    /// Shows the welcome window when the launch opened no window (a start from Explorer).
    pub welcome_if_empty: bool,
}

/// Runs a document application: one window per open file. `open` makes the application of a
/// file opened later, from File > Open, Open Recent, a file dropped on a window or the command
/// line; when it fails, its text is shown in a message box. A file already open brings its
/// window forward. Runs on the main thread until the application quits.
pub fn run_documents(
    docs: Documents,
    mut open: impl FnMut(exodus_shell::Open<'_>) -> Result<Box<dyn App>, String> + 'static,
) -> Result<(), Error> {
    let launch = Launch {
        name: docs.name,
        extensions: docs.extensions,
        import_extensions: docs.import_extensions,
        welcome_if_empty: docs.welcome_if_empty,
    };
    let opener: Opener =
        Box::new(move |p| open(p).map(|a| Box::new(Adapter::new(a)) as Box<dyn Host>));
    let initial = docs
        .initial
        .into_iter()
        .map(|(p, a)| (Some(p), Box::new(Adapter::new(a)) as Box<dyn Host>))
        .collect();
    window::run(launch, Some(opener), initial)
}

/// Registers `extensions` (without dots) to open with this program for the current user: a
/// per-user registry step that needs no administrator rights. `false` if any key failed.
pub fn register_file_types(name: &str, extensions: &[String]) -> bool {
    let Some(exe) = ffi::module_path() else {
        return false;
    };
    ffi::register_file_types(
        &exe,
        &format!("{name}.Project"),
        &format!("{name} project"),
        extensions,
    )
}

/// Removes what [`register_file_types`] wrote.
pub fn unregister_file_types(name: &str, extensions: &[String]) -> bool {
    ffi::unregister_file_types(&format!("{name}.Project"), extensions)
}
