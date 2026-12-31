//! The companion file of graphs made in exodus: `<project file>.exodus-graphs`, next to the
//! project, until the `.opju` writer can add windows. Text, versioned, one statement per line;
//! the format is described in `docs/companion-graphs.md`.
//!
//! Every field of every model struct a graph holds is written, and read back into the same
//! value: the writer takes each struct apart without `..` and the reader builds each one as a
//! literal, so a field added to the model fails to compile here until it is handled. (Another
//! agent adds model fields while this is written: that is the point of it.) Enum names come
//! from one table per enum (`names!`), whose match is exhaustive in both directions.
//!
//! Reading is bounded: the file's size, each list and each string have a ceiling, the grammar
//! has a fixed depth, and a file of a newer version is refused, never half read. Pure: no I/O
//! beyond [`write_atomic`].

#[path = "graphstore_vector.rs"]
mod vector;

use exodus_model::{
    Across, Anchor, AreaFill, AreaTo, ArrowHead, Axis, AxisBreak, AxisLine, AxisPosition, AxisSide,
    BoxForm, BoxQuartiles, ByColumn, Categories, CellGrid, ColorMap, ColorScale, ColumnRef,
    Connect, ContourLines, Font, FunctionCurve, Graph, GridLine, Hatch, Heat, HeatDraw, Layer,
    Levels, Link, Notation, NumberFormat, OppositeLabels, Picture, Placed, Plot, PlotKind,
    PlotStyle, PointStyle, Polar, Rect, Rgba, Scale, Scheme, Shape, ShapeKind, Space, SpaceAxis,
    Surface, Symbol, Table, TableAlign, TableCell, TableText, TextFrame, TextLabel, TickDir,
    View3d, WindowId, Xyz,
};
use exodus_model::{LabelAt, LabelFrom, PointLabels};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The first word of the file.
pub const MAGIC: &str = "exodus-graphs";
/// The first word files had before the app was renamed from ordinate; still read.
pub const LEGACY_MAGIC: &str = "ordinate-graphs";
/// The version this Exodus writes. It reads this one and every older one: version 1 names
/// a column's book by name only, version 2 also by its window id (`docs/companion-graphs.md`).
pub const VERSION: u32 = 2;

/// Ceilings of a file this reader takes. A list longer than these is refused, not truncated.
const MAX_BYTES: usize = 64 << 20;
const MAX_GRAPHS: usize = 10_000;
const MAX_LAYERS: usize = 1_000;
const MAX_PLOTS: usize = 100_000;
const MAX_LABELS: usize = 100_000;
const MAX_SHAPES: usize = 100_000;
/// Pictures of one layer, and pixels of one picture (16 MiB of RGBA, the most the .opju reader
/// keeps of a picture; written as hex, twice that on the line, inside [`MAX_BYTES`]).
const MAX_PICTURES: usize = 256;
const MAX_PICTURE_PIXELS: usize = 1 << 22;
/// Most rows or columns of a table on a graph.
const MAX_TABLE_SIDE: usize = 512;
const MAX_BREAKS: usize = 1_000;
const MAX_POINT_STYLES: usize = 100_000;
/// The most hidden positions before one box of a stored graph.
const MAX_SKIPPED: usize = 4096;
const MAX_LEVELS: usize = 4_096;
const MAX_DASH: usize = 256;
/// Corners of one polygon; the opj reader keeps at most as many.
const MAX_POLYGON_POINTS: usize = 100_000;
/// Points of one function plot; the opj reader computes at most as many.
const MAX_FUNCTION_POINTS: usize = 100_000;
/// The columns of a heatmap's cells: no sheet has more.
const MAX_CELL_COLUMNS: usize = 100_000;
const MAX_NAMES: usize = 1_000_000;
const MAX_FOLDER_DEPTH: usize = 256;
const MAX_STRING: usize = 1 << 20;

/// A graph made in Exodus and the folder it belongs to (names from the root; empty for the
/// root itself).
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub folder: Vec<String>,
    pub graph: Graph,
}

/// Why a companion file cannot be used.
#[derive(Clone, Debug, PartialEq)]
pub enum Unusable {
    /// Written by a newer exodus: this one does not know all of it, so it reads none of it.
    Newer(u32),
    /// Not a companion file, or damaged: the reason, with its line.
    Broken(String),
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unusable::Newer(v) => write!(
                f,
                "it was written by a newer Exodus (format {v}; this one reads {VERSION})"
            ),
            Unusable::Broken(e) => f.write_str(e),
        }
    }
}

/// The companion file of the project file `file`: its full name plus `.exodus-graphs`.
pub fn path_for(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".exodus-graphs");
    legacy_or(file.with_file_name(name), file, ".ordinate-graphs")
}

/// Writes `text` to `path` as `save::write_atomic` writes the project (beside it, flushed,
/// renamed), after reading it back: a text this reader would refuse is never written.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    parse(text).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("the graphs would not load again ({e}), so they were not written"),
        )
    })?;
    crate::save::write_atomic(path, text.as_bytes())
}

// -- names of enum values ------------------------------------------------------------------

/// One table per enum gives both directions; the match over the variants is exhaustive, so a
/// new variant fails to compile until it has a name.
macro_rules! names {
    ($ty:ident, $name:ident, $parse:ident { $($v:ident => $s:literal),+ $(,)? }) => {
        fn $name(v: $ty) -> &'static str {
            match v {
                $($ty::$v => $s),+
            }
        }
        fn $parse(s: &str) -> Option<$ty> {
            match s {
                $($s => Some($ty::$v),)+
                _ => None,
            }
        }
    };
}

names!(Scale, scale_name, parse_scale {
    Linear => "linear",
    Log10 => "log10",
    Ln => "ln",
    Log2 => "log2",
    Reciprocal => "reciprocal",
    Probability => "probability",
});

names!(AxisSide, side_name, parse_side {
    Bottom => "bottom",
    Left => "left",
    Top => "top",
    Right => "right",
});

names!(TickDir, tick_name, parse_tick {
    Out => "out",
    In => "in",
    Both => "both",
    None => "none",
});

names!(Notation, notation_name, parse_notation {
    Auto => "auto",
    Decimal => "decimal",
    Scientific => "scientific",
    Engineering => "engineering",
    DecimalThousands => "decimal-thousands",
    ScientificE => "scientific-e",
    DateYearMonthDay => "date-ymd",
    DateMonthDay => "date-md",
});

names!(PlotKind, kind_name, parse_kind {
    Line => "line",
    Scatter => "scatter",
    LineSymbol => "line-symbol",
    Column => "column",
    Bar => "bar",
    Area => "area",
    Box => "box",
    StackedColumn => "stacked-column",
    ColorMap => "color-map",
    StackedArea => "stacked-area",
});

names!(Symbol, symbol_name, parse_symbol {
    None => "none",
    Square => "square",
    Circle => "circle",
    TriangleUp => "triangle-up",
    TriangleDown => "triangle-down",
    TriangleLeft => "triangle-left",
    TriangleRight => "triangle-right",
    Diamond => "diamond",
    Plus => "plus",
    Cross => "cross",
    Star => "star",
    HBar => "h-bar",
    VBar => "v-bar",
    Hexagon => "hexagon",
    Pentagon => "pentagon",
    FivePointStar => "five-point-star",
});

names!(ShapeKind, shape_kind_name, parse_shape_kind {
    Line => "line",
    Rectangle => "rectangle",
    Ellipse => "ellipse",
    Polygon => "polygon",
});

names!(Anchor, anchor_name, parse_anchor {
    Frame => "frame",
    Data => "data",
    Page => "page",
});

names!(BoxQuartiles, box_quartiles_name, parse_box_quartiles {
    Averaging => "averaging",
    WeightedRight => "weighted-right",
});

names!(BoxForm, box_form_name, parse_box_form {
    Box => "box",
    Plain => "plain",
    BoxSd => "box-sd",
    Data => "data",
    Column => "column",
    Mean => "mean",
    MeanSd => "mean-sd",
    MeanSe => "mean-se",
});

names!(Connect, connect_name, parse_connect {
    Straight => "straight",
    NoLine => "no-line",
    Spline => "spline",
    BSpline => "b-spline",
    Bezier => "bezier",
    StepHorizontal => "step-horizontal",
    StepVertical => "step-vertical",
    StepHorizontalCenter => "step-horizontal-center",
    StepVerticalCenter => "step-vertical-center",
    Segments2 => "segments-2",
    Segments3 => "segments-3",
    Akima => "akima",
});

// -- writing ---------------------------------------------------------------------------------

/// A number as the shortest text that reads back as the same double (`0.1`, `1e-300`, `NaN`,
/// `inf`), with no locale.
fn num(v: f64) -> String {
    format!("{v:?}")
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt_num(v: Option<f64>) -> String {
    v.map_or_else(|| "none".into(), num)
}

fn colref(r: &ColumnRef) -> String {
    let ColumnRef {
        book,
        book_id,
        sheet,
        column,
    } = r;
    format!(
        "{} {} {} {}",
        quote(book),
        book_id.0,
        quote(sheet),
        quote(column)
    )
}

fn rgba(c: Rgba) -> String {
    let Rgba(r, g, b, a) = c;
    format!("{r} {g} {b} {a}")
}

struct W {
    out: String,
    depth: usize,
}

impl W {
    fn line(&mut self, s: &str) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn open(&mut self, s: &str) {
        self.line(s);
        self.depth += 1;
    }

    fn close(&mut self) {
        self.depth -= 1;
        self.line("end");
    }
}

/// The companion file's text for `graphs`, in their order.
pub fn print(graphs: &[Stored]) -> String {
    let mut w = W {
        out: String::new(),
        depth: 0,
    };
    w.line(&format!("{MAGIC} {VERSION}"));
    w.line("# Graphs made in Exodus that the Origin file does not hold yet.");
    w.line("# Exodus reads this file with the project; Origin never does.");
    for s in graphs {
        let Stored { folder, graph } = s;
        w.open("graph");
        let names: Vec<String> = folder.iter().map(|n| quote(n)).collect();
        w.line(format!("folder {}", names.join(" ")).trim_end());
        write_graph(&mut w, graph);
        w.close();
    }
    w.out
}

/// One layer in the same text, for the crash journal (`recovery.rs`): axes, plots, texts.
pub(crate) fn print_layer(l: &Layer) -> String {
    let mut w = W {
        out: String::new(),
        depth: 0,
    };
    write_layer(&mut w, l);
    w.out
}

/// Reads what [`print_layer`] wrote.
pub(crate) fn parse_layer(text: &str) -> Result<Layer, String> {
    let mut lines = Vec::new();
    for (k, l) in text.lines().enumerate() {
        if let Some(toks) = tokens(l, k + 1)? {
            lines.push(Line { no: k + 1, toks });
        }
    }
    let mut p = P {
        lines,
        i: 0,
        version: VERSION,
    };
    let layer = read_layer(&mut p)?;
    if p.i < p.lines.len() {
        return p.err("lines after the layer");
    }
    Ok(layer)
}

fn write_graph(w: &mut W, g: &Graph) {
    // The id is the window's in this session: a graph made here gets a fresh one on load.
    let Graph {
        id: _,
        name,
        label,
        width,
        height,
        layers,
        layout,
    } = g;
    w.line(&format!("name {}", quote(name)));
    w.line(&format!("label {}", quote(label)));
    w.line(&format!("width {}", num(*width)));
    w.line(&format!("height {}", num(*height)));
    if let Some(placed) = layout {
        w.line("layout-page");
        for Placed {
            frame: r,
            name,
            window,
        } in placed
        {
            w.line(&format!(
                "placed {} {} {} {} {} {}",
                num(r.x),
                num(r.y),
                num(r.width),
                num(r.height),
                window.map_or(0, |id| id.0),
                quote(name)
            ));
        }
    }
    for l in layers {
        write_layer(w, l);
    }
}

fn write_color_map(w: &mut W, color_map: Option<&ColorMap>) {
    let opt = |c: Option<Rgba>| c.map_or_else(|| "none".to_string(), rgba);
    match color_map {
        None => w.line("color-map none"),
        Some(ColorMap {
            levels,
            fills,
            below,
            above,
            lines,
        }) => {
            w.line(&format!("color-map {} {}", opt(*below), opt(*above)));
            for l in levels {
                w.line(&format!("level {}", num(*l)));
            }
            for f in fills {
                w.line(&format!("band-fill {}", opt(*f)));
            }
            if let Some(l) = lines {
                w.line(&format!("contour-lines {}", u8::from(l.filled)));
                for (i, (color, width)) in l.strokes.iter().enumerate() {
                    w.line(&format!(
                        "contour-line {} {} {}",
                        rgba(*color),
                        num(*width),
                        u8::from(l.labelled.get(i) == Some(&true))
                    ));
                }
            }
        }
    }
}

/// The most surfaces one 3D layer is read with.
const MAX_SURFACES: usize = 64;

fn write_space(w: &mut W, s: &Space) {
    let Space {
        view,
        z,
        axes,
        surfaces,
    } = s;
    let View3d {
        azimuth,
        elevation,
        roll,
        zoom,
        center,
        viewport,
        height,
    } = *view;
    w.open("space");
    w.line(&format!(
        "view {} {} {} {} {} {} {} {}",
        num(azimuth),
        num(elevation),
        num(roll),
        num(zoom),
        num(center.0),
        num(center.1),
        num(viewport),
        num(height)
    ));
    w.open("axis z");
    write_axis(w, z);
    w.close();
    for a in axes {
        let SpaceAxis {
            shown,
            titles,
            title_size,
        } = a;
        w.line(&format!(
            "space-axis {} {} {} {} {} {}",
            shown[0],
            shown[1],
            num(title_size[0]),
            num(title_size[1]),
            quote(&titles[0]),
            quote(&titles[1])
        ));
    }
    for s in surfaces {
        let Surface {
            x,
            y,
            z,
            map,
            floor,
        } = s;
        w.line(&format!("surface {floor}"));
        for (key, c) in [("x", x), ("y", y), ("z", z)] {
            w.line(&format!("{key} {}", colref(c)));
        }
        write_color_map(w, Some(map));
    }
    w.close();
}

fn read_space(p: &mut P) -> R<Space> {
    p.take("space")?.done(())?;
    let mut a = p.take("view")?;
    let view = View3d {
        azimuth: a.num()?,
        elevation: a.num()?,
        roll: a.num()?,
        zoom: a.num()?,
        center: (a.num()?, a.num()?),
        viewport: a.num()?,
        height: a.num()?,
    };
    let view = a.done(view)?;
    p.take("axis z")?.done(())?;
    let z = read_axis(p)?;
    read_end(p)?;
    let mut axes: [SpaceAxis; 3] = Default::default();
    for axis in &mut axes {
        let mut a = p.take("space-axis")?;
        let v = SpaceAxis {
            shown: [a.boolean()?, a.boolean()?],
            title_size: [a.num()?, a.num()?],
            titles: [a.string()?, a.string()?],
        };
        *axis = a.done(v)?;
    }
    let mut surfaces = Vec::new();
    while p.peek() == Some("surface") {
        if surfaces.len() >= MAX_SURFACES {
            return p.err(&format!("more than {MAX_SURFACES} surfaces"));
        }
        let mut a = p.take("surface")?;
        let floor = a.boolean()?;
        a.done(())?;
        let mut column = |key: &str| {
            let mut a = p.take(key)?;
            let r = a.colref()?;
            a.done(r)
        };
        let (x, y, z) = (column("x")?, column("y")?, column("z")?);
        let Some(map) = read_color_map(p)? else {
            return p.err("a surface without colour levels");
        };
        surfaces.push(Surface {
            x,
            y,
            z,
            map,
            floor,
        });
    }
    read_end(p)?;
    Ok(Space {
        view,
        z,
        axes,
        surfaces,
    })
}

fn read_color_map(p: &mut P) -> R<Option<ColorMap>> {
    let opt_rgba = |a: &mut Args| -> R<Option<Rgba>> {
        if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
            a.i += 1;
            return Ok(None);
        }
        a.rgba().map(Some)
    };
    let mut a = p.take("color-map")?;
    Ok(
        if matches!(a.toks.as_slice(), [Tok::Word(w)] if w == "none") {
            a.i = 1;
            a.done(None)?
        } else {
            let below = opt_rgba(&mut a)?;
            let above = opt_rgba(&mut a)?;
            a.done(())?;
            let mut levels = Vec::new();
            while p.peek() == Some("level") {
                if levels.len() > MAX_LEVELS {
                    return p.err(&format!("more than {MAX_LEVELS} colour levels"));
                }
                levels.push(one_num(p, "level")?);
            }
            let mut fills = Vec::new();
            while p.peek() == Some("band-fill") {
                if fills.len() >= MAX_LEVELS {
                    return p.err(&format!("more than {MAX_LEVELS} colour bands"));
                }
                let mut a = p.take("band-fill")?;
                let f = opt_rgba(&mut a)?;
                fills.push(a.done(f)?);
            }
            let mut lines = None;
            if p.peek() == Some("contour-lines") {
                let mut a = p.take("contour-lines")?;
                let filled = a.num()? != 0.0;
                a.done(())?;
                let (mut strokes, mut labelled) = (Vec::new(), Vec::new());
                while p.peek() == Some("contour-line") {
                    if strokes.len() > MAX_LEVELS {
                        return p.err(&format!("more than {MAX_LEVELS} contour lines"));
                    }
                    let mut a = p.take("contour-line")?;
                    let stroke = (a.rgba()?, a.num()?);
                    let label = a.num()? != 0.0;
                    strokes.push(a.done(stroke)?);
                    labelled.push(label);
                }
                lines = Some(ContourLines {
                    filled,
                    strokes,
                    labelled,
                });
            }
            Some(ColorMap {
                levels,
                fills,
                below,
                above,
                lines,
            })
        },
    )
}

