//! The macOS platform layer of ordinate: draws a [`Scene`](ordinate_scene::Scene) with
//! CoreGraphics and CoreText, measures text with the same fonts, renders offscreen to pixels or
//! PNG, and runs a native window that reports input.
//!
//! Nothing here is public that mentions AppKit. An application implements [`App`]; a Windows or
//! Linux crate can offer the same trait.
#![cfg(target_os = "macos")]
#![deny(unsafe_code)]

mod app;
mod draw;
#[allow(unsafe_code)]
mod ffi;
mod render;
mod text;

use ordinate_scene::Scene;
use std::fmt;

pub use app::{App, Appearance, Event, Modifiers, MouseButton, Redraw, Size};
pub use render::{Image, render_png, render_rgba};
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
        }
    }
}

impl std::error::Error for Error {}

struct Adapter<A: App>(A);

impl<A: App> ffi::Host for Adapter<A> {
    fn title(&self) -> String {
        self.0.title()
    }
    fn initial_size(&self) -> Size {
        self.0.initial_size()
    }
    fn draw(&mut self, ctx: &ffi::Context<'_>, size: Size) {
        let scene: Scene = self.0.scene(size);
        // AppKit's context is y up and in points; flip once so the scene's y runs down.
        ctx.save();
        ctx.translate(0.0, size.height);
        ctx.scale(1.0, -1.0);
        if let Err(e) = draw::draw_items(&scene, ctx, size) {
            eprintln!("ordinate: cannot draw scene: {e}");
        }
        ctx.restore();
    }
    fn event(&mut self, event: Event) -> bool {
        self.0.event(event) == Redraw::Yes
    }
}

/// Opens a window for `app` and runs the event loop on the calling thread, which must be the
/// main thread. Cmd-Q or closing the last window ends the process, so this does not return in
/// practice.
pub fn run(app: impl App + 'static) -> Result<(), Error> {
    ffi::run(Box::new(Adapter(app)))
}

/// Makes the process quit `seconds` after the loop starts. For demos and checks that must not
/// leave a window open. Call it before [`run`].
pub fn quit_after(seconds: f64) {
    ffi::quit_after(seconds);
}
