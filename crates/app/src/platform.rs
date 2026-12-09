//! The one place that names the platform layer. The application imports everything the
//! window system gives it from here: the shared types come from `exodus-shell`, the functions
//! from the crate of the operating system it was built for, under the same names, so nothing
//! else in the application forks by OS.

#[cfg_attr(target_arch = "wasm32", allow(unused_imports))]
pub use exodus_shell::menu::menu_outline;
pub use exodus_shell::{
    Action, App, Appearance, Cursor, Event, Frame, MenuState, Modifiers, MouseButton, Performed,
    Redraw, Request, ScrollPhase, Size,
};

#[cfg(target_os = "macos")]
pub use exodus_platform_mac::{
    CoreTextMetrics, Documents, Raster, media_time, quit_after, render_frame_png, render_pdf,
    render_png, render_raster, render_rgba, run_documents,
};

#[cfg(windows)]
pub use exodus_platform_win::{
    DirectWriteMetrics as CoreTextMetrics, Documents, Raster, media_time, quit_after,
    register_file_types, render_frame_png, render_pdf, render_png, render_raster, render_rgba,
    run_documents, unregister_file_types,
};

#[cfg(target_arch = "wasm32")]
#[allow(unused_imports)]
pub use exodus_platform_web::{
    CoreTextMetrics, Documents, Raster, deliver, media_time, pick_file, quit_after,
    render_frame_png, render_pdf, render_png, render_raster, render_rgba, report, run_documents,
    take_file,
};

/// How far right of the window's left edge the title strip's text starts: on the Mac the
/// window buttons sit in the strip (three of 12 pt, 20 pt apart from x = 14, and a gap); on
/// Windows the buttons are in the native caption above it.
#[cfg(target_os = "macos")]
pub const TITLE_INSET: f64 = 80.0;
#[cfg(any(windows, target_arch = "wasm32"))]
pub const TITLE_INSET: f64 = 16.0;

/// The room the menu button takes at the left of the title strip: there is no menu bar on the
/// web, so the strip has one small button that opens the application's own menu.
#[cfg(target_arch = "wasm32")]
pub const MENU_BUTTON: f64 = 40.0;
#[cfg(not(target_arch = "wasm32"))]
pub const MENU_BUTTON: f64 = 0.0;

/// Whether this program was started the way the platform starts a document application with
/// no file: from the Finder inside an app bundle, or from Explorer (there is no bundle).
pub fn started_as_app() -> bool {
    #[cfg(any(windows, target_arch = "wasm32"))]
    {
        true
    }
    #[cfg(not(any(windows, target_arch = "wasm32")))]
    {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
    }
}

/// A shortcut as a menu shows it: `⌘X` and `⇧⌘C` on the Mac, `Ctrl+X` and `Ctrl+Shift+C` on
/// Windows, where Control does what Command does.
#[cfg(target_os = "macos")]
macro_rules! shortcut {
    (shift $k:literal) => {
        concat!("\u{21e7}\u{2318}", $k)
    };
    ($k:literal) => {
        concat!("\u{2318}", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! shortcut {
    (shift $k:literal) => {
        concat!("Ctrl+Shift+", $k)
    };
    ($k:literal) => {
        concat!("Ctrl+", $k)
    };
}
pub(crate) use shortcut;

/// A shortcut inside a sentence: `Cmd-Z` and `Cmd-Opt-arrows` on the Mac, `Ctrl+Z` and
/// `Ctrl+Alt+arrows` on Windows.
#[cfg(target_os = "macos")]
macro_rules! keys {
    (opt $k:literal) => {
        concat!("Cmd-Opt-", $k)
    };
    ($k:literal) => {
        concat!("Cmd-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! keys {
    (opt $k:literal) => {
        concat!("Ctrl+Alt+", $k)
    };
    ($k:literal) => {
        concat!("Ctrl+", $k)
    };
}
pub(crate) use keys;