fn write_layer(w: &mut W, l: &Layer) {
    let Layer {
        frame,
        x,
        y,
        plots,
        texts,
        legend,
        shapes,
        color_scale,
        pictures,
        tables,
        polar,
        space,
        link,
        right_y,
        exchanged,
    } = l;
    w.open("layer");
    let Rect {
        x: fx,
        y: fy,
        width,
        height,
    } = *frame;
    w.line(&format!(
        "frame {} {} {} {}",
        num(fx),
        num(fy),
        num(width),
        num(height)
    ));
    if let Some(l) = link {
        w.line(&format!("link {} {}", l.layer, l.x));
    }
    w.open("axis x");
    write_axis(w, x);
    w.close();
    w.open("axis y");
    write_axis(w, y);
    w.close();
    for p in plots {
        w.open("plot");
        write_plot(w, p);
        w.close();
    }
    for t in texts {
        w.open("text-label");
        write_label(w, t);
        w.close();
    }
    match legend {
        Some(t) => {
            w.open("legend");
            write_label(w, t);
            w.close();
        }
        None => w.line("no-legend"),
    }
    for s in shapes {
        w.open("shape");
        write_shape(w, s);
        w.close();
    }
    w.line(&match color_scale {
        None => "color-scale none".to_string(),
        Some(ColorScale {
            plot,
            x,
            y,
            width,
            height,
            title,
            title_size,
            horizontal,
            labels_left,
            title_beside,
            labels,
        }) => {
            let mut s = format!(
                "color-scale {plot} {} {} {} {} {} {} {horizontal} {labels_left} {title_beside}",
                num(*x),
                num(*y),
                num(*width),
                num(*height),
                quote(title),
                num(*title_size)
            );
            for (i, t) in labels {
                let _ = write!(s, " {i} {}", quote(t));
            }
            s
        }
    });
    for pic in pictures {
        let Picture {
            from,
            to,
            width,
            height,
            rgba,
            vector: scene,
        } = pic;
        let mut hex = String::with_capacity(rgba.len() * 2);
        for b in rgba.iter() {
            let _ = write!(hex, "{b:02x}");
        }
        w.line(&format!(
            "picture {} {} {} {} {width} {height} {}",
            num(from.0),
            num(from.1),
            num(to.0),
            num(to.1),
            if hex.is_empty() { "-" } else { &hex }
        ));
        if let Some(scene) = scene {
            vector::write(w, scene);
        }
    }
    for t in tables {
        write_table(w, t);
    }
    if let Some(Polar {
        clockwise_from_top,
        radius_from_x,
    }) = polar
    {
        w.line(&format!("polar {clockwise_from_top} {radius_from_x}"));
    }
    if let Some(s) = space {
        write_space(w, s);
    }
    // Written only for a layer with two Y axes of its own.
    if let Some(a) = right_y {
        w.line("right-y");
        write_axis(w, a);
    }
    if *exchanged {
        w.line("exchanged");
    }
    w.close();
}

fn write_table(w: &mut W, t: &Table) {
    let Table {
        from,
        to,
        widths,
        heights,
        cells,
    } = t;
    w.line(&format!(
        "table {} {} {} {} {} {} {}",
        num(from.0),
        num(from.1),
        num(to.0),
        num(to.1),
        widths.len(),
        heights.len(),
        cells.len()
    ));
    for v in widths {
        w.line(&format!("table-column {}", num(*v)));
    }
    for v in heights {
        w.line(&format!("table-row {}", num(*v)));
    }
    for c in cells {
        let TableCell {
            row,
            col,
            rows,
            cols,
            text,
            align,
            header,
        } = c;
        let align = match align {
            TableAlign::Left => "left",
            TableAlign::Center => "center",
            TableAlign::Right => "right",
        };
        let text = match text {
            TableText::Fixed(s) => format!("text {}", quote(s)),
            TableText::Cell(r, k) => format!("cell {k} {}", colref(r)),
        };
        w.line(&format!(
            "table-cell {row} {col} {rows} {cols} {align} {header} {text}"
        ));
    }
}

fn read_table(p: &mut P) -> R<Table> {
    let mut a = p.take("table")?;
    let from = (a.num()?, a.num()?);
    let to = (a.num()?, a.num()?);
    let (ncols, nrows, ncells): (usize, usize, usize) = (a.int()?, a.int()?, a.int()?);
    if ncols > MAX_TABLE_SIDE || nrows > MAX_TABLE_SIDE || ncells > ncols * nrows {
        return a.err(&format!(
            "a table of {nrows} x {ncols} with {ncells} cells is past the ceiling"
        ));
    }
    a.done(())?;
    let sizes = |p: &mut P, key: &str, n: usize| -> R<Vec<f64>> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let mut a = p.take(key)?;
            let v = a.num()?;
            out.push(a.done(v)?);
        }
        Ok(out)
    };
    let widths = sizes(p, "table-column", ncols)?;
    let heights = sizes(p, "table-row", nrows)?;
    let mut cells = Vec::with_capacity(ncells);
    for _ in 0..ncells {
        let mut a = p.take("table-cell")?;
        let (row, col, rows, cols) = (a.int()?, a.int()?, a.int()?, a.int()?);
        let align = match a.word()?.as_str() {
            "left" => TableAlign::Left,
            "center" => TableAlign::Center,
            "right" => TableAlign::Right,
            other => return a.err(&format!("unknown alignment {other}")),
        };
        let header = a.boolean()?;
        let text = match a.word()?.as_str() {
            "text" => TableText::Fixed(a.string()?),
            "cell" => {
                let k = a.int()?;
                TableText::Cell(a.colref()?, k)
            }
            other => return a.err(&format!("unknown table text {other}")),
        };
        cells.push(a.done(TableCell {
            row,
            col,
            rows,
            cols,
            text,
            align,
            header,
        })?);
    }
    Ok(Table {
        from,
        to,
        widths,
        heights,
        cells,
    })
}

fn arrow(h: ArrowHead) -> String {
    match h {
        ArrowHead::None => "none".to_string(),
        ArrowHead::Filled { width, length } => format!("filled {} {}", num(width), num(length)),
        ArrowHead::Open { width, length } => format!("open {} {}", num(width), num(length)),
        ArrowHead::Bar { width } => format!("bar {}", num(width)),
        ArrowHead::Chevron { width, length } => format!("chevron {} {}", num(width), num(length)),
    }
}

fn write_shape(w: &mut W, s: &Shape) {
    let Shape {
        kind,
        anchor,
        from,
        to,
        color,
        width,
        dash,
        fill,
        begin,
        end,
        points,
    } = s;
    let opt_rgba = |c: &Option<Rgba>| c.map_or_else(|| "none".to_string(), rgba);
    w.line(&format!("kind {}", shape_kind_name(*kind)));
    w.line(&format!("anchor {}", anchor_name(*anchor)));
    w.line(&format!("from {} {}", num(from.0), num(from.1)));
    w.line(&format!("to {} {}", num(to.0), num(to.1)));
    w.line(&format!("color {}", opt_rgba(color)));
    w.line(&format!("width {}", num(*width)));
    let d: Vec<String> = dash.iter().map(|v| num(*v)).collect();
    w.line(format!("dash {}", d.join(" ")).trim_end());
    w.line(&format!("fill {}", opt_rgba(fill)));
    w.line(&format!("begin {}", arrow(*begin)));
    w.line(&format!("end-head {}", arrow(*end)));
    if !points.is_empty() {
        let p: Vec<String> = points
            .iter()
            .map(|(x, y)| format!("{} {}", num(*x), num(*y)))
            .collect();
        w.line(&format!("points {}", p.join(" ")));
    }
}

fn axis_line(l: &AxisLine) -> String {
    let AxisLine {
        shown,
        major,
        minor,
    } = *l;
    format!("{shown} {} {}", tick_name(major), tick_name(minor))
}

