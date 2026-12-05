//! The platform-neutral side of the crate: what an application implements and what it is told.
//! No AppKit type appears here, so a Windows or Linux platform crate can offer the same trait.

use ordinate_scene::{Point, Scene};

/// A size in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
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
    /// The drawing area changed size.
    Resize(Size),
    AppearanceChanged(Appearance),
}

/// What an event handler asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redraw {
    Yes,
    No,
}

pub trait App {
    /// The scene for a drawing area of `size` points. Called for every redraw.
    fn scene(&mut self, size: Size) -> Scene;
    fn event(&mut self, event: Event) -> Redraw;
    fn title(&self) -> String {
        "ordinate".to_string()
    }
    fn initial_size(&self) -> Size {
        Size {
            width: 900.0,
            height: 600.0,
        }
    }
}
