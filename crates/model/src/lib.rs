//! The project model: what an Origin project holds, as plain data.
//!
//! No I/O and no rendering here. The codec (`ordinate-opj`) fills it, the plot crate draws
//! from it, the app edits it. Values are kept exactly as stored (see [`MISSING`]).

/// Origin's missing value ("--" in a worksheet). Kept as this exact double, never turned into
/// NaN or `None`, so a round trip writes back the same bits.
pub const MISSING: f64 = -1.23456789e-300;

/// True for Origin's missing value, compared bit for bit.
pub fn is_missing(v: f64) -> bool {
    v.to_bits() == MISSING.to_bits()
}

/// The Origin version that wrote a file, from its first line (`CPYUA 4.3380 185`).
#[derive(Clone, Debug, PartialEq)]
pub struct FileVersion {
    /// `true` for `.opju` (`CPYUA`), `false` for `.opj` (`CPYA`).
    pub unicode: bool,
    /// The build as written, e.g. `4.3380`; some files write `4,3380` (writer's locale).
    pub build: String,
    /// The number after the build, e.g. `185`.
    pub revision: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub version: Option<FileVersion>,
    pub description: String,
    pub root: Folder,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub name: String,
    pub windows: Vec<Window>,
    pub folders: Vec<Folder>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Window {
    Workbook(Workbook),
    Matrix(MatrixBook),
    Graph(Graph),
    Note(Note),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workbook {
    /// Short name, unique in the project: `Book1`.
    pub name: String,
    /// Long name shown in the title bar.
    pub label: String,
    pub sheets: Vec<Worksheet>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Worksheet {
    pub name: String,
    pub columns: Vec<Column>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Designation {
    X,
    #[default]
    Y,
    Z,
    XError,
    YError,
    Label,
    Disregard,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    /// Short name: `A`, `B`, ...
    pub name: String,
    pub long_name: String,
    pub units: String,
    pub comments: String,
    pub designation: Designation,
    pub data: ColumnData,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ColumnData {
    /// Numbers as stored; a missing cell holds [`MISSING`].
    Numeric(Vec<f64>),
    Text(Vec<String>),
    /// Text & Numeric columns: each cell is either.
    Mixed(Vec<Cell>),
}

impl Default for ColumnData {
    fn default() -> Self {
        ColumnData::Numeric(Vec::new())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Number(f64),
    Text(String),
    Empty,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixBook {
    pub name: String,
    pub label: String,
    pub sheets: Vec<MatrixSheet>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixSheet {
    pub name: String,
    pub rows: usize,
    pub columns: usize,
    /// Row-major, `rows * columns` values; missing cells hold [`MISSING`].
    pub values: Vec<f64>,
    /// Data extent: x of the first and last column, y of the first and last row.
    pub x: (f64, f64),
    pub y: (f64, f64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub name: String,
    pub text: String,
}

/// Points to a column by names, the way Origin does: `[Book1]Sheet1!B`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ColumnRef {
    pub book: String,
    pub sheet: String,
    pub column: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub name: String,
    pub label: String,
    /// Page size in points (1/72 inch).
    pub width: f64,
    pub height: f64,
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// Position and size on the page, in points from the top-left corner.
    pub frame: Rect,
    pub x: Axis,
    pub y: Axis,
    pub plots: Vec<Plot>,
    pub texts: Vec<TextLabel>,
    pub legend: Option<TextLabel>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Linear,
    Log10,
    Ln,
    Log2,
    Reciprocal,
    Probability,
}

/// The side of the layer frame an axis is drawn on: its line, ticks, tick labels and title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxisSide {
    #[default]
    Bottom,
    Left,
    Top,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Axis {
    pub from: f64,
    pub to: f64,
    pub scale: Scale,
    /// Where the axis is drawn. The x axis is drawn at the top when this is `Top` and at the
    /// bottom otherwise; the y axis at the right when this is `Right` and at the left otherwise
    /// (so the default `Bottom` means the usual side for both).
    pub side: AxisSide,
    /// Where the axis line sits across the frame; its ticks, labels and title move with it.
    pub position: AxisPosition,
    /// Tick labels show `value / factor` (Origin's "divide by factor", e.g. `1e-9` to label
    /// seconds in ns). `None` labels the values as they are.
    pub factor: Option<f64>,
    /// The axis has ticks but no tick labels (the second axis of a double-Y graph shares its
    /// partner's x labels this way).
    pub tick_labels_hidden: bool,
    /// Major tick spacing; `None` means automatic.
    pub major_step: Option<f64>,
    pub minor_count: u32,
    /// Axis title in Origin's rich-text escape syntax (`\g(m)`, `\+(2)`, `\-(i)`).
    pub title: String,
    /// Font size of the title and of the tick labels in points; `0` means the default.
    pub title_size: f64,
    /// Distance in points from the layer frame's edge on the axis's side to the near edge of the
    /// title's text box, as the file stores it (the title can be dragged). `None` places the
    /// title beside the tick labels. The title stays centred along the axis.
    pub title_offset: Option<f64>,
    pub label_size: f64,
    pub breaks: Vec<AxisBreak>,
}

/// Where an axis line is drawn across the layer frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AxisPosition {
    /// On its side of the frame ([`Axis::side`]).
    #[default]
    Frame,
    /// Moved outward from its side by this fraction of the frame's size across the axis (its
    /// height for an x axis, its width for a y axis): Origin's offset in percent, divided by 100.
    Offset(f64),
    /// Crossing the other axis at this value of it.
    At(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AxisBreak {
    pub from: f64,
    pub to: f64,
    /// Where the break sits along the axis, as a fraction of its length.
    pub position: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotKind {
    #[default]
    Line,
    Scatter,
    LineSymbol,
    Column,
    Bar,
    Area,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    /// Origin's name for the plot: the dataset name of its y column (`Book1_B`).
    pub name: String,
    pub kind: PlotKind,
    pub x: Option<ColumnRef>,
    pub y: ColumnRef,
    pub y_error: Option<ColumnRef>,
    pub x_error: Option<ColumnRef>,
    /// Added to every y value when the plot is drawn (Origin's per-plot offset, used to stack
    /// spectra); the column data are not changed.
    pub y_offset: f64,
    pub style: PlotStyle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Default for Rgba {
    fn default() -> Self {
        Rgba(0, 0, 0, 255)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Symbol {
    /// No symbol is drawn.
    None,
    #[default]
    Square,
    Circle,
    TriangleUp,
    TriangleDown,
    TriangleLeft,
    TriangleRight,
    Diamond,
    /// `+`
    Plus,
    /// `x`
    Cross,
    /// `*`: a plus and a cross on top of each other.
    Star,
    /// A short horizontal bar `-`.
    HBar,
    /// A short vertical bar `|`.
    VBar,
    Hexagon,
    Pentagon,
    /// A five-pointed star.
    FivePointStar,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlotStyle {
    pub color: Rgba,
    /// Line width in points.
    pub line_width: f64,
    pub symbol: Symbol,
    /// Symbol size in points.
    pub symbol_size: f64,
    /// The symbol is drawn as an outline instead of filled.
    pub symbol_hollow: bool,
    /// Dash pattern in points; empty is solid.
    pub dash: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLabel {
    /// Origin rich-text escape syntax, see [`Axis::title`]. In a legend, `\l(n)` draws the
    /// line and symbol of plot `n` (counted from 1) and `%(n)` stands for that plot's name in
    /// the legend (its column's long name, else its short name). An empty legend text lists
    /// every plot.
    pub text: String,
    /// Where the text starts: the top-left corner of the text before it is rotated (for a
    /// legend, of its box), as a fraction of the layer frame from its top-left corner (`0, 0`)
    /// to its bottom-right corner (`1, 1`); values outside `0..=1` lie outside the frame. Like
    /// Origin, the label stays at its place on the page when an axis range changes.
    pub x: f64,
    pub y: f64,
    /// Font size in points; `0` means the default.
    pub size: f64,
    /// Counter-clockwise, in degrees, around the start point.
    pub rotation: f64,
    pub color: Rgba,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_is_compared_by_bits() {
        assert!(is_missing(MISSING));
        assert!(!is_missing(f64::NAN));
        assert!(!is_missing(-1.234_567_89e-300 * (1.0 + f64::EPSILON)));
    }
}