fn write_axis(w: &mut W, a: &Axis) {
    let Axis {
        from,
        to,
        scale,
        side,
        position,
        factor,
        tick_labels_hidden,
        major_step,
        minor_count,
        title,
        title_size,
        title_offset,
        label_size,
        title_font,
        label_font,
        label_rotation,
        line_width,
        opposite_color,
        opposite_width,
        breaks,
        line,
        opposite,
        categories,
        format,
        color,
        label_color,
        title_color,
        opposite_labels,
        label_formula,
        grid_major,
        grid_minor,
        tick_length,
    } = a;
    w.line(&format!("from {}", num(*from)));
    w.line(&format!("to {}", num(*to)));
    w.line(&format!("scale {}", scale_name(*scale)));
    w.line(&format!("side {}", side_name(*side)));
    w.line(&match position {
        AxisPosition::Frame => "position frame".to_string(),
        AxisPosition::Offset(v) => format!("position offset {}", num(*v)),
        AxisPosition::At(v) => format!("position at {}", num(*v)),
    });
    w.line(&format!("factor {}", opt_num(*factor)));
    w.line(&format!("tick-labels-hidden {tick_labels_hidden}"));
    w.line(&format!("major-step {}", opt_num(*major_step)));
    w.line(&format!("minor-count {minor_count}"));
    w.line(&format!("title {}", quote(title)));
    w.line(&format!("title-size {}", num(*title_size)));
    w.line(&format!("title-offset {}", opt_num(*title_offset)));
    w.line(&format!("label-size {}", num(*label_size)));
    write_font(w, "title-font", *title_font);
    write_font(w, "label-font", *label_font);
    if *label_rotation != 0.0 {
        w.line(&format!("label-rotation {}", num(*label_rotation)));
    }
    if *line_width != 0.0 {
        w.line(&format!("line-width {}", num(*line_width)));
    }
    if let Some(c) = opposite_color {
        w.line(&format!("opposite-color {}", rgba(*c)));
    }
    if let Some(v) = opposite_width {
        w.line(&format!("opposite-width {}", num(*v)));
    }
    for b in breaks {
        let AxisBreak {
            from,
            to,
            position,
            step_after,
            minor_after,
        } = *b;
        w.line(&format!(
            "break {} {} {} {} {}",
            num(from),
            num(to),
            num(position),
            opt_num(step_after),
            minor_after.map_or_else(|| "none".to_string(), |m| m.to_string())
        ));
    }
    w.line(&format!("line {}", axis_line(line)));
    w.line(&format!("opposite {}", axis_line(opposite)));
    w.line(&match categories {
        None => "categories none".to_string(),
        Some(Categories::Column(r)) => format!("categories column {}", colref(r)),
        Some(Categories::Names(names)) => {
            let mut s = "categories names".to_string();
            for n in names {
                s.push(' ');
                s.push_str(&quote(n));
            }
            s
        }
        Some(Categories::AtValues { at, labels }) => {
            format!("categories at-values {} {}", colref(at), colref(labels))
        }
        Some(Categories::Cells) => "categories cells".to_string(),
        Some(Categories::Table { inner, outer }) => {
            format!("categories table {} {}", colref(inner), colref(outer))
        }
        Some(Categories::BoxTable) => "categories box-table".to_string(),
    });
    let NumberFormat {
        decimals,
        decimal_comma,
        notation,
    } = *format;
    w.line(&format!(
        "format {} {decimal_comma} {}",
        decimals.map_or_else(|| "none".to_string(), |d| d.to_string()),
        notation_name(notation)
    ));
    w.line(&format!("color {}", rgba(*color)));
    w.line(&format!("label-color {}", rgba(*label_color)));
    w.line(&format!("title-color {}", rgba(*title_color)));
    if let Some(OppositeLabels { formula, title }) = opposite_labels {
        w.line(&format!(
            "opposite-labels {} {}",
            quote(formula),
            quote(title)
        ));
    }
    if let Some(f) = label_formula {
        w.line(&format!("label-formula {}", quote(f)));
    }
    for (key, g) in [("grid-major", grid_major), ("grid-minor", grid_minor)] {
        let GridLine {
            shown,
            color,
            style,
            width,
        } = *g;
        w.line(&format!(
            "{key} {shown} {} {style} {}",
            rgba(color),
            num(width)
        ));
    }
    w.line(&format!("tick-length {}", num(*tick_length)));
}

fn write_plot(w: &mut W, p: &Plot) {
    let Plot {
        name,
        kind,
        x,
        y,
        y_error,
        x_error,
        y_offset,
        x_offset,
        y_factor,
        x_sampling,
        style,
        rows,
        function,
        cells,
        heat,
        skipped,
    } = p;
    let opt_ref = |r: &Option<ColumnRef>| r.as_ref().map_or_else(|| "none".to_string(), colref);
    w.line(&format!("name {}", quote(name)));
    w.line(&format!("kind {}", kind_name(*kind)));
    w.line(&format!("x {}", opt_ref(x)));
    w.line(&format!("y {}", colref(y)));
    for hidden in skipped {
        w.line(&format!("skipped {}", colref(hidden)));
    }
    w.line(&format!("y-error {}", opt_ref(y_error)));
    w.line(&format!("x-error {}", opt_ref(x_error)));
    w.line(&format!("y-offset {}", num(*y_offset)));
    if *x_offset != 0.0 {
        w.line(&format!("x-offset {}", num(*x_offset)));
    }
    if let Some(f) = y_factor {
        w.line(&format!("y-factor {}", num(*f)));
    }
    if let Some((first, step)) = x_sampling {
        w.line(&format!("x-sampling {} {}", num(*first), num(*step)));
    }
    w.line(&match rows {
        None => "rows all".to_string(),
        Some((b, e)) => format!("rows {b} {e}"),
    });
    let PlotStyle {
        color,
        line_width,
        symbol,
        symbol_size,
        symbol_hollow,
        dash,
        connect,
        fill,
        symbol_color,
        symbol_fill,
        symbol_edge,
        error_bar,
        box_form,
        box_quartiles,
        box_mean,
        box_join,
        points,
        by_column,
        color_map,
        hatch,
        gradient,
        labels,
        area,
        percent,
        column_width,
        drop_lines,
        right_y,
    } = style;
    w.line(&format!("color {}", rgba(*color)));
    w.line(&format!("line-width {}", num(*line_width)));
    w.line(&format!("symbol {}", symbol_name(*symbol)));
    w.line(&format!("symbol-size {}", num(*symbol_size)));
    w.line(&format!("symbol-hollow {symbol_hollow}"));
    let d: Vec<String> = dash.iter().map(|v| num(*v)).collect();
    w.line(format!("dash {}", d.join(" ")).trim_end());
    w.line(&format!("connect {}", connect_name(*connect)));
    w.line(&format!(
        "fill {}",
        fill.map_or_else(|| "none".to_string(), rgba)
    ));
    let opt = |c: Option<Rgba>| c.map_or_else(|| "none".to_string(), rgba);
    if symbol_color.is_some() {
        w.line(&format!("symbol-color {}", opt(*symbol_color)));
    }
    if symbol_fill.is_some() {
        w.line(&format!("symbol-fill {}", opt(*symbol_fill)));
    }
    if let Some(e) = symbol_edge {
        w.line(&format!("symbol-edge {}", num(*e)));
    }
    if *box_form != BoxForm::Box {
        w.line(&format!("box-form {}", box_form_name(*box_form)));
    }
    if *box_quartiles != BoxQuartiles::Averaging {
        w.line(&format!(
            "box-quartiles {}",
            box_quartiles_name(*box_quartiles)
        ));
    }
    if *box_mean {
        w.line("box-mean");
    }
    if *box_join {
        w.line("box-join");
    }
    if let Some(e) = error_bar {
        w.line(&format!(
            "error-bar {} {} {}",
            num(e.width),
            num(e.cap),
            opt(e.color)
        ));
        if let Some(b) = e.band {
            w.line(&format!("error-band {} {}", opt(b.color), b.transparency));
        }
    }
    if *right_y {
        w.line("plot-right-y");
    }
    if let Some(Hatch { cross, color }) = hatch {
        w.line(&format!("hatch {cross} {}", opt(*color)));
    }
    if let Some(lightness) = gradient {
        w.line(&format!("gradient {lightness}"));
    }
    if let Some(a) = area {
        w.line(&format!(
            "area {} {} {}",
            opt(a.color),
            a.transparency,
            match a.to {
                AreaTo::Zero => "zero",
                AreaTo::Next => "next",
                AreaTo::Ends => "ends",
            }
        ));
    }
    if *percent {
        w.line("percent");
    }
    if let Some(w_) = column_width {
        w.line(&format!("column-width {}", num(*w_)));
    }
    if let Some(exodus_model::DropLines {
        to_next,
        width,
        color,
        dash,
    }) = drop_lines
    {
        let color = color.map_or_else(|| "none".into(), rgba);
        let d: Vec<String> = dash.iter().map(|v| num(*v)).collect();
        w.line(format!("drop-lines {} {color} {}", num(*width), d.join(" ")).trim_end());
        if *to_next {
            w.line("drop-next");
        }
    }
    if let Some(l) = labels {
        write_labels(w, l);
    }
    for PointStyle {
        row,
        color,
        fill,
        hollow,
        size,
    } in points
    {
        // Interior and size are written only when the point has one of its own.
        let rest = match (hollow, size) {
            (None, None) => String::new(),
            (Some(h), None) => format!(" {h}"),
            (h, Some(s)) => format!(
                " {} {}",
                h.map_or_else(|| "none".into(), |h| h.to_string()),
                num(*s)
            ),
        };
        w.line(&format!("point {row} {} {}{rest}", opt(*color), opt(*fill)));
    }
    write_color_map(w, color_map.as_ref());
    if let Some(by) = by_column {
        if let Some(c) = &by.size {
            w.line(&format!("size-column {}", colref(c)));
        }
        if let Some((c, map)) = &by.color {
            w.line(&format!("color-column {}", colref(c)));
            write_color_map(w, Some(map));
        }
    }
    if let Some(FunctionCurve { formula, x, y }) = function {
        w.line(&format!("function {}", quote(formula)));
        let p: Vec<String> = x
            .iter()
            .zip(y)
            .map(|(x, y)| format!("{} {}", num(*x), num(*y)))
            .collect();
        w.line(format!("function-points {}", p.join(" ")).trim_end());
    }
    if let Some(CellGrid {
        columns,
        rows: (b, e),
        across,
        down,
        rows_on_x,
        titles: (tx, ty),
    }) = cells
    {
        w.line(&format!(
            "cells {b} {e} {rows_on_x} {} {}",
            quote(tx),
            quote(ty)
        ));
        w.line(&match across {
            Across::Index => "cells-across index".to_string(),
            Across::Row(r) => format!("cells-across row {r}"),
            Across::LongName => "cells-across long-name".to_string(),
            Across::Comments => "cells-across comments".to_string(),
        });
        w.line(&format!("cells-down {}", opt_ref(down)));
        for c in columns {
            w.line(&format!("cells-column {}", colref(c)));
        }
    }
    if let Some(heat) = heat {
        write_heat(w, heat);
    }
}

const HEAT_DRAW: [(HeatDraw, &str); 4] = [
    (HeatDraw::Cells, "cells"),
    (HeatDraw::Filled, "filled"),
    (HeatDraw::Lines, "lines"),
    (HeatDraw::FilledLines, "filled-lines"),
];
const SCHEMES: [(Scheme, &str); 6] = [
    (Scheme::Viridis, "viridis"),
    (Scheme::Cividis, "cividis"),
    (Scheme::Magma, "magma"),
    (Scheme::Inferno, "inferno"),
    (Scheme::Grey, "grey"),
    (Scheme::BlueRed, "blue-red"),
];

fn write_heat(w: &mut W, heat: &Heat) {
    let Heat {
        xyz,
        draw,
        labels,
        levels,
        scheme,
        reverse,
        log,
        clip: (low, high),
        centre,
    } = heat;
    let draw = HEAT_DRAW.iter().find(|d| d.0 == *draw).map_or("", |d| d.1);
    let scheme = SCHEMES.iter().find(|d| d.0 == *scheme).map_or("", |d| d.1);
    w.line(&format!(
        "heat {draw} {labels} {scheme} {reverse} {log} {} {} {}",
        num(*low),
        num(*high),
        num(*centre)
    ));
    w.line(&match levels {
        Levels::Auto => "heat-levels auto".to_string(),
        Levels::Count(n) => format!("heat-levels count {n}"),
        Levels::Between { from, to, count } => {
            format!("heat-levels between {} {} {count}", num(*from), num(*to))
        }
        Levels::Step(s) => format!("heat-levels step {}", num(*s)),
    });
    if let Some(Xyz { y, size }) = xyz {
        let size = size.map_or_else(|| "auto".to_string(), |(a, b)| format!("{a} {b}"));
        w.line(&format!("heat-size {size}"));
        w.line(&format!("heat-y {}", colref(y)));
    }
}

fn read_heat(p: &mut P) -> R<Option<Box<Heat>>> {
    if p.peek() != Some("heat") {
        return Ok(None);
    }
    let mut a = p.take("heat")?;
    let word = a.word()?;
    let Some(draw) = HEAT_DRAW.iter().find(|d| d.1 == word).map(|d| d.0) else {
        return a.err(&format!("`{word}` is no way to draw a heatmap"));
    };
    let labels = a.boolean()?;
    let word = a.word()?;
    let Some(scheme) = SCHEMES.iter().find(|d| d.1 == word).map(|d| d.0) else {
        return a.err(&format!("`{word}` is no colour map"));
    };
    let v = (a.boolean()?, a.boolean()?, (a.num()?, a.num()?), a.num()?);
    let (reverse, log, clip, centre) = a.done(v)?;
    let mut a = p.take("heat-levels")?;
    let levels = match a.word()?.as_str() {
        "auto" => Levels::Auto,
        "count" => Levels::Count(a.int()?),
        "between" => Levels::Between {
            from: a.num()?,
            to: a.num()?,
            count: a.int()?,
        },
        "step" => Levels::Step(a.num()?),
        w => return a.err(&format!("`{w}` is no choice of levels")),
    };
    let levels = a.done(levels)?;
    let xyz = if p.peek() == Some("heat-size") {
        let mut a = p.take("heat-size")?;
        let word = a.word()?;
        let size = if word == "auto" {
            None
        } else {
            let Ok(columns) = word.parse() else {
                return a.err(&format!("`{word}` is no grid size"));
            };
            Some((columns, a.int()?))
        };
        let size = a.done(size)?;
        let mut a = p.take("heat-y")?;
        let y = a.colref()?;
        Some(Xyz {
            y: a.done(y)?,
            size,
        })
    } else {
        None
    };
    Ok(Some(Box::new(Heat {
        xyz,
        draw,
        labels,
        levels,
        scheme,
        reverse,
        log,
        clip,
        centre,
    })))
}

