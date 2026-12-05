//! The platform-neutral side of the crate: what an application implements and what it is told.
//! No AppKit type appears here, so a Windows or Linux platform crate can offer the same trait.

use ordinate_scene::{Point, Scene};
use std::ops::Range;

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

pub trait App {
    /// The frame for a drawing area of `size` points. Called for every redraw.
    fn frame(&mut self, size: Size) -> Frame;
    fn event(&mut self, event: Event) -> Redraw;
    /// The pointer shape to show now; asked after every event.
    fn cursor(&self) -> Cursor {
        Cursor::Arrow
    }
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
