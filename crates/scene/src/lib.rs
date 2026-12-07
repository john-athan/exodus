//! The display list between layout and pixels.
//!
//! `ordinate-plot` turns a graph into a [`Scene`]; the platform crate draws it on screen and the
//! SVG writer prints it. Both read the same list, so what is exported is what was shown.
//! Coordinates are points (1/72 inch), origin top-left, y down.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Straight sRGB, 0..=255 per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCommand {
    MoveTo(Point),
    LineTo(Point),
    CubicTo(Point, Point, Point),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub width: f64,
    /// Dash lengths in points; empty is solid.
    pub dash: Vec<f64>,
    pub cap: LineCap,
    pub join: LineJoin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontFamily {
    Sans,
    Serif,
    Mono,
    /// Greek letters and math symbols (Origin's `\g()`).
    Symbol,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    None,
    Super,
    Sub,
}

/// One stretch of text with a single style. Rich text (`H\-(2)O`, `\g(m)m`) is a list of runs.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub family: FontFamily,
    /// Font size in points before any super/subscript scaling.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub shift: Shift,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Middle,
    Baseline,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Path {
        commands: Vec<PathCommand>,
        stroke: Option<Stroke>,
        fill: Option<Color>,
    },
    Text {
        at: Point,
        runs: Vec<TextRun>,
        h: HAlign,
        v: VAlign,
        /// Counter-clockwise, in degrees, around `at`.
        rotation: f64,
    },
    /// Items until the matching `PopClip` are clipped to this rectangle.
    PushClip(Rect),
    PopClip,
    /// A picture: `width` by `height` pixels of 8-bit RGBA (straight alpha, rows from the top,
    /// `4 * width * height` bytes) scaled into `rect`. Shared, so cloning a scene is cheap.
    Image {
        rect: Rect,
        width: u32,
        height: u32,
        rgba: std::sync::Arc<Vec<u8>>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    pub background: Option<Color>,
    pub items: Vec<Item>,
}

/// How large a run of text is. Layout needs it (axis labels must not overlap the tick labels),
/// so the platform measures with the real fonts and tests use [`ApproxMetrics`].
pub trait TextMetrics {
    /// Advance width of the run in points, including super/subscript scaling.
    fn width(&self, run: &TextRun) -> f64;
    /// Distance from baseline to the top of the tallest glyph, in points.
    fn ascent(&self, run: &TextRun) -> f64;
    /// Distance from baseline to the bottom, in points, positive.
    fn descent(&self, run: &TextRun) -> f64;
}

/// Fixed metrics, the same on every machine: for tests and for headless SVG export.
pub struct ApproxMetrics;

/// Super- and subscripts are drawn at this fraction of the run's size.
pub const SHIFT_SCALE: f64 = 0.62;

fn effective_size(run: &TextRun) -> f64 {
    match run.shift {
        Shift::None => run.size,
        Shift::Super | Shift::Sub => run.size * SHIFT_SCALE,
    }
}

impl TextMetrics for ApproxMetrics {
    fn width(&self, run: &TextRun) -> f64 {
        let per_char = match run.family {
            FontFamily::Mono => 0.6,
            _ => 0.55,
        };
        run.text.chars().count() as f64 * per_char * effective_size(run)
    }
    fn ascent(&self, run: &TextRun) -> f64 {
        0.75 * effective_size(run)
    }
    fn descent(&self, run: &TextRun) -> f64 {
        0.25 * effective_size(run)
    }
}
