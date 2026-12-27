//! The macOS platform layer of exodus: draws a [`Scene`](exodus_scene::Scene) with
//! CoreGraphics and CoreText, measures text with the same fonts, renders offscreen to pixels or
//! PNG, and runs a native window that reports input.
//!
//! Nothing here is public that mentions AppKit. An application implements [`App`] (defined in
//! `exodus-shell`, which `exodus-platform-win` shares).
#![cfg(target_os = "macos")]
#![deny(unsafe_code)]

mod app;
mod decode;
mod draw;
#[allow(unsafe_code)]
mod ffi;
mod menu;
mod render;
mod text;

use std::fmt;
use std::path::PathBuf;

pub use app::{
    Action, App, Appearance, Cursor, Event, Fonts, Frame, Layer, Mapping, MenuState, Modifiers,
    MouseButton, Performed, Redraw, Request, ScrollPhase, Size, TitleDoubleClick,
};
pub use decode::{Decoded, decode_image, decode_preview};
pub use draw::LayerCache;
pub use exodus_shell as shell;
pub use ffi::{media_time, reduce_motion};
pub use menu::menu_outline;
pub use render::{
    Image, Raster, render_frame_png, render_layers_rgba, render_pdf, render_png, render_raster,
    render_rgba,
};
pub use text::CoreTextMetrics;

#[derive(Debug)]
pub enum Error {
    /// Scene size times scale is not between 1 and 16384 pixels per side.
    InvalidSize { width: f64, height: f64, scale: f64 },
    /// A coordinate the scene gave is NaN or infinite.
    NonFinite(&'static str),
    /// `PopClip` without `PushClip`, or `PushClip` never popped.
    UnbalancedClip,
    /// A system call returned null or failed.
    Platform(&'static str),
    /// A [`Layer`] that cannot be drawn as asked: ranges outside the scene or overlapping, or a
    /// reuse of a key nothing kept.
    InvalidLayer(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidSize {
                width,
                height,
                scale,
            } => write!(
                f,
                "cannot render {width} x {height} points at scale {scale}"
            ),
            Error::NonFinite(what) => write!(f, "{what} is not a finite number"),
            Error::UnbalancedClip => write!(f, "PushClip and PopClip do not match"),
            Error::Platform(call) => write!(f, "system call failed: {call}"),
            Error::InvalidLayer(why) => write!(f, "invalid layer: {why}"),
        }
    }
}

impl std::error::Error for Error {}

struct Adapter {
    app: Box<dyn App>,
    cursor: Cursor,
    layers: LayerCache,
}

impl Adapter {
    fn new(app: Box<dyn App>) -> Adapter {
        Adapter {
            app,
            cursor: Cursor::Arrow,
            layers: LayerCache::new(),
        }
    }

    fn update_cursor(&mut self) {
        let c = self.app.cursor();
        if c != self.cursor {
            self.cursor = c;
            ffi::set_cursor(c);
        }
    }
}

impl ffi::Host for Adapter {
    fn accessibility_value(&self) -> String {
        self.app.accessibility_value()
    }
    fn title(&self) -> String {
        self.app.title()
    }
    fn initial_size(&self) -> Size {
        self.app.initial_size()
    }
    fn draw(&mut self, ctx: &ffi::Context<'_>, size: Size) {
        let (frame, layers) = self
            .app
            .window_frame(size, ctx.device_scale(), &|k| self.layers.contains(k));
        // AppKit's context is y up and in points; flip once so the scene's y runs down.
        ctx.save();
        ctx.translate(0.0, size.height);
        ctx.scale(1.0, -1.0);
        if let Err(e) = draw::draw_frame_layers(&frame, &layers, &mut self.layers, ctx, size) {
            self.layers = LayerCache::new();
            eprintln!("exodus: cannot draw scene: {e}");
        }
        ctx.restore();
    }
    fn event(&mut self, event: Event) -> bool {
        let redraw = self.app.event(event) == Redraw::Yes;
        self.update_cursor();
        redraw
    }
    fn menu_state(&mut self, action: Action) -> MenuState {
        self.app.menu_state(action)
    }
    fn perform(&mut self, action: Action, pasted: Option<&str>) -> Performed {
        let done = self.app.perform(action, pasted);
        self.update_cursor();
        done
    }
    fn text_field(&mut self) -> Option<exodus_scene::Rect> {
        self.app.text_field()
    }
    fn tooltip(&mut self, at: exodus_scene::Point) -> Option<String> {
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
        let r = self.app.requests();
        self.update_cursor();
        r
    }
    fn save_panel_done(&mut self, path: Option<PathBuf>, open: &[PathBuf]) -> bool {
        let redraw = self.app.save_panel_done(path, open) == Redraw::Yes;
        self.update_cursor();
        redraw
    }
}

/// Opens a window for `app` and runs the event loop on the calling thread, which must be the
/// main thread. Cmd-Q or closing the last window ends the process, so this does not return in
/// practice.
pub fn run(app: impl App + 'static) -> Result<(), Error> {
    let launch = ffi::Launch {
        name: app.title(),
        extensions: Vec::new(),
        import_extensions: Vec::new(),
        welcome_if_empty: false,
    };
    ffi::run(
        launch,
        None,
        vec![(None, Box::new(Adapter::new(Box::new(app))))],
    )
}

/// How a document application starts: see [`run_documents`].
pub struct Documents {
    /// The application's name in its menus ("Quit Exodus").
    pub name: String,
    /// File name extensions it opens, lower case without the dot.
    pub extensions: Vec<String>,
    /// File name extensions of data files it imports (lower case without the dot): File >
    /// Import... offers these, and they are taken when dropped on a window as [`Event::Files`].
    pub import_extensions: Vec<String>,
    /// Documents already opened, each with its file, one window each.
    pub initial: Vec<(PathBuf, Box<dyn App>)>,
    /// Shows the welcome window when the launch opened no window (a start from the Finder).
    pub welcome_if_empty: bool,
}

/// Runs a document application: one window per open file. `open` makes the application of a
/// file opened later, from File > Open, Open Recent, the Finder, the Dock icon or a file
/// dropped on a window; when it fails, its text is shown in an alert. A file already open
/// brings its window forward. Runs on the main thread until the application quits.
pub fn run_documents(
    docs: Documents,
    mut open: impl FnMut(exodus_shell::Open<'_>) -> Result<Box<dyn App>, String> + 'static,
) -> Result<(), Error> {
    let launch = ffi::Launch {
        name: docs.name,
        extensions: docs.extensions,
        import_extensions: docs.import_extensions,
        welcome_if_empty: docs.welcome_if_empty,
    };
    let opener: ffi::Opener =
        Box::new(move |p| open(p).map(|a| Box::new(Adapter::new(a)) as Box<dyn ffi::Host>));
    let initial = docs
        .initial
        .into_iter()
        .map(|(p, a)| (Some(p), Box::new(Adapter::new(a)) as Box<dyn ffi::Host>))
        .collect();
    ffi::run(launch, Some(opener), initial)
}

/// Makes the process quit `seconds` after the loop starts. For demos and checks that must not
/// leave a window open. Call it before [`run`].
pub fn quit_after(seconds: f64) {
    ffi::quit_after(seconds);
}
