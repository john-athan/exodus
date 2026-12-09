//! The web platform layer of exodus: the application compiled to WebAssembly and run in a
//! page. The page (`web/exodus.js`) owns everything the browser owns (events, the canvas,
//! fonts, files, the clipboard) and calls the exports in `ffi`; this crate turns those calls
//! into the shell's [`Event`]s, and a [`Frame`] into calls on the page's Canvas 2D context.
//!
//! Same names as `exodus-platform-mac` and `exodus-platform-win`, so the application has one
//! code path. Nothing is sent anywhere: the crate has no network code, and the page's
//! content security policy forbids it.
//!
//! The modules that need no browser (drawing walk, text layout, shortcuts, PNG) compile
//! everywhere, so their tests run on any machine; the rest is `cfg(target_arch = "wasm32")`,
//! and every `unsafe` is in `ffi`.
#![deny(unsafe_code)]
// Off the web only the tests use the pure modules.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
// Reading 4 bytes a pixel is what these loops say; `as_chunks` would not.
#![allow(clippy::chunks_exact_to_as_chunks)]

mod draw;
mod keys;
mod png;
mod text;

#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)]
mod ffi;
#[cfg(target_arch = "wasm32")]
mod host;

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Scene size times scale is not between 1 and 16384 pixels per side.
    InvalidSize { width: f64, height: f64, scale: f64 },
    /// A coordinate the scene gave is NaN or infinite.
    NonFinite(&'static str),
    /// `PopClip` without `PushClip`, or `PushClip` never popped.
    UnbalancedClip,
    /// The page failed a call.
    Platform(&'static str),
    /// A kept layer that cannot be drawn as asked.
    InvalidLayer(&'static str),
    /// Something a browser cannot do (PDF, TIFF).
    Unsupported(&'static str),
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
            Error::Platform(call) => write!(f, "the page failed: {call}"),
            Error::InvalidLayer(why) => write!(f, "invalid layer: {why}"),
            Error::Unsupported(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for Error {}

pub use exodus_shell as shell;
pub use exodus_shell::{
    Action, App, Appearance, Cursor, Event, Fonts, Frame, Layer, Mapping, MenuState, Modifiers,
    MouseButton, Performed, Redraw, Request, ScrollPhase, Size,
};

/// A picture as pixels.
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// 8-bit RGBA, straight alpha, rows from the top.
    pub rgba: Vec<u8>,
}

/// A raster file format for [`render_raster`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raster {
    Png,
    Tiff,
}

/// How a document application starts: see [`run_documents`].
pub struct Documents {
    pub name: String,
    pub extensions: Vec<String>,
    pub import_extensions: Vec<String>,
    /// Documents already opened; the first is shown. Empty: the opener's empty name.
    pub initial: Vec<(std::path::PathBuf, Box<dyn App>)>,
    pub panel_if_empty: bool,
}

#[cfg(target_arch = "wasm32")]
mod api {
    use super::*;
    use exodus_scene::{Scene, TextMetrics, TextRun};
    use std::path::Path;

    /// Measures with the browser's fonts, so layout and pixels agree. `new` is the document's
    /// fonts (figures), `interface` the system interface fonts (window chrome).
    #[derive(Clone, Copy, Debug)]
    pub struct WebMetrics {
        fonts: Fonts,
    }

    impl Default for WebMetrics {
        fn default() -> Self {
            WebMetrics::new()
        }
    }

    impl WebMetrics {
        pub fn new() -> WebMetrics {
            WebMetrics {
                fonts: Fonts::Document,
            }
        }
        pub fn interface() -> WebMetrics {
            WebMetrics {
                fonts: Fonts::Interface,
            }
        }
        fn m(&self) -> text::Metrics<impl Fn(&str, u32, f64) -> text::Measured> {
            text::Metrics {
                fonts: self.fonts,
                measure: cached,
            }
        }
    }

    type Key = (u32, u64, String);
    thread_local! {
        static MEASURED: std::cell::RefCell<std::collections::HashMap<Key, text::Measured>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }

    /// The page's measure, remembered: the chrome asks for the same few hundred strings
    /// every frame.
    fn cached(t: &str, face: u32, size: f64) -> text::Measured {
        let key = (face, size.to_bits(), t.to_string());
        if let Some(m) = MEASURED.with(|c| c.borrow().get(&key).copied()) {
            return m;
        }
        let m = ffi::measure_text(t, face, size);
        MEASURED.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() >= 8192 {
                c.clear();
            }
            c.insert(key, m);
        });
        m
    }

    impl TextMetrics for WebMetrics {
        fn width(&self, run: &TextRun) -> f64 {
            self.m().width(run)
        }
        fn ascent(&self, run: &TextRun) -> f64 {
            self.m().ascent(run)
        }
        fn descent(&self, run: &TextRun) -> f64 {
            self.m().descent(run)
        }
    }

    pub fn media_time() -> f64 {
        ffi::media_time()
    }

    /// The page closes with the tab; nothing to schedule.
    pub fn quit_after(_seconds: f64) {}

    /// Starts the application in the page and returns: the page drives it. `open` gets a
    /// file's name (the empty name for the application with no file) and finds its bytes
    /// with [`take_file`].
    pub fn run_documents(
        mut docs: Documents,
        mut open: impl FnMut(&Path) -> Result<Box<dyn App>, String> + 'static,
    ) -> Result<(), Error> {
        let first = if docs.initial.is_empty() {
            open(Path::new("")).map_err(|_| Error::Platform("no first window"))?
        } else {
            docs.initial.remove(0).1
        };
        host::start(first, open);
        Ok(())
    }

    pub use host::take_file;

    pub fn render_rgba(scene: &Scene, scale: f64) -> Result<Image, Error> {
        host::render_rgba(scene, scale)
    }

    pub fn render_png(scene: &Scene, scale: f64) -> Result<Vec<u8>, Error> {
        let i = host::render_rgba(scene, scale)?;
        Ok(png::encode(&i.rgba, i.width, i.height, None))
    }

    pub fn render_frame_png(frame: &Frame, scale: f64) -> Result<Vec<u8>, Error> {
        host::render_frame_png(frame, scale)
    }

    pub fn render_raster(
        scene: &Scene,
        width: usize,
        height: usize,
        dpi: f64,
        format: Raster,
    ) -> Result<Vec<u8>, Error> {
        host::render_raster(scene, width, height, dpi, format)
    }

    /// A PDF needs the fonts' outlines, which a page cannot read; SVG and PNG are offered.
    pub fn render_pdf(_scene: &Scene, _width: f64, _height: f64) -> Result<Vec<u8>, Error> {
        Err(Error::Unsupported(
            "PDF export is not available in the browser; export SVG or PNG",
        ))
    }

    /// Hands a file to the person: written into the file they opened or picked where the
    /// browser allows it, else downloaded. Returns true for the first.
    pub fn deliver(name: &str, bytes: &[u8]) -> bool {
        let mime = match name
            .rsplit('.')
            .next()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png") => "image/png",
            Some("svg") => "image/svg+xml",
            Some("txt") => "text/plain",
            _ => "application/octet-stream",
        };
        ffi::save_file(name, mime, bytes)
    }

    /// Asks for the file picker (call from inside an event the person made).
    pub fn pick_file() {
        ffi::open_picker();
    }

    /// Shows a message to the person, outside the drawing.
    pub fn report(text: &str) {
        ffi::error(text);
    }
}

#[cfg(target_arch = "wasm32")]
pub use api::{
    WebMetrics as CoreTextMetrics, deliver, media_time, pick_file, quit_after, render_frame_png,
    render_pdf, render_png, render_raster, render_rgba, report, run_documents, take_file,
};