/// A font as one line; the default font has none.
fn write_font(w: &mut W, key: &str, font: Option<Font>) {
    match font {
        Some(Font::Arial) => w.line(&format!("{key} arial")),
        Some(Font::TimesNewRoman) => w.line(&format!("{key} times-new-roman")),
        None => {}
    }
}

/// The line [`write_font`] wrote, if it is next.
fn read_font(p: &mut P, key: &str) -> R<Option<Font>> {
    if p.peek() != Some(key) {
        return Ok(None);
    }
    let mut a = p.take(key)?;
    let font = match a.word()?.as_str() {
        "arial" => Font::Arial,
        "times-new-roman" => Font::TimesNewRoman,
        w => return a.err(&format!("`{w}` is not a font")),
    };
    a.done(Some(font))
}

fn write_label(w: &mut W, t: &TextLabel) {
    let TextLabel {
        text,
        x,
        y,
        size,
        rotation,
        color,
        font,
        frame,
        sample_length,
        sample_width,
    } = t;
    w.line(&format!("text {}", quote(text)));
    w.line(&format!("x {}", num(*x)));
    w.line(&format!("y {}", num(*y)));
    w.line(&format!("size {}", num(*size)));
    w.line(&format!("rotation {}", num(*rotation)));
    w.line(&format!("color {}", rgba(*color)));
    write_font(w, "font", *font);
    let opt = |c: Option<Rgba>| c.map_or_else(|| "none".to_string(), rgba);
    w.line(&match frame {
        None => "frame none".to_string(),
        Some(TextFrame {
            border,
            width,
            fill,
        }) => format!("frame {} {} {}", opt(*border), num(*width), opt(*fill)),
    });
    if (*sample_length, *sample_width) != (0.0, 0.0) {
        w.line(&format!(
            "sample {} {}",
            num(*sample_length),
            num(*sample_width)
        ));
    }
}

// -- reading ---------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
}

/// The tokens of one line: bare words and quoted strings. `None` for an empty or comment line.
fn tokens(line: &str, no: usize) -> Result<Option<Vec<Tok>>, String> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with('#') {
        return Ok(None);
    }
    let mut out = Vec::new();
    let mut it = t.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_whitespace() {
            it.next();
            continue;
        }
        if c == '"' {
            it.next();
            let mut s = String::new();
            loop {
                let Some(c) = it.next() else {
                    return Err(format!("line {no}: a string is not closed"));
                };
                match c {
                    '"' => break,
                    '\\' => match it.next() {
                        Some('"') => s.push('"'),
                        Some('\\') => s.push('\\'),
                        Some('n') => s.push('\n'),
                        Some('r') => s.push('\r'),
                        Some('t') => s.push('\t'),
                        Some('u') => {
                            if it.next() != Some('{') {
                                return Err(format!("line {no}: \\u must be followed by {{"));
                            }
                            let mut hex = String::new();
                            loop {
                                match it.next() {
                                    Some('}') => break,
                                    Some(h) if h.is_ascii_hexdigit() && hex.len() < 6 => {
                                        hex.push(h);
                                    }
                                    _ => return Err(format!("line {no}: a bad \\u{{...}} escape")),
                                }
                            }
                            let ch = u32::from_str_radix(&hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .ok_or_else(|| {
                                    format!("line {no}: \\u{{{hex}}} is no character")
                                })?;
                            s.push(ch);
                        }
                        _ => return Err(format!("line {no}: an unknown escape in a string")),
                    },
                    c => s.push(c),
                }
                if s.len() > MAX_STRING {
                    return Err(format!(
                        "line {no}: a string longer than {MAX_STRING} bytes"
                    ));
                }
            }
            out.push(Tok::Str(s));
        } else {
            let mut s = String::new();
            while let Some(&c) = it.peek() {
                if c.is_whitespace() || c == '"' {
                    break;
                }
                s.push(c);
                it.next();
            }
            out.push(Tok::Word(s));
        }
    }
    Ok(Some(out))
}

struct Line {
    no: usize,
    toks: Vec<Tok>,
}

struct P {
    lines: Vec<Line>,
    i: usize,
    /// The file's version: what a column reference holds.
    version: u32,
}

type R<T> = Result<T, String>;

impl P {
    fn at(&self) -> usize {
        self.lines
            .get(self.i)
            .or(self.lines.last())
            .map_or(0, |l| l.no)
    }

    fn err<T>(&self, what: &str) -> R<T> {
        Err(format!("line {}: {what}", self.at()))
    }

    /// The key of the line at hand, without taking it.
    fn peek(&self) -> Option<&str> {
        match self.lines.get(self.i)?.toks.first()? {
            Tok::Word(w) => Some(w.as_str()),
            Tok::Str(_) => None,
        }
    }

    /// Takes the line at hand, which must start with `key` (one or two words), and returns
    /// what follows it.
    fn take(&mut self, key: &str) -> R<Args> {
        let words: Vec<&str> = key.split(' ').collect();
        let Some(l) = self.lines.get(self.i) else {
            return Err(format!(
                "line {}: the file ends where `{key}` was expected",
                self.at()
            ));
        };
        let matches = words.len() <= l.toks.len()
            && words
                .iter()
                .zip(&l.toks)
                .all(|(w, t)| matches!(t, Tok::Word(x) if x == w));
        if !matches {
            return self.err(&format!("`{key}` was expected"));
        }
        let args = Args {
            no: l.no,
            key: key.to_string(),
            toks: l.toks[words.len()..].to_vec(),
            i: 0,
            version: self.version,
        };
        self.i += 1;
        Ok(args)
    }
}

/// What follows a key on one line, taken in order.
struct Args {
    no: usize,
    key: String,
    toks: Vec<Tok>,
    i: usize,
    version: u32,
}

impl Args {
    fn err<T>(&self, what: &str) -> R<T> {
        Err(format!("line {}: `{}`: {what}", self.no, self.key))
    }

    fn word(&mut self) -> R<String> {
        match self.toks.get(self.i) {
            Some(Tok::Word(w)) => {
                self.i += 1;
                Ok(w.clone())
            }
            _ => self.err("a word is missing"),
        }
    }

    fn string(&mut self) -> R<String> {
        match self.toks.get(self.i) {
            Some(Tok::Str(s)) => {
                self.i += 1;
                Ok(s.clone())
            }
            _ => self.err("a quoted string is missing"),
        }
    }

    fn num(&mut self) -> R<f64> {
        let w = self.word()?;
        w.parse::<f64>()
            .or_else(|_| self.err(&format!("`{w}` is not a number")))
    }

    fn opt_num(&mut self) -> R<Option<f64>> {
        if matches!(self.toks.get(self.i), Some(Tok::Word(w)) if w == "none") {
            self.i += 1;
            return Ok(None);
        }
        self.num().map(Some)
    }

    fn int<T: std::str::FromStr>(&mut self) -> R<T> {
        let w = self.word()?;
        w.parse::<T>()
            .or_else(|_| self.err(&format!("`{w}` is not a whole number in range")))
    }

    fn boolean(&mut self) -> R<bool> {
        match self.word()?.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            w => self.err(&format!("`{w}` is neither true nor false")),
        }
    }

    fn named<T>(&mut self, parse: fn(&str) -> Option<T>) -> R<T> {
        let w = self.word()?;
        match parse(&w) {
            Some(v) => Ok(v),
            None => self.err(&format!("`{w}` is not known")),
        }
    }

    /// Book, its window id (from version 2; `0` for none), sheet, column. A version 1 file
    /// names the book by name only: its id is none and the window finds the book by name.
    fn colref(&mut self) -> R<ColumnRef> {
        let book = self.string()?;
        let book_id = if self.version >= 2 {
            WindowId(self.int::<u32>()?)
        } else {
            WindowId::NONE
        };
        Ok(ColumnRef {
            book,
            book_id,
            sheet: self.string()?,
            column: self.string()?,
        })
    }

    fn opt_colref(&mut self) -> R<Option<ColumnRef>> {
        if matches!(self.toks.get(self.i), Some(Tok::Word(w)) if w == "none") {
            self.i += 1;
            return Ok(None);
        }
        self.colref().map(Some)
    }

    fn rgba(&mut self) -> R<Rgba> {
        Ok(Rgba(self.int()?, self.int()?, self.int()?, self.int()?))
    }

    fn more(&self) -> bool {
        self.i < self.toks.len()
    }

    /// Nothing may be left on the line.
    fn done<T>(self, v: T) -> R<T> {
        if self.more() {
            return self.err("more on the line than expected");
        }
        Ok(v)
    }
}

