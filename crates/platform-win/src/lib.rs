//! The Windows platform layer of exodus: draws a [`Scene`](exodus_scene::Scene) with Direct2D
//! and DirectWrite, measures text with the same fonts, renders offscreen to pixels, PNG, TIFF
//! or PDF, and runs a native Win32 window that reports input.
//!
//! An application implements [`App`] (defined in `exodus-shell`, which `exodus-platform-mac`
//! shares), and the same functions exist here as there. The modules that need no Windows to
//! run (keys, input, menus, paths, the PDF writer, glyph outlines) compile everywhere, so
//! their tests run on any machine; the rest is `cfg(windows)`, and every `unsafe` is in `ffi`.
#![deny(unsafe_code)]
// Off Windows only the tests use the pure modules.
#![cfg_attr(not(windows), allow(dead_code))]
// Reading 4 bytes a pixel and 8 a point is what these loops say; `as_chunks` would not.
#![allow(clippy::chunks_exact_to_as_chunks)]

mod glyph;
mod input;
mod keys;
mod menu;
mod paths;
mod pdf;
mod png;

#[cfg(windows)]
#[allow(unsafe_code)]
mod ffi;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod render;
#[cfg(windows)]
pub mod selftest;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod window;

use std::fmt;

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

pub use exodus_shell as shell;
pub use exodus_shell::{
    Action, App, Appearance, Cursor, Event, Fonts, Frame, Layer, Mapping, MenuState, Modifiers,
    MouseButton, Performed, Redraw, Request, ScrollPhase, Size, TitleDoubleClick,
};

#[cfg(windows)]
pub use ffi::{media_time, reduce_motion};
#[cfg(windows)]
pub use gfx::LayerCache;
#[cfg(windows)]
pub use render::{
    Image, Raster, render_frame_png, render_layers_rgba, render_pdf, render_png, render_raster,
    render_rgba,
};
#[cfg(windows)]
pub use text::DirectWriteMetrics;
#[cfg(windows)]
pub use winapp::{Documents, register_file_types, run, run_documents, unregister_file_types};
#[cfg(windows)]
pub use window::quit_after;

/// The first document can fail before the application has an owner window.
#[cfg(windows)]
pub fn startup_error(message: &str) {
    ffi::message_box(0, "Exodus", message)
}

#[cfg(windows)]
mod winapp;
