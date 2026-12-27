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

#[cfg(all(test, target_os = "macos"))]
pub use exodus_platform_mac::{LayerCache, render_layers_rgba};
#[cfg(all(test, windows))]
pub use exodus_platform_win::{LayerCache, render_layers_rgba};

#[cfg(windows)]
pub use exodus_platform_win::{
    DirectWriteMetrics as CoreTextMetrics, Documents, Raster, media_time, quit_after,
    register_file_types, render_frame_png, render_pdf, render_png, render_raster, render_rgba,
    run_documents, unregister_file_types,
};

#[cfg(target_arch = "wasm32")]
#[allow(unused_imports)]
pub use exodus_platform_web::{
    CoreTextMetrics, Documents, Raster, appearance, begin_write, deliver, detach, media_time,
    pick_file, quit_after, render_frame_png, render_pdf, render_png, render_raster, render_rgba,
    report, run_documents, take_file,
};

/// Windows packages launched from Explorer have no console for startup errors.
pub fn startup_error(message: &str) {
    #[cfg(all(windows, feature = "windows-gui"))]
    exodus_platform_win::startup_error(message);
    #[cfg(not(all(windows, feature = "windows-gui")))]
    eprintln!("exodus: {message}");
}

/// Hosts with asynchronous delivery keep the verified bytes pending until the operation
/// completes. Other hosts use the regular synchronous, atomic file replacement.
pub fn write_project(name: &str, bytes: &[u8], target: exodus_shell::ProjectTarget) -> Option<u32> {
    #[cfg(target_arch = "wasm32")]
    {
        Some(begin_write(name, bytes, target))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (name, bytes, target);
        None
    }
}

/// Can this host address the original and let us choose a file for a copy?
pub fn project_access() -> (bool, bool) {
    #[cfg(target_arch = "wasm32")]
    {
        let access = exodus_platform_web::file_access();
        (access & 1 != 0, access & 2 != 0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        (true, true)
    }
}

pub fn detach_download() {
    #[cfg(target_arch = "wasm32")]
    detach();
}

/// Where this user's crash journals are kept (`recovery.rs`); `None` where none are kept
/// (the web).
pub fn recovery_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| std::path::PathBuf::from(h).join("Library/Application Support"));
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
    #[cfg(not(any(target_os = "macos", windows)))]
    let base: Option<std::path::PathBuf> = None;
    base.map(|b| b.join("Exodus").join("Recovery"))
}

/// The window controls occupy the top left of the content area on macOS.
pub const INSET_WINDOW_BUTTONS: bool = cfg!(target_os = "macos");
/// A browser tab supplies its own menu, file destinations and export formats.
pub const WEB: bool = cfg!(target_arch = "wasm32");

/// How far right of the window's left edge the title strip's text starts: on the Mac the
/// window buttons sit in the strip (three of 12 pt, 20 pt apart from x = 14, and a gap); on
/// Windows the buttons are in the native caption above it.
#[cfg(target_os = "macos")]
pub const TITLE_INSET: f64 = 80.0;
#[cfg(any(windows, target_arch = "wasm32"))]
pub const TITLE_INSET: f64 = 16.0;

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

/// A picture file's numbers: width, height and one channel (grey) or three (red, green, blue).
pub type Channels = (usize, usize, Vec<Vec<f64>>);

/// Reads a PNG, JPEG or TIFF for its stored values, through the system's ImageIO.
#[cfg(target_os = "macos")]
pub fn picture_values(file: &[u8]) -> Result<Channels, String> {
    exodus_platform_mac::decode_image(file).map(|d| (d.width, d.height, d.channels))
}

#[cfg(not(target_os = "macos"))]
pub fn picture_values(_file: &[u8]) -> Result<Channels, String> {
    Err("reading picture files needs the Mac build for now".into())
}

/// A picture reduced for the screen: width, height, RGBA, and its full size.
pub type PictureView = (usize, usize, Vec<u8>, (usize, usize));

#[cfg(target_os = "macos")]
pub fn picture_view(file: &[u8], max_side: usize) -> Option<PictureView> {
    exodus_platform_mac::decode_preview(file, max_side).ok()
}

#[cfg(not(target_os = "macos"))]
pub fn picture_view(_file: &[u8], _max_side: usize) -> Option<PictureView> {
    None
}