/// The graphs of a companion file's text, in their order.
pub fn parse(text: &str) -> Result<Vec<Stored>, Unusable> {
    if text.len() > MAX_BYTES {
        return Err(Unusable::Broken(format!(
            "the file is larger than {} MiB",
            MAX_BYTES >> 20
        )));
    }
    // The version first, on its own: a newer file is refused before anything else is judged.
    let Some((k, first)) = text
        .lines()
        .enumerate()
        .find(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
    else {
        return Err(Unusable::Broken("the file is empty".into()));
    };
    let mut head = first.split_whitespace();
    let version = match (head.next(), head.next(), head.next()) {
        (Some(MAGIC | LEGACY_MAGIC), Some(v), None) => v.parse::<u32>().ok(),
        _ => None,
    };
    let Some(version) = version else {
        return Err(Unusable::Broken(format!(
            "line {}: not a companion file: it must start with `{MAGIC} {VERSION}`",
            k + 1
        )));
    };
    if version > VERSION {
        return Err(Unusable::Newer(version));
    }
    if version < 1 {
        return Err(Unusable::Broken(format!(
            "version {version} does not exist"
        )));
    }
    let mut lines = Vec::new();
    for (k, l) in text.lines().enumerate() {
        if let Some(toks) = tokens(l, k + 1).map_err(Unusable::Broken)? {
            lines.push(Line { no: k + 1, toks });
        }
    }
    let mut p = P {
        lines,
        i: 1,
        version,
    };
    let mut out = Vec::new();
    while p.i < p.lines.len() {
        if out.len() >= MAX_GRAPHS {
            return Err(Unusable::Broken(format!("more than {MAX_GRAPHS} graphs")));
        }
        out.push(read_stored(&mut p).map_err(Unusable::Broken)?);
    }
    Ok(out)
}

fn read_end(p: &mut P) -> R<()> {
    p.take("end")?.done(())
}

fn read_stored(p: &mut P) -> R<Stored> {
    p.take("graph")?.done(())?;
    let mut a = p.take("folder")?;
    let mut folder = Vec::new();
    while a.more() {
        if folder.len() >= MAX_FOLDER_DEPTH {
            return a.err(&format!("more than {MAX_FOLDER_DEPTH} folders deep"));
        }
        folder.push(a.string()?);
    }
    let graph = read_graph(p)?;
    read_end(p)?;
    Ok(Stored { folder, graph })
}

fn read_graph(p: &mut P) -> R<Graph> {
    let name = {
        let mut a = p.take("name")?;
        let v = a.string()?;
        a.done(v)?
    };
    let label = {
        let mut a = p.take("label")?;
        let v = a.string()?;
        a.done(v)?
    };
    let width = one_num(p, "width")?;
    let height = one_num(p, "height")?;
    let layout = if p.peek() == Some("layout-page") {
        p.take("layout-page")?.done(())?;
        let mut placed = Vec::new();
        while p.peek() == Some("placed") {
            if placed.len() >= MAX_SHAPES {
                return p.err("too many placed windows");
            }
            let mut a = p.take("placed")?;
            let frame = Rect {
                x: a.num()?,
                y: a.num()?,
                width: a.num()?,
                height: a.num()?,
            };
            let id = a.int::<u32>()?;
            let name = a.string()?;
            placed.push(a.done(Placed {
                frame,
                name,
                window: (id != 0).then_some(WindowId(id)),
            })?);
        }
        Some(placed)
    } else {
        None
    };
    let mut layers = Vec::new();
    while p.peek() == Some("layer") {
        if layers.len() >= MAX_LAYERS {
            return p.err(&format!("more than {MAX_LAYERS} layers"));
        }
        layers.push(read_layer(p)?);
    }
    Ok(Graph {
        id: WindowId::NONE,
        name,
        label,
        width,
        height,
        layers,
        layout,
    })
}

fn one_num(p: &mut P, key: &str) -> R<f64> {
    let mut a = p.take(key)?;
    let v = a.num()?;
    a.done(v)
}

fn one_opt_num(p: &mut P, key: &str) -> R<Option<f64>> {
    let mut a = p.take(key)?;
    let v = a.opt_num()?;
    a.done(v)
}

fn one_bool(p: &mut P, key: &str) -> R<bool> {
    let mut a = p.take(key)?;
    let v = a.boolean()?;
    a.done(v)
}

fn one_string(p: &mut P, key: &str) -> R<String> {
    let mut a = p.take(key)?;
    let v = a.string()?;
    a.done(v)
}

fn one_named<T>(p: &mut P, key: &str, parse: fn(&str) -> Option<T>) -> R<T> {
    let mut a = p.take(key)?;
    let v = a.named(parse)?;
    a.done(v)
}

fn one_rgba(p: &mut P, key: &str) -> R<Rgba> {
    let mut a = p.take(key)?;
    let v = a.rgba()?;
    a.done(v)
}

fn read_layer(p: &mut P) -> R<Layer> {
    p.take("layer")?.done(())?;
    let frame = {
        let mut a = p.take("frame")?;
        let r = Rect {
            x: a.num()?,
            y: a.num()?,
            width: a.num()?,
            height: a.num()?,
        };
        a.done(r)?
    };
    // Layer links came later; most layers have none.
    let link = if p.peek() == Some("link") {
        let mut a = p.take("link")?;
        let v = Link {
            layer: a.int()?,
            x: a.boolean()?,
        };
        Some(a.done(v)?)
    } else {
        None
    };
    p.take("axis x")?.done(())?;
    let x = read_axis(p)?;
    read_end(p)?;
    p.take("axis y")?.done(())?;
    let y = read_axis(p)?;
    read_end(p)?;
    let mut plots = Vec::new();
    while p.peek() == Some("plot") {
        if plots.len() >= MAX_PLOTS {
            return p.err(&format!("more than {MAX_PLOTS} plots in a layer"));
        }
        p.take("plot")?.done(())?;
        plots.push(read_plot(p)?);
        read_end(p)?;
    }
    let mut texts = Vec::new();
    while p.peek() == Some("text-label") {
        if texts.len() >= MAX_LABELS {
            return p.err(&format!("more than {MAX_LABELS} text labels in a layer"));
        }
        p.take("text-label")?.done(())?;
        texts.push(read_label(p)?);
        read_end(p)?;
    }
    let legend = if p.peek() == Some("legend") {
        p.take("legend")?.done(())?;
        let t = read_label(p)?;
        read_end(p)?;
        Some(t)
    } else {
        p.take("no-legend")?.done(())?;
        None
    };
    let mut shapes = Vec::new();
    while p.peek() == Some("shape") {
        if shapes.len() >= MAX_SHAPES {
            return p.err(&format!("more than {MAX_SHAPES} shapes in a layer"));
        }
        p.take("shape")?.done(())?;
        shapes.push(read_shape(p)?);
        read_end(p)?;
    }
    let color_scale = {
        let mut a = p.take("color-scale")?;
        if matches!(a.toks.as_slice(), [Tok::Word(w)] if w == "none") {
            a.i = 1;
            a.done(None)?
        } else {
            let mut c = ColorScale {
                plot: a.int()?,
                x: a.num()?,
                y: a.num()?,
                width: a.num()?,
                height: a.num()?,
                ..ColorScale::default()
            };
            // The title came later, and the layout with the labels after it; a line without
            // them has none.
            if a.more() {
                c.title = a.string()?;
            }
            if a.more() {
                c.title_size = a.num()?;
                c.horizontal = a.boolean()?;
                c.labels_left = a.boolean()?;
                c.title_beside = a.boolean()?;
            }
            while a.more() {
                if c.labels.len() >= MAX_NAMES {
                    return a.err(&format!("more than {MAX_NAMES} scale labels"));
                }
                c.labels.push((a.int()?, a.string()?));
            }
            a.done(Some(c))?
        }
    };
    // Pictures came later; most layers have none.
    let mut pictures = Vec::new();
    while p.peek() == Some("picture") {
        if pictures.len() >= MAX_PICTURES {
            return p.err(&format!("more than {MAX_PICTURES} pictures in a layer"));
        }
        let mut a = p.take("picture")?;
        let from = (a.num()?, a.num()?);
        let to = (a.num()?, a.num()?);
        let width: u32 = a.int()?;
        let height: u32 = a.int()?;
        let pixels = (width as usize).checked_mul(height as usize);
        if pixels.is_none_or(|n| n > MAX_PICTURE_PIXELS) {
            return a.err(&format!(
                "a picture of {width} x {height} pixels is past the ceiling of {MAX_PICTURE_PIXELS}"
            ));
        }
        let want = pixels.unwrap_or(0) * 4;
        let hex = a.word()?;
        let hex = if hex == "-" { String::new() } else { hex };
        if hex.len() != want * 2 {
            return a.err(&format!(
                "a picture of {width} x {height} pixels needs {} hex digits, not {}",
                want * 2,
                hex.len()
            ));
        }
        let mut rgba = Vec::with_capacity(want);
        for pair in hex.as_bytes().as_chunks::<2>().0 {
            let v = std::str::from_utf8(pair)
                .ok()
                .and_then(|t| u8::from_str_radix(t, 16).ok());
            match v {
                Some(v) => rgba.push(v),
                None => return a.err("a picture's pixels are not hex digits"),
            }
        }
        let mut pic = Picture {
            from,
            to,
            width,
            height,
            rgba: std::sync::Arc::new(rgba),
            vector: None,
        };
        a.done(())?;
        if p.peek() == Some("vector") {
            pic.vector = Some(std::sync::Arc::new(vector::read(p)?));
        }
        pictures.push(pic);
    }
    // Tables came later still.
    let mut tables = Vec::new();
    while p.peek() == Some("table") {
        if tables.len() >= MAX_PICTURES {
            return p.err(&format!("more than {MAX_PICTURES} tables in a layer"));
        }
        tables.push(read_table(p)?);
    }
    // Polar axes came later still; absent is the usual.
    let polar = if p.peek() == Some("polar") {
        let mut a = p.take("polar")?;
        let v = Polar {
            clockwise_from_top: a.boolean()?,
            radius_from_x: a.boolean()?,
        };
        Some(a.done(v)?)
    } else {
        None
    };
    // 3D layers came after polar ones; absent is the usual.
    let space = if p.peek() == Some("space") {
        Some(Box::new(read_space(p)?))
    } else {
        None
    };
    let right_y = if p.peek() == Some("right-y") {
        p.take("right-y")?.done(())?;
        Some(Box::new(read_axis(p)?))
    } else {
        None
    };
    let exchanged = p.peek() == Some("exchanged");
    if exchanged {
        p.take("exchanged")?.done(())?;
    }
    read_end(p)?;
    Ok(Layer {
        frame,
        x,
        y,
        plots,
        texts,
        legend,
        shapes,
        color_scale,
        pictures,
        tables,
        polar,
        space,
        link,
        right_y,
        exchanged,
    })
}

fn read_drop_lines(p: &mut P) -> R<exodus_model::DropLines> {
    let mut a = p.take("drop-lines")?;
    let width = a.num()?;
    let color = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
        a.i += 1;
        None
    } else {
        Some(a.rgba()?)
    };
    let mut dash = Vec::new();
    while a.more() {
        if dash.len() >= MAX_DASH {
            return a.err(&format!("more than {MAX_DASH} dash lengths"));
        }
        dash.push(a.num()?);
    }
    Ok(exodus_model::DropLines {
        to_next: false,
        width,
        color,
        dash,
    })
}

fn read_dash(p: &mut P) -> R<Vec<f64>> {
    let mut a = p.take("dash")?;
    let mut v = Vec::new();
    while a.more() {
        if v.len() >= MAX_DASH {
            return a.err(&format!("more than {MAX_DASH} dash lengths"));
        }
        v.push(a.num()?);
    }
    Ok(v)
}

fn one_opt_rgba(p: &mut P, key: &str) -> R<Option<Rgba>> {
    let mut a = p.take(key)?;
    let v = if matches!(a.toks.first(), Some(Tok::Word(w)) if w == "none") {
        a.i = 1;
        None
    } else {
        Some(a.rgba()?)
    };
    a.done(v)
}

fn one_pair(p: &mut P, key: &str) -> R<(f64, f64)> {
    let mut a = p.take(key)?;
    let v = (a.num()?, a.num()?);
    a.done(v)
}

fn read_arrow(p: &mut P, key: &str) -> R<ArrowHead> {
    let mut a = p.take(key)?;
    let v = match a.word()?.as_str() {
        "none" => ArrowHead::None,
        "filled" => ArrowHead::Filled {
            width: a.num()?,
            length: a.num()?,
        },
        "open" => ArrowHead::Open {
            width: a.num()?,
            length: a.num()?,
        },
        "bar" => ArrowHead::Bar { width: a.num()? },
        "chevron" => ArrowHead::Chevron {
            width: a.num()?,
            length: a.num()?,
        },
        w => return a.err(&format!("`{w}` is not an arrow head")),
    };
    a.done(v)
}

fn read_shape(p: &mut P) -> R<Shape> {
    Ok(Shape {
        kind: one_named(p, "kind", parse_shape_kind)?,
        anchor: one_named(p, "anchor", parse_anchor)?,
        from: one_pair(p, "from")?,
        to: one_pair(p, "to")?,
        color: one_opt_rgba(p, "color")?,
        width: one_num(p, "width")?,
        dash: read_dash(p)?,
        fill: one_opt_rgba(p, "fill")?,
        begin: read_arrow(p, "begin")?,
        end: read_arrow(p, "end-head")?,
        points: if p.peek() == Some("points") {
            read_points(p)?
        } else {
            Vec::new()
        },
    })
}

/// A polygon's corners, `x y` pairs on one line.
fn read_points(p: &mut P) -> R<Vec<(f64, f64)>> {
    let mut a = p.take("points")?;
    let mut v = Vec::new();
    while a.more() {
        if v.len() >= MAX_POLYGON_POINTS {
            return a.err(&format!("more than {MAX_POLYGON_POINTS} polygon points"));
        }
        v.push((a.num()?, a.num()?));
    }
    Ok(v)
}

fn read_axis_line(p: &mut P, key: &str) -> R<AxisLine> {
    let mut a = p.take(key)?;
    let l = AxisLine {
        shown: a.boolean()?,
        major: a.named(parse_tick)?,
        minor: a.named(parse_tick)?,
    };
    a.done(l)
}

fn read_axis(p: &mut P) -> R<Axis> {
    let from = one_num(p, "from")?;
    let to = one_num(p, "to")?;
    let scale = one_named(p, "scale", parse_scale)?;
    let side = one_named(p, "side", parse_side)?;
    let position = {
        let mut a = p.take("position")?;
        let v = match a.word()?.as_str() {
            "frame" => AxisPosition::Frame,
            "offset" => AxisPosition::Offset(a.num()?),
            "at" => AxisPosition::At(a.num()?),
            w => return a.err(&format!("`{w}` is not a position")),
        };
        a.done(v)?
    };
    let factor = one_opt_num(p, "factor")?;
    let tick_labels_hidden = one_bool(p, "tick-labels-hidden")?;
    let major_step = one_opt_num(p, "major-step")?;
    let minor_count = {
        let mut a = p.take("minor-count")?;
        let v = a.int::<u32>()?;
        a.done(v)?
    };
    let title = one_string(p, "title")?;
    let title_size = one_num(p, "title-size")?;
    let title_offset = one_opt_num(p, "title-offset")?;
    let label_size = one_num(p, "label-size")?;
    let title_font = read_font(p, "title-font")?;
    let label_font = read_font(p, "label-font")?;
    let label_rotation = if p.peek() == Some("label-rotation") {
        one_num(p, "label-rotation")?
    } else {
        0.0
    };
    let line_width = if p.peek() == Some("line-width") {
        one_num(p, "line-width")?
    } else {
        0.0
    };
    // The opposite line's own look came later; absent follows the axis.
    let opposite_color = if p.peek() == Some("opposite-color") {
        Some(one_rgba(p, "opposite-color")?)
    } else {
        None
    };
    let opposite_width = if p.peek() == Some("opposite-width") {
        Some(one_num(p, "opposite-width")?)
    } else {
        None
    };
    let mut breaks = Vec::new();
    while p.peek() == Some("break") {
        if breaks.len() >= MAX_BREAKS {
            return p.err(&format!("more than {MAX_BREAKS} axis breaks"));
        }
        let mut a = p.take("break")?;
        let (from, to, position) = (a.num()?, a.num()?, a.num()?);
        // The segment's own step and minor count came later; a line without them keeps the
        // axis's.
        let (step_after, minor_after) = if a.more() {
            let step = a.opt_num()?;
            let minor = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
                a.i += 1;
                None
            } else {
                Some(a.int::<u32>()?)
            };
            (step, minor)
        } else {
            (None, None)
        };
        let b = AxisBreak {
            from,
            to,
            position,
            step_after,
            minor_after,
        };
        breaks.push(a.done(b)?);
    }
    let line = read_axis_line(p, "line")?;
    let opposite = read_axis_line(p, "opposite")?;
    let categories = {
        let mut a = p.take("categories")?;
        let v = match a.word()?.as_str() {
            "none" => None,
            "column" => Some(Categories::Column(a.colref()?)),
            "names" => {
                let mut names = Vec::new();
                while a.more() {
                    if names.len() >= MAX_NAMES {
                        return a.err(&format!("more than {MAX_NAMES} names"));
                    }
                    names.push(a.string()?);
                }
                Some(Categories::Names(names))
            }
            "at-values" => Some(Categories::AtValues {
                at: a.colref()?,
                labels: a.colref()?,
            }),
            "cells" => Some(Categories::Cells),
            "table" => Some(Categories::Table {
                inner: a.colref()?,
                outer: a.colref()?,
            }),
            "box-table" => Some(Categories::BoxTable),
            w => return a.err(&format!("`{w}` is not a kind of categories")),
        };
        a.done(v)?
    };
    let format = {
        let mut a = p.take("format")?;
        let decimals = match a.word()?.as_str() {
            "none" => None,
            w => Some(
                w.parse::<u8>()
                    .or_else(|_| a.err(&format!("`{w}` is not a number of decimals")))?,
            ),
        };
        let f = NumberFormat {
            decimals,
            decimal_comma: a.boolean()?,
            notation: a.named(parse_notation)?,
        };
        a.done(f)?
    };
    let color = one_rgba(p, "color")?;
    let label_color = one_rgba(p, "label-color")?;
    let title_color = one_rgba(p, "title-color")?;
    // Labels on the opposite side came later; absent is the usual.
    let opposite_labels = if p.peek() == Some("opposite-labels") {
        let mut a = p.take("opposite-labels")?;
        let v = OppositeLabels {
            formula: a.string()?,
            title: a.string()?,
        };
        Some(a.done(v)?)
    } else {
        None
    };
    let label_formula = if p.peek() == Some("label-formula") {
        let mut a = p.take("label-formula")?;
        let f = a.string()?;
        Some(a.done(f)?)
    } else {
        None
    };
    // Grid lines and the tick length came later; absent is none and the default length.
    let mut grids = [GridLine::default(); 2];
    for (g, key) in grids.iter_mut().zip(["grid-major", "grid-minor"]) {
        if p.peek() == Some(key) {
            let mut a = p.take(key)?;
            let v = GridLine {
                shown: a.boolean()?,
                color: a.rgba()?,
                style: a.int::<u8>()?,
                width: a.num()?,
            };
            *g = a.done(v)?;
        }
    }
    let tick_length = if p.peek() == Some("tick-length") {
        one_num(p, "tick-length")?
    } else {
        0.0
    };
    Ok(Axis {
        from,
        to,
        scale,
        side,
        position,
        factor,
        tick_labels_hidden,
        major_step,
        minor_count,
        title,
        title_size,
        title_offset,
        label_size,
        title_font,
        label_font,
        label_rotation,
        line_width,
        opposite_color,
        opposite_width,
        breaks,
        line,
        opposite,
        categories,
        format,
        color,
        label_color,
        title_color,
        opposite_labels,
        label_formula,
        grid_major: grids[0],
        grid_minor: grids[1],
        tick_length,
    })
}

/// Rows of a plot that can be labelled one by one.
const MAX_LABEL_ROWS: usize = 10_000;

const LABEL_AT: [(&str, LabelAt); 5] = [
    ("above", LabelAt::Above),
    ("below", LabelAt::Below),
    ("left", LabelAt::Left),
    ("right", LabelAt::Right),
    ("center", LabelAt::Center),
];

/// `labels FROM AT SIZE DECIMALS AVOID COLOUR`, `labels-column` for a column source and
/// `labels-rows` for single points.
fn write_labels(w: &mut W, l: &PointLabels) {
    let PointLabels {
        from,
        at,
        size,
        color,
        decimals,
        avoid_overlap,
        offset,
        font,
        rotation,
        rows,
    } = l;
    let name = match from {
        LabelFrom::Y => "y",
        LabelFrom::X => "x",
        LabelFrom::Row => "row",
        LabelFrom::Column(_) => "column",
    };
    let at = LABEL_AT
        .iter()
        .find(|a| a.1 == *at)
        .map_or("above", |a| a.0);
    w.line(&format!(
        "labels {name} {at} {} {} {avoid_overlap} {}",
        num(*size),
        decimals.map_or_else(|| "none".to_string(), |d| d.to_string()),
        color.map_or_else(|| "none".to_string(), rgba)
    ));
    if let LabelFrom::Column(c) = from {
        w.line(&format!("labels-column {}", colref(c)));
    }
    if *offset != (0, 0) {
        w.line(&format!("labels-offset {} {}", offset.0, offset.1));
    }
    write_font(w, "labels-font", *font);
    if *rotation != 0 {
        w.line(&format!("labels-rotation {rotation}"));
    }
    if !rows.is_empty() {
        let r: Vec<String> = rows.iter().map(usize::to_string).collect();
        w.line(&format!("labels-rows {}", r.join(" ")));
    }
}

fn read_labels(p: &mut P) -> R<Option<PointLabels>> {
    if p.peek() != Some("labels") {
        return Ok(None);
    }
    let mut a = p.take("labels")?;
    let from = a.word()?;
    let at = a.word()?;
    let size = a.num()?;
    let decimals = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
        a.i += 1;
        None
    } else {
        Some(a.int::<u8>()?)
    };
    let avoid_overlap = a.boolean()?;
    let color = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
        a.i += 1;
        None
    } else {
        Some(a.rgba()?)
    };
    let Some(at) = LABEL_AT.iter().find(|x| x.0 == at).map(|x| x.1) else {
        return a.err("an unknown label position");
    };
    let from = match from.as_str() {
        "y" => LabelFrom::Y,
        "x" => LabelFrom::X,
        "row" => LabelFrom::Row,
        "column" => {
            a.done(())?;
            let mut c = p.take("labels-column")?;
            let r = c.colref()?;
            LabelFrom::Column(c.done(r)?)
        }
        _ => return a.err("an unknown label source"),
    };
    let mut offset = (0, 0);
    if p.peek() == Some("labels-offset") {
        let mut a = p.take("labels-offset")?;
        let both = (a.int::<i16>()?, a.int::<i16>()?);
        offset = a.done(both)?;
    }
    let font = read_font(p, "labels-font")?;
    let mut rotation = 0;
    if p.peek() == Some("labels-rotation") {
        let mut a = p.take("labels-rotation")?;
        let degrees = a.int::<i16>()?;
        rotation = a.done(degrees)?;
    }
    let mut rows = Vec::new();
    if p.peek() == Some("labels-rows") {
        let mut r = p.take("labels-rows")?;
        while r.more() {
            if rows.len() >= MAX_LABEL_ROWS {
                return r.err("too many labelled rows");
            }
            rows.push(r.int::<usize>()?);
        }
        rows.sort_unstable();
        r.done(())?;
    }
    Ok(Some(PointLabels {
        from,
        at,
        size,
        color,
        decimals,
        avoid_overlap,
        offset,
        font,
        rotation,
        rows,
    }))
}

fn read_plot(p: &mut P) -> R<Plot> {
    let name = one_string(p, "name")?;
    let kind = one_named(p, "kind", parse_kind)?;
    let opt_ref = |p: &mut P, key: &str| -> R<Option<ColumnRef>> {
        let mut a = p.take(key)?;
        let v = a.opt_colref()?;
        a.done(v)
    };
    let x = opt_ref(p, "x")?;
    let y = {
        let mut a = p.take("y")?;
        let v = a.colref()?;
        a.done(v)?
    };
    let mut skipped = Vec::new();
    while p.peek() == Some("skipped") {
        if skipped.len() >= MAX_SKIPPED {
            return p.err(&format!("more than {MAX_SKIPPED} skipped positions"));
        }
        let mut a = p.take("skipped")?;
        let v = a.colref()?;
        skipped.push(a.done(v)?);
    }
    let y_error = opt_ref(p, "y-error")?;
    let x_error = opt_ref(p, "x-error")?;
    let y_offset = one_num(p, "y-offset")?;
    let x_offset = if p.peek() == Some("x-offset") {
        one_num(p, "x-offset")?
    } else {
        0.0
    };
    let y_factor = if p.peek() == Some("y-factor") {
        Some(one_num(p, "y-factor")?)
    } else {
        None
    };
    let x_sampling = if p.peek() == Some("x-sampling") {
        let mut a = p.take("x-sampling")?;
        let v = (a.num()?, a.num()?);
        Some(a.done(v)?)
    } else {
        None
    };
    let rows = {
        let mut a = p.take("rows")?;
        let v = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "all") {
            a.i += 1;
            None
        } else {
            Some((a.int::<usize>()?, a.int::<usize>()?))
        };
        a.done(v)?
    };
    let color = one_rgba(p, "color")?;
    let line_width = one_num(p, "line-width")?;
    let symbol = one_named(p, "symbol", parse_symbol)?;
    let symbol_size = one_num(p, "symbol-size")?;
    let symbol_hollow = one_bool(p, "symbol-hollow")?;
    let dash = read_dash(p)?;
    let connect = one_named(p, "connect", parse_connect)?;
    let fill = one_opt_rgba(p, "fill")?;
    // Written only when the symbols have a colour of their own.
    let symbol_color = if p.peek() == Some("symbol-color") {
        one_opt_rgba(p, "symbol-color")?
    } else {
        None
    };
    // Written only when hollow symbols are filled.
    let symbol_fill = if p.peek() == Some("symbol-fill") {
        one_opt_rgba(p, "symbol-fill")?
    } else {
        None
    };
    // Written only when an open symbol has an edge of its own.
    let symbol_edge = if p.peek() == Some("symbol-edge") {
        Some(one_num(p, "symbol-edge")?)
    } else {
        None
    };
    // Written only for a box chart that is not a plain box.
    let box_form = if p.peek() == Some("box-form") {
        one_named(p, "box-form", parse_box_form)?
    } else {
        BoxForm::Box
    };
    let box_quartiles = if p.peek() == Some("box-quartiles") {
        one_named(p, "box-quartiles", parse_box_quartiles)?
    } else {
        BoxQuartiles::Averaging
    };
    let mut flag = |name: &str| -> R<bool> {
        if p.peek() != Some(name) {
            return Ok(false);
        }
        p.take(name)?.done(true)
    };
    let box_mean = flag("box-mean")?;
    let box_join = flag("box-join")?;
    // Written only for a plot with error bars of a known style.
    let error_bar = if p.peek() == Some("error-bar") {
        let mut a = p.take("error-bar")?;
        let (width, cap) = (a.num()?, a.num()?);
        let color = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
            a.i += 1;
            None
        } else {
            Some(a.rgba()?)
        };
        let mut bar = a.done(exodus_model::ErrorBar {
            width,
            cap,
            color,
            band: None,
        })?;
        // Written only for bars with a filled band.
        if p.peek() == Some("error-band") {
            let mut a = p.take("error-band")?;
            let color = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
                a.i += 1;
                None
            } else {
                Some(a.rgba()?)
            };
            let transparency = a.int::<u8>()?.min(100);
            bar.band = Some(a.done(AreaFill {
                color,
                transparency,
                to: AreaTo::Zero,
            })?);
        }
        Some(bar)
    } else {
        None
    };
    let right_y = p.peek() == Some("plot-right-y");
    if right_y {
        p.take("plot-right-y")?.done(())?;
    }
    // Written only for a patterned fill.
    let hatch = if p.peek() == Some("hatch") {
        let mut a = p.take("hatch")?;
        let cross = a.boolean()?;
        let color = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
            a.i += 1;
            None
        } else {
            Some(a.rgba()?)
        };
        Some(a.done(Hatch { cross, color })?)
    } else {
        None
    };
    let gradient = if p.peek() == Some("gradient") {
        let mut a = p.take("gradient")?;
        let lightness = a.int::<u8>()?.min(100);
        Some(a.done(lightness)?)
    } else {
        None
    };
    let area = if p.peek() == Some("area") {
        let mut a = p.take("area")?;
        let color = if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
            a.i += 1;
            None
        } else {
            Some(a.rgba()?)
        };
        let transparency = a.int::<u8>()?.min(100);
        let to = match a.word()?.as_str() {
            "zero" => AreaTo::Zero,
            "next" => AreaTo::Next,
            "ends" => AreaTo::Ends,
            w => return a.err(&format!("`{w}` is no end of an area")),
        };
        Some(a.done(AreaFill {
            color,
            transparency,
            to,
        })?)
    } else {
        None
    };
    let percent = p.peek() == Some("percent");
    if percent {
        p.take("percent")?.done(())?;
    }
    let column_width = if p.peek() == Some("column-width") {
        let mut a = p.take("column-width")?;
        let v = a.num()?;
        a.done(Some(v))?
    } else {
        None
    };
    let drop_lines = if p.peek() == Some("drop-lines") {
        Some(read_drop_lines(p)?)
    } else {
        None
    };
    let mut drop_lines = drop_lines;
    if let Some(d) = drop_lines
        .as_mut()
        .filter(|_| p.peek() == Some("drop-next"))
    {
        p.take("drop-next")?;
        d.to_next = true;
    }
    let labels = read_labels(p)?;
    let mut points = Vec::new();
    while p.peek() == Some("point") {
        if points.len() >= MAX_POINT_STYLES {
            return p.err(&format!("more than {MAX_POINT_STYLES} point styles"));
        }
        let mut a = p.take("point")?;
        let row = a.int::<usize>()?;
        let opt = |a: &mut Args| -> R<Option<Rgba>> {
            if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
                a.i += 1;
                return Ok(None);
            }
            a.rgba().map(Some)
        };
        let color = opt(&mut a)?;
        let fill = opt(&mut a)?;
        let hollow = if !a.more() {
            None
        } else if matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none") {
            a.i += 1;
            None
        } else {
            Some(a.boolean()?)
        };
        let size = if a.more() { Some(a.num()?) } else { None };
        points.push(a.done(PointStyle {
            row,
            color,
            fill,
            hollow,
            size,
        })?);
    }
    let color_map = read_color_map(p)?;
    let size = if p.peek() == Some("size-column") {
        let mut a = p.take("size-column")?;
        let c = a.colref()?;
        Some(a.done(c)?)
    } else {
        None
    };
    let column_color = if p.peek() == Some("color-column") {
        let mut a = p.take("color-column")?;
        let c = a.colref()?;
        let c = a.done(c)?;
        let Some(map) = read_color_map(p)? else {
            return p.err("a colour column without its colour map");
        };
        Some((c, map))
    } else {
        None
    };
    let by_column = (size.is_some() || column_color.is_some()).then(|| {
        Box::new(ByColumn {
            size,
            color: column_color,
        })
    });
    // Written only for a function plot: its formula, then its points as `x y` pairs.
    let function = if p.peek() == Some("function") {
        let formula = one_string(p, "function")?;
        let mut a = p.take("function-points")?;
        let (mut x, mut y) = (Vec::new(), Vec::new());
        while a.more() {
            if x.len() >= MAX_FUNCTION_POINTS {
                return a.err(&format!("more than {MAX_FUNCTION_POINTS} function points"));
            }
            x.push(a.num()?);
            y.push(a.num()?);
        }
        Some(FunctionCurve { formula, x, y })
    } else {
        None
    };
    // Written only for a colour map of worksheet cells.
    let cells = if p.peek() == Some("cells") {
        let mut a = p.take("cells")?;
        let v = (a.int()?, a.int()?, a.boolean()?, (a.string()?, a.string()?));
        let (b, e, rows_on_x, titles) = a.done(v)?;
        let mut a = p.take("cells-across")?;
        let across = match a.word()?.as_str() {
            "index" => Across::Index,
            "row" => Across::Row(a.int()?),
            "long-name" => Across::LongName,
            "comments" => Across::Comments,
            w => return a.err(&format!("`{w}` is no place of cell columns")),
        };
        let across = a.done(across)?;
        let down = opt_ref(p, "cells-down")?;
        let mut columns = Vec::new();
        while p.peek() == Some("cells-column") {
            if columns.len() >= MAX_CELL_COLUMNS {
                return p.err(&format!("more than {MAX_CELL_COLUMNS} cell columns"));
            }
            let mut a = p.take("cells-column")?;
            let c = a.colref()?;
            columns.push(a.done(c)?);
        }
        Some(CellGrid {
            columns,
            rows: (b, e),
            across,
            down,
            rows_on_x,
            titles,
        })
    } else {
        None
    };
    let heat = read_heat(p)?;
    Ok(Plot {
        heat,
        skipped,
        name,
        kind,
        x,
        y,
        y_error,
        x_error,
        y_offset,
        x_offset,
        y_factor,
        x_sampling,
        rows,
        function,
        cells,
        style: PlotStyle {
            color,
            line_width,
            symbol,
            symbol_size,
            symbol_hollow,
            dash,
            connect,
            fill,
            symbol_color,
            symbol_fill,
            symbol_edge,
            error_bar,
            box_form,
            box_quartiles,
            box_mean,
            box_join,
            points,
            by_column,
            color_map,
            hatch,
            gradient,
            labels,
            area,
            percent,
            column_width,
            drop_lines,
            right_y,
        },
    })
}

fn read_label(p: &mut P) -> R<TextLabel> {
    Ok(TextLabel {
        text: one_string(p, "text")?,
        x: one_num(p, "x")?,
        y: one_num(p, "y")?,
        size: one_num(p, "size")?,
        rotation: one_num(p, "rotation")?,
        color: one_rgba(p, "color")?,
        font: read_font(p, "font")?,
        // The frame came later; a label without the line has none stored.
        frame: if p.peek() == Some("frame") {
            read_text_frame(p)?
        } else {
            None
        },
        sample_length: 0.0,
        sample_width: 0.0,
    })
    .and_then(|mut t| {
        // Legend samples came later still; absent is the usual.
        if p.peek() == Some("sample") {
            let mut a = p.take("sample")?;
            t.sample_length = a.num()?;
            t.sample_width = a.num()?;
            a.done(())?;
        }
        Ok(t)
    })
}

fn read_text_frame(p: &mut P) -> R<Option<TextFrame>> {
    let mut a = p.take("frame")?;
    let none = |a: &Args| matches!(a.toks.get(a.i), Some(Tok::Word(w)) if w == "none");
    if none(&a) && a.toks.len() == 1 {
        a.i = 1;
        return a.done(None);
    }
    let opt_rgba = |a: &mut Args| -> R<Option<Rgba>> {
        if none(a) {
            a.i += 1;
            return Ok(None);
        }
        a.rgba().map(Some)
    };
    let border = opt_rgba(&mut a)?;
    let width = a.num()?;
    let fill = opt_rgba(&mut a)?;
    a.done(Some(TextFrame {
        border,
        width,
        fill,
    }))
}

/// `path`, unless only the companion file from before the rename (`<file><legacy>`, written
/// when the app was called ordinate) exists: then that one, so nothing a person made is
/// left behind. Saving keeps writing to whichever file was read.
pub fn legacy_or(path: PathBuf, file: &Path, legacy: &str) -> PathBuf {
    if path.exists() {
        return path;
    }
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(legacy);
    let old = file.with_file_name(name);
    if old.exists() { old } else { path }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Folder, Window};

    fn sample() -> Graph {
        let r = |c: &str| ColumnRef {
            book: "Book1".into(),
            book_id: WindowId(7),
            sheet: "Sheet \"1\"".into(),
            column: c.into(),
        };
        let mut x = Axis {
            from: -0.0,
            to: 1e-300,
            scale: Scale::Log10,
            side: AxisSide::Top,
            position: AxisPosition::Offset(0.1),
            factor: Some(1e-9),
            tick_labels_hidden: true,
            major_step: Some(0.25),
            minor_count: 3,
            title: "\\g(m)m\r\nline \u{7}two".into(),
            title_size: 22.0,
            title_offset: Some(12.5),
            label_size: 18.0,
            label_rotation: 30.0,
            line_width: 1.5,
            breaks: vec![AxisBreak {
                from: 1.0,
                to: 2.0,
                position: 0.5,
                step_after: Some(0.25),
                minor_after: Some(3),
            }],
            line: AxisLine {
                shown: false,
                major: TickDir::Both,
                minor: TickDir::None,
            },
            categories: Some(Categories::AtValues {
                at: r("A"),
                labels: r("B"),
            }),
            format: NumberFormat {
                decimals: Some(3),
                decimal_comma: true,
                notation: Notation::Engineering,
            },
            ..Axis::default()
        };
        x.opposite.major = TickDir::In;
        x.grid_major = exodus_model::GridLine {
            shown: true,
            color: exodus_model::Rgba(255, 0, 0, 255),
            style: 3,
            width: 0.75,
        };
        x.tick_length = 11.0;
        let y = Axis {
            from: exodus_model::MISSING,
            to: f64::MAX,
            position: AxisPosition::At(-3.5),
            categories: Some(Categories::Names(vec!["a b".into(), String::new()])),
            label_formula: Some("x-100".into()),
            opposite_labels: Some(exodus_model::OppositeLabels {
                formula: "(10^7)/x".into(),
                title: "Wavenumber (cm\\+(-1))".into(),
            }),
            title_font: Some(Font::Arial),
            label_font: Some(Font::TimesNewRoman),
            ..Axis::default()
        };
        let label = TextLabel {
            text: "\\l(1) %(1)".into(),
            x: 0.8,
            y: -0.1,
            size: 16.0,
            rotation: 90.0,
            color: Rgba(1, 2, 3, 4),
            font: Some(Font::TimesNewRoman),
            frame: Some(TextFrame {
                border: Some(Rgba(5, 6, 7, 8)),
                width: 0.5,
                fill: None,
            }),
            sample_length: 0.2,
            sample_width: 5.0,
        };
        Graph {
            id: WindowId::NONE,
            name: "Graph7".into(),
            label: "Décroissance 光".into(),
            width: 771.84,
            height: 590.76,
            layers: vec![
                Layer {
                    right_y: None,
                    exchanged: false,
                    link: Some(Link { layer: 0, x: true }),
                    frame: Rect {
                        x: 138.12,
                        y: 68.52,
                        width: 526.32,
                        height: 424.08,
                    },
                    x,
                    y,
                    plots: vec![Plot {
                        skipped: Vec::new(),
                        heat: None,
                        name: "Book1_B".into(),
                        kind: PlotKind::StackedColumn,
                        x: Some(r("A")),
                        y: r("B"),
                        y_error: Some(r("C")),
                        x_error: None,
                        y_offset: 2.5,
                        x_offset: -0.5,
                        y_factor: Some(0.25),
                        x_sampling: Some((5.0, 7.5)),
                        rows: Some((3, 40)),
                        function: Some(FunctionCurve {
                            formula: "1.2*x".into(),
                            x: vec![-2.0, 0.5, 3.0],
                            y: vec![-2.4, 0.6, exodus_model::MISSING],
                        }),
                        cells: Some(CellGrid {
                            columns: vec![r("B"), r("C")],
                            rows: (0, 401),
                            across: Across::Row(2),
                            down: Some(r("A")),
                            rows_on_x: true,
                            titles: ("Raman Shift".into(), "a \"b\"".into()),
                        }),
                        style: PlotStyle {
                            right_y: false,
                            labels: Some(PointLabels {
                                from: LabelFrom::Column(r("C")),
                                at: LabelAt::Left,
                                size: 8.0,
                                color: Some(Rgba(1, 2, 3, 255)),
                                decimals: Some(2),
                                avoid_overlap: true,
                                offset: (20, -40),
                                font: Some(Font::TimesNewRoman),
                                rotation: 90,
                                rows: vec![4, 17],
                            }),
                            error_bar: Some(exodus_model::ErrorBar {
                                band: Some(AreaFill {
                                    color: None,
                                    transparency: 50,
                                    to: AreaTo::Zero,
                                }),
                                width: 0.75,
                                cap: 6.0,
                                color: None,
                            }),
                            color: Rgba(81, 81, 81, 255),
                            line_width: 0.5,
                            symbol: Symbol::FivePointStar,
                            symbol_size: 9.0,
                            symbol_hollow: true,
                            dash: vec![4.0, 2.0],
                            connect: Connect::StepVerticalCenter,
                            fill: Some(Rgba(9, 8, 7, 6)),
                            box_form: BoxForm::MeanSd,
                            box_quartiles: BoxQuartiles::WeightedRight,
                            box_mean: true,
                            box_join: true,
                            by_column: Some(Box::new(ByColumn {
                                size: Some(ColumnRef {
                                    book: "Book1".into(),
                                    book_id: exodus_model::WindowId(7),
                                    sheet: "Sheet1".into(),
                                    column: "C".into(),
                                }),
                                color: None,
                            })),
                            points: vec![
                                PointStyle {
                                    row: 4,
                                    color: Some(Rgba(1, 2, 3, 255)),
                                    fill: None,
                                    hollow: Some(true),
                                    size: Some(3.5),
                                },
                                PointStyle {
                                    row: 7,
                                    color: None,
                                    fill: Some(Rgba(4, 5, 6, 255)),
                                    hollow: None,
                                    size: Some(7.0),
                                },
                            ],
                            symbol_color: Some(Rgba(0, 0, 255, 255)),
                            symbol_fill: Some(Rgba(30, 60, 255, 255)),
                            symbol_edge: Some(16.0),
                            area: Some(AreaFill {
                                color: None,
                                transparency: 30,
                                to: AreaTo::Next,
                            }),
                            percent: true,
                            column_width: Some(0.6),
                            drop_lines: Some(exodus_model::DropLines {
                                to_next: true,
                                width: 0.5,
                                color: Some(Rgba(9, 8, 7, 255)),
                                dash: vec![2.0, 1.0],
                            }),
                            gradient: Some(80),
                            hatch: Some(Hatch {
                                cross: true,
                                color: None,
                            }),
                            color_map: Some(ColorMap {
                                levels: vec![0.0, 0.5, 1.0],
                                fills: vec![Some(Rgba(0, 0, 255, 255)), None],
                                below: None,
                                above: Some(Rgba(255, 0, 0, 255)),
                                lines: Some(ContourLines {
                                    filled: true,
                                    strokes: vec![(Rgba(0, 0, 0, 255), 0.932); 3],
                                    labelled: vec![true, false, true],
                                }),
                            }),
                        },
                    }],
                    texts: vec![label.clone(), TextLabel::default()],
                    legend: Some(label),
                    shapes: vec![
                        Shape {
                            kind: ShapeKind::Ellipse,
                            anchor: Anchor::Data,
                            from: (1.5, -2.0),
                            to: (3.0, 4.0),
                            color: None,
                            width: 1.5,
                            dash: vec![1.0],
                            fill: Some(Rgba(1, 1, 1, 1)),
                            begin: ArrowHead::Filled {
                                width: 6.0,
                                length: 9.0,
                            },
                            end: ArrowHead::Bar { width: 4.0 },
                            points: Vec::new(),
                        },
                        Shape {
                            kind: ShapeKind::Polygon,
                            anchor: Anchor::Data,
                            fill: Some(Rgba(192, 192, 192, 255)),
                            points: vec![(193.2, -0.5), (194.0, 12.25), (205.5, 0.0)],
                            ..Shape::default()
                        },
                        Shape {
                            begin: ArrowHead::Open {
                                width: 2.0,
                                length: 3.0,
                            },
                            ..Shape::default()
                        },
                    ],
                    pictures: Vec::new(),
                    tables: Vec::new(),
                    polar: None,
                    space: None,
                    color_scale: Some(ColorScale {
                        plot: 0,
                        x: 1.05,
                        y: 0.1,
                        width: 0.2,
                        height: 0.8,
                        title: "\\b(Intensity) \"a.u.\"".into(),
                        title_size: 22.0,
                        horizontal: true,
                        labels_left: true,
                        title_beside: true,
                        labels: vec![(0, "0".into()), (15, "1.5E+17".into())],
                    }),
                },
                Layer {
                    polar: Some(Polar {
                        clockwise_from_top: true,
                        radius_from_x: false,
                    }),
                    pictures: vec![
                        Picture {
                            from: (0.1, 0.2),
                            to: (0.5, 0.6),
                            width: 2,
                            height: 1,
                            rgba: std::sync::Arc::new(vec![1, 2, 3, 255, 4, 5, 6, 0]),
                            vector: None,
                        },
                        vector_sample(),
                    ],
                    tables: vec![Table {
                        from: (0.1, 0.2),
                        to: (0.9, 0.8),
                        widths: vec![150.0, 167.5],
                        heights: vec![26.0],
                        cells: vec![
                            TableCell {
                                row: 0,
                                col: 0,
                                rows: 1,
                                cols: 1,
                                text: TableText::Fixed("Model \"A\"\n".into()),
                                align: TableAlign::Left,
                                header: true,
                            },
                            TableCell {
                                row: 0,
                                col: 1,
                                rows: 1,
                                cols: 1,
                                text: TableText::Cell(r("B"), 3),
                                align: TableAlign::Right,
                                header: false,
                            },
                        ],
                    }],
                    ..Layer::default()
                },
                Layer {
                    space: Some(Box::new(Space {
                        view: View3d {
                            azimuth: 307.0,
                            elevation: 41.4,
                            roll: 358.9,
                            zoom: 0.797,
                            center: (0.5, 0.58),
                            viewport: 0.822,
                            height: 0.797,
                        },
                        z: Axis {
                            from: 1.0,
                            to: 40.0,
                            major_step: Some(5.0),
                            ..Axis::default()
                        },
                        axes: [
                            SpaceAxis {
                                shown: [false, true],
                                titles: ["%(?X)".into(), "\\i(b)".into()],
                                title_size: [22.0, 31.0],
                            },
                            SpaceAxis::default(),
                            SpaceAxis::default(),
                        ],
                        surfaces: vec![Surface {
                            x: r("A"),
                            y: r("B"),
                            z: r("C"),
                            map: ColorMap {
                                levels: vec![0.0, 1.0],
                                fills: vec![None],
                                below: Some(Rgba(1, 2, 3, 255)),
                                above: None,
                                lines: None,
                            },
                            floor: true,
                        }],
                    })),
                    ..Layer::default()
                },
            ],
            layout: None,
        }
    }

    /// A vector picture with one item of every kind.
    fn vector_sample() -> Picture {
        use exodus_scene::{
            Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene,
            Shift, Stroke, TextRun, VAlign,
        };
        let p = Point { x: 0.5, y: 2.0 };
        let r = Rect {
            x: 0.0,
            y: 1.0,
            width: 2.0,
            height: 3.0,
        };
        Picture {
            from: (0.0, 0.0),
            to: (1.0, 1.0),
            vector: Some(std::sync::Arc::new(Scene {
                width: 10.0,
                height: 20.0,
                background: None,
                items: vec![
                    Item::PushClip(r),
                    Item::Path {
                        commands: vec![
                            PathCommand::MoveTo(p),
                            PathCommand::LineTo(p),
                            PathCommand::CubicTo(p, p, p),
                            PathCommand::Close,
                        ],
                        stroke: Some(Stroke {
                            color: Color::BLACK,
                            width: 1.5,
                            dash: vec![3.0, 1.0],
                            cap: LineCap::Butt,
                            join: LineJoin::Bevel,
                        }),
                        fill: Some(Color::WHITE),
                    },
                    Item::PopClip,
                    Item::Text {
                        at: p,
                        runs: vec![TextRun {
                            text: "a \"b\" end".into(),
                            family: FontFamily::Serif,
                            size: 9.0,
                            bold: true,
                            italic: false,
                            underline: false,
                            shift: Shift::Sub,
                            color: Color::BLACK,
                        }],
                        h: HAlign::Right,
                        v: VAlign::Baseline,
                        rotation: 90.0,
                    },
                    Item::Image {
                        rect: r,
                        width: 1,
                        height: 1,
                        rgba: std::sync::Arc::new(vec![9, 8, 7, 6]),
                    },
                ],
            })),
            ..Picture::default()
        }
    }

    #[test]
    fn every_field_reads_back_as_written() {
        let s = vec![
            Stored {
                folder: vec!["Figures".into(), "Sub \"folder\"".into()],
                graph: sample(),
            },
            Stored {
                folder: Vec::new(),
                graph: Graph::default(),
            },
        ];
        let text = print(&s);
        assert_eq!(parse(&text), Ok(s));
        // -0.0 keeps its sign, the missing value its bits.
        let back = parse(&text).unwrap();
        assert!(back[0].graph.layers[0].x.from.is_sign_negative());
        assert!(exodus_model::is_missing(back[0].graph.layers[0].y.from));
    }

    #[test]
    fn the_text_is_plain_and_indented() {
        let text = print(&[Stored {
            folder: vec!["Figures".into()],
            graph: sample(),
        }]);
        assert!(text.starts_with("exodus-graphs 2\n"));
        assert!(text.contains("\n  folder \"Figures\"\n  name \"Graph7\"\n"));
        assert!(text.contains("\n      title \"\\\\g(m)m\\r\\nline \\u{7}two\"\n"));
        assert!(text.contains("\n      from -0.0\n"));
        assert!(text.contains("\n      from -1.23456789e-300\n"));
    }

    #[test]
    fn a_version_1_file_names_books_by_name_only() {
        let g = sample();
        let text = print(&[Stored {
            folder: Vec::new(),
            graph: g.clone(),
        }]);
        assert!(text.contains(r#""Book1" 7 "Sheet \"1\"""#), "{text}");
        // The same file as version 1 wrote it: no id after the book's name.
        let v1 = text
            .replacen("exodus-graphs 2", "exodus-graphs 1", 1)
            .replace(r#""Book1" 7 "#, r#""Book1" "#);
        let back = parse(&v1).unwrap();
        let mut want = g;
        want.refs_mut(&mut |r| r.book_id = WindowId::NONE);
        assert_eq!(back[0].graph, want);
    }

    #[test]
    fn a_newer_file_is_refused_whole() {
        let text = print(&[Stored {
            folder: Vec::new(),
            graph: sample(),
        }])
        .replacen("exodus-graphs 2", "exodus-graphs 3", 1);
        assert_eq!(parse(&text), Err(Unusable::Newer(3)));
        // Even when the rest would not parse at all.
        assert_eq!(
            parse("exodus-graphs 9\nwhatever \"\n"),
            Err(Unusable::Newer(9))
        );
        assert_eq!(
            parse("exodus-graphs 9\nwhatever\n"),
            Err(Unusable::Newer(9))
        );
    }

    fn broken(text: &str) -> String {
        match parse(text) {
            Err(Unusable::Broken(e)) => e,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn crafted_files_are_refused_with_their_line() {
        assert_eq!(broken(""), "the file is empty");
        assert!(broken("exodus-layout 3\n").contains("not a companion file"));
        assert!(broken("exodus-graphs one\n").contains("not a companion file"));
        assert!(broken("exodus-graphs 0\n").contains("does not exist"));
        let good = print(&[Stored {
            folder: Vec::new(),
            graph: sample(),
        }]);
        // Cut anywhere, the file is refused, never read in part.
        let lines: Vec<&str> = good.lines().collect();
        for n in 4..lines.len() {
            let cut = lines[..n].join("\n");
            assert!(parse(&cut).is_err(), "cut after line {n} was accepted");
        }
        // A field out of order, a field missing, an unknown name, a bad number, extra words.
        assert!(broken(&good.replacen("  name \"Graph7\"\n", "", 1)).contains("`name`"));
        assert!(broken(&good.replacen("scale log10", "scale log11", 1)).contains("log11"));
        assert!(broken(&good.replacen("width 771.84", "width 7,5", 1)).contains("7,5"));
        assert!(broken(&good.replacen("minor-count 3", "minor-count -3", 1)).contains("-3"));
        assert!(broken(&good.replacen("minor-count 3", "minor-count 3 4", 1)).contains("more on"));
        assert!(
            broken(&good.replacen("color 81 81 81 255", "color 81 81 81 256", 1)).contains("256")
        );
        assert!(broken(&good.replacen("光\"", "光", 1)).contains("not closed"));
        assert!(broken(&good.replacen("\\\\g", "\\q", 1)).contains("unknown escape"));
        assert!(broken(&good.replacen("\\u{7}", "\\u{110000}", 1)).contains("no character"));
        assert!(broken(&good.replacen("\\u{7}", "\\u{1234567}", 1)).contains("bad"));
        assert!(broken(&format!("{good}junk\n")).contains("line"));
    }

    #[test]
    fn lists_have_ceilings() {
        let mut text = String::from("exodus-graphs 1\ngraph\nfolder");
        for _ in 0..=MAX_FOLDER_DEPTH {
            text.push_str(" \"f\"");
        }
        assert!(broken(&text).contains("folders deep"));
        let dash = format!("dash{}", " 1".repeat(MAX_DASH + 1));
        let good = print(&[Stored {
            folder: Vec::new(),
            graph: sample(),
        }]);
        assert!(broken(&good.replacen("dash 4.0 2.0", &dash, 1)).contains("dash lengths"));
        let points = "point 0 none none\n".repeat(MAX_POINT_STYLES + 1);
        let at = good.find("point 4").expect("a point line");
        let many = format!("{}{points}{}", &good[..at], &good[at..]);
        assert!(broken(&many).contains("point styles"));
        let levels = "level 0.5\n".repeat(MAX_LEVELS + 2);
        let at = good.find("level 0.0").expect("a level line");
        let many = format!("{}{levels}{}", &good[..at], &good[at..]);
        assert!(broken(&many).contains("colour levels"));
        let corners = format!("points{}", " 1 2".repeat(MAX_POLYGON_POINTS + 1));
        let at = good.find("points 193.2").expect("a points line");
        let end = at + good[at..].find('\n').expect("its end");
        let many = format!("{}{corners}{}", &good[..at], &good[end..]);
        assert!(broken(&many).contains("polygon points"));
        let huge = "x".repeat(MAX_STRING + 2);
        assert!(broken(&format!("exodus-graphs 1\ngraph\nfolder \"{huge}\"\n")).contains("longer"));
        assert!(broken(&" ".repeat(MAX_BYTES + 1)).contains("larger"));
    }

    #[test]
    fn the_companion_sits_beside_the_project() {
        assert_eq!(
            path_for(Path::new("/data/R0-2.opju")),
            PathBuf::from("/data/R0-2.opju.exodus-graphs")
        );
    }

    #[test]
    fn written_through_a_temporary_file() {
        let dir = std::env::temp_dir().join(format!("exodus-graphstore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.opju.exodus-graphs");
        write_atomic(&path, "exodus-graphs 1\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "exodus-graphs 1\n");
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "a temporary file was left"
        );
        // A text the reader refuses is not written: the file keeps what it had.
        assert!(write_atomic(&path, "exodus-graphs 1\nnot a statement\n").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "exodus-graphs 1\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn corpus_dir() -> Option<PathBuf> {
        let dir = std::env::var_os("EXODUS_CORPUS")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
            })
            .filter(|d| d.is_dir());
        if dir.is_none() {
            if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
                panic!("EXODUS_REQUIRE_CORPUS=1 but the corpus is absent");
            }
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
        }
        dir
    }

    fn graphs(f: &Folder, out: &mut Vec<Graph>) {
        for w in &f.windows {
            if let Window::Graph(g) = w {
                out.push(g.clone());
            }
        }
        for s in &f.folders {
            graphs(s, out);
        }
    }

    /// Every graph of the public corpus, written and read back, is the same graph: the format
    /// carries everything the reader of Origin files puts into a graph.
    #[test]
    fn every_corpus_graph_survives_the_round_trip() {
        let Some(dir) = corpus_dir() else { return };
        let private = std::env::var_os("EXODUS_PRIVATE_OPJU").map(PathBuf::from);
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opju") || x.eq_ignore_ascii_case("opj")
                })
            })
            .filter(|p| private.as_deref() != Some(p.as_path()))
            .collect();
        files.sort();
        let (mut n_files, mut n_graphs) = (0, 0);
        for f in &files {
            let Ok(bytes) = std::fs::read(f) else {
                continue;
            };
            let Ok(dec) = exodus_opj::read_project(&bytes) else {
                continue;
            };
            let mut gs = Vec::new();
            graphs(&dec.project.root, &mut gs);
            n_files += 1;
            let stored: Vec<Stored> = gs
                .into_iter()
                .map(|mut graph| {
                    // The window id is the session's, not stored: a loaded graph gets a new one.
                    graph.id = WindowId::NONE;
                    Stored {
                        folder: vec!["corpus".into()],
                        graph,
                    }
                })
                .collect();
            n_graphs += stored.len();
            // One graph, and one layer, at a time, as the app writes them. A layout page never goes
            // to a companion file, and its pictures can be larger than one may be: they are
            // checked with their layer, as the crash journal writes it.
            for mut a in stored {
                let at = format!("{}: {}", f.display(), a.graph.name);
                for l in &mut a.graph.layers {
                    let back = parse_layer(&print_layer(l));
                    assert_eq!(l, &back.unwrap_or_else(|e| panic!("{at}: {e}")), "{at}");
                    if a.graph.layout.is_some() {
                        l.pictures.clear();
                    }
                }
                let back = parse(&print(std::slice::from_ref(&a)));
                let back = back.unwrap_or_else(|e| panic!("{at}: {e}"));
                assert_eq!(std::slice::from_ref(&a), &back[..], "{at}");
            }
        }
        eprintln!("round trip: {n_graphs} graphs of {n_files} corpus files");
    }
}
