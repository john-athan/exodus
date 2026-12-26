//! The companion file that keeps a project's pane layout, one arrangement per folder:
//! `<file name>.exodus-layout` next to the project. Plain text, versioned; the format is
//! described in `docs/layout-file.md`. Version 4 is written, version 5 when the project has
//! imported sheets that remember their file (`Source`), version 6 when a desktop was rearranged
//! or the grid is on show; versions 3 to 6 are read.
//! Versions 1 and 2 were written while a folder's automatic arrangement merged overlapping
//! windows into tabs, and saved every folder visited; they are recognised and ignored, so those
//! folders get today's arrangement. Pure: printing and parsing only, no file system.
//!
//! Windows are written by id and name. The id tells apart two windows of one name; the name
//! keeps the file meaning the same after the project gained or lost a window (a version 3 file
//! has names only). A window the project no longer has is left out when the layout is applied.

use crate::desk::Arrangement;
use crate::importview::Dest;
use crate::split::{Dir, Node, Pane, PaneId, Workspace};
use exodus_import::{ColType, Decimal, Delimiter, Encoding, HeaderRole, Settings};
use exodus_scene::Rect;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const MAGIC: &str = "exodus-layout";
/// The first word files had before the app was renamed from ordinate; still read.
pub const LEGACY_MAGIC: &str = "ordinate-layout";
pub const VERSION: u32 = 4;
/// The version of a file that holds `source` blocks: a file without any is still written as
/// version 4, so an older Exodus keeps reading it.
pub const SOURCES_VERSION: u32 = 5;
/// The version of a file with a `view` line or `desktop` blocks, likewise only written then.
pub const DESK_VERSION: u32 = 6;
/// The oldest version still read: version 3 is version 4 without window ids and `max-group`.
const OLDEST_READ: u32 = 3;

/// A window in the file: its id (`exodus_model::WindowId`, 0 when the file has none) and its
/// name.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub id: u32,
    pub name: String,
}

impl Named {
    pub fn new(id: u32, name: &str) -> Named {
        Named {
            id,
            name: name.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SavedNode {
    Pane {
        tabs: Vec<Named>,
        active: usize,
    },
    Split {
        dir: Dir,
        ratio: f64,
        a: Box<SavedNode>,
        b: Box<SavedNode>,
    },
}

/// One folder's arrangement: its split tree, focus and maximized pane.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderLayout {
    pub root: SavedNode,
    /// Index of the focused pane in tree order (first leaf is 0).
    pub focus: usize,
    /// Index of the maximized pane in tree order, if one is.
    pub maximized: Option<usize>,
    /// Panes split off the maximized one, shown with it (`Workspace::max_group`), in tree
    /// order.
    pub max_group: Vec<usize>,
    /// The least height of a row of panes in a scrolling workspace (`Workspace::row_min`).
    pub row_min: Option<f64>,
    /// A responsive grid, as distinct from splits the user placed.
    pub cards: bool,
}

/// A window on a folder's desktop: its frame in Origin's pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedWindow {
    pub window: Named,
    pub frame: Rect,
    pub minimized: bool,
}

/// One folder's desktop: the part of Origin's area that fills the work area, and the windows
/// from the back to the front. The last one that is not minimized has the focus.
#[derive(Clone, Debug, PartialEq)]
pub struct DeskLayout {
    pub area: Rect,
    /// The usual size of a window (`Desk::usual`).
    pub usual: (f64, f64),
    pub windows: Vec<SavedWindow>,
}

/// A folder by the names of the folders leading to it from the root; empty is the root.
pub type FolderPath = Vec<String>;

/// What an imported sheet remembers of its file, so a changed file can be read again: where it
/// is, how it looked when it was read and every setting the import sheet had.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The book the data went into.
    pub window: Named,
    /// The sheet of that book.
    pub sheet: String,
    /// A new book, a new sheet of a book, or columns appended to a sheet.
    pub dest: Dest,
    pub path: PathBuf,
    /// The file's size in bytes and modification time (nanoseconds since 1970) when it was read.
    pub size: u64,
    pub mtime: u128,
    /// Which table of the file this is (the sheet of a workbook; 0 for a text file) and its
    /// name there.
    pub table: usize,
    pub table_name: String,
    /// The sheet's columns this import made, in the order of the file's columns.
    pub columns: Vec<String>,
    pub settings: Settings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// The folder shown; `None`: the folder the project opens in.
    pub active: Option<FolderPath>,
    /// Graphs whose X axes are linked.
    pub linked_x: Vec<Named>,
    pub view: Arrangement,
    /// The desktops the user rearranged.
    pub desks: Vec<(FolderPath, DeskLayout)>,
    /// The grids the user rearranged; any number, none included.
    pub folders: Vec<(FolderPath, FolderLayout)>,
    /// Imported sheets and the files they came from; any number.
    pub sources: Vec<Source>,
}

/// Why a layout file is not used.
#[derive(Clone, Debug, PartialEq)]
pub enum Unusable {
    /// Written by an earlier Exodus in this version, whose arrangements no longer apply.
    Older(u32),
    /// Not a layout file, or one that breaks the format: what and where.
    Broken(String),
}

impl From<String> for Unusable {
    fn from(s: String) -> Unusable {
        Unusable::Broken(s)
    }
}

impl From<&str> for Unusable {
    fn from(s: &str) -> Unusable {
        Unusable::Broken(s.to_string())
    }
}

/// A name on one line: newlines and backslashes escaped, so any window name round-trips.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

/// A folder path: `/` for the root, else `/` before each name, a `/` inside a name as `\\/`.
fn path_text(p: &[String]) -> String {
    if p.is_empty() {
        return "/".into();
    }
    p.iter()
        .map(|n| format!("/{}", escape(n).replace('/', "\\/")))
        .collect()
}

fn parse_path(s: &str, line: usize) -> Result<FolderPath, String> {
    let s = s.trim();
    let Some(rest) = s.strip_prefix('/') else {
        return Err(format!("line {line}: folder {s:?} does not start with /"));
    };
    if rest.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = rest.chars();
    while let Some(c) = it.next() {
        match c {
            '/' => out.push(std::mem::take(&mut cur)),
            '\\' => match it.next() {
                Some('/') => cur.push('/'),
                Some('\\') => cur.push('\\'),
                Some('n') => cur.push('\n'),
                Some('r') => cur.push('\r'),
                other => {
                    return Err(format!(
                        "line {line}: unknown escape \\{}",
                        other.unwrap_or(' ')
                    ));
                }
            },
            _ => cur.push(c),
        }
    }
    out.push(cur);
    if out.iter().any(|n| n.is_empty()) {
        return Err(format!("line {line}: folder {s:?} has an empty name"));
    }
    Ok(out)
}

fn unescape(s: &str, line: usize) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            other => {
                return Err(format!(
                    "line {line}: unknown escape \\{}",
                    other.unwrap_or(' ')
                ));
            }
        }
    }
    Ok(out)
}

/// A window as `<id> <name>`.
fn named_text(n: &Named) -> String {
    format!("{} {}", n.id, escape(&n.name))
}

/// A window as the file of version `ver` writes it: `<id> <name>` from version 4, the name
/// alone before.
fn parse_named(s: &str, line: usize, ver: u32) -> Result<Named, String> {
    if ver < 4 {
        return Ok(Named {
            id: 0,
            name: unescape(s, line)?,
        });
    }
    let (id, name) = word(s);
    let id = id
        .parse::<u32>()
        .map_err(|_| format!("line {line}: window id {id:?} is not a whole number"))?;
    Ok(Named {
        id,
        name: unescape(name, line)?,
    })
}

/// Shortest decimal that reads back as the same ratio.
fn ratio_text(r: f64) -> String {
    format!("{r}")
}

fn print_node(n: &SavedNode, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    match n {
        SavedNode::Pane { tabs, active } => {
            out.push_str(&format!("{pad}pane {active}\n"));
            for t in tabs {
                out.push_str(&format!("{pad}  tab {}\n", named_text(t)));
            }
        }
        SavedNode::Split { dir, ratio, a, b } => {
            let d = match dir {
                Dir::Row => "row",
                Dir::Column => "column",
            };
            out.push_str(&format!("{pad}{d} {}\n", ratio_text(*ratio)));
            print_node(a, depth + 1, out);
            print_node(b, depth + 1, out);
        }
    }
}

fn dest_word(d: Dest) -> &'static str {
    match d {
        Dest::NewBook => "book",
        Dest::NewSheet => "sheet",
        Dest::Append => "columns",
    }
}

fn parse_dest(s: &str, line: usize) -> Result<Dest, String> {
    Ok(match s.trim() {
        "book" => Dest::NewBook,
        "sheet" => Dest::NewSheet,
        "columns" => Dest::Append,
        other => {
            return Err(format!(
                "line {line}: kind {other:?} is not book, sheet or columns"
            ));
        }
    })
}

fn role_word(r: HeaderRole) -> &'static str {
    match r {
        HeaderRole::LongName => "longname",
        HeaderRole::Units => "units",
        HeaderRole::Comments => "comments",
        HeaderRole::Skip => "skip",
    }
}

fn type_word(t: ColType) -> &'static str {
    match t {
        ColType::Numeric => "numeric",
        ColType::Text => "text",
        ColType::Date => "date",
    }
}

fn print_source(s: &Source, out: &mut String) {
    out.push_str(&format!("source {}\n", named_text(&s.window)));
    out.push_str(&format!("  sheet {}\n", escape(&s.sheet)));
    out.push_str(&format!("  kind {}\n", dest_word(s.dest)));
    out.push_str(&format!("  path {}\n", escape(&s.path.to_string_lossy())));
    out.push_str(&format!("  stamp {} {}\n", s.size, s.mtime));
    out.push_str(&format!("  table {} {}\n", s.table, escape(&s.table_name)));
    for c in &s.columns {
        out.push_str(&format!("  col {}\n", escape(c)));
    }
    let set = &s.settings;
    if let Some(e) = set.encoding {
        out.push_str(&format!("  encoding {}\n", e.label()));
    }
    if let Some(d) = set.delimiter {
        out.push_str(&format!("  delimiter {}\n", d.label()));
    }
    if let Some(d) = set.decimal {
        let w = if d == Decimal::Comma {
            "Comma"
        } else {
            "Point"
        };
        out.push_str(&format!("  decimal {w}\n"));
    }
    if let Some(n) = set.header_lines {
        out.push_str(&format!("  headers {n}\n"));
    }
    if let Some(r) = &set.roles {
        let words: Vec<&str> = r.iter().map(|&r| role_word(r)).collect();
        out.push_str(&format!("  roles {}\n", words.join(" ")));
    }
    if let Some(c) = set.skip_comments {
        out.push_str(&format!(
            "  skip-comments {}\n",
            if c { "yes" } else { "no" }
        ));
    }
    for (i, t) in set.types.iter().enumerate() {
        if let Some(t) = t {
            out.push_str(&format!("  type {i} {}\n", type_word(*t)));
        }
    }
}

/// The file text: version 4, or version 5 where the project has `source` blocks.
// Advisory comment, so readers without responsive overviews still restore
// the full split tree and every tab. Older layouts retain their exact splits.
const OVERVIEW: &str = "# exodus automatic overview";

pub fn print(s: &Saved) -> String {
    let version = if s.view != Arrangement::default() || !s.desks.is_empty() {
        DESK_VERSION
    } else if s.sources.is_empty() {
        VERSION
    } else {
        SOURCES_VERSION
    };
    let mut out = format!("{MAGIC} {version}\n");
    if let Some(a) = &s.active {
        out.push_str(&format!("active {}\n", path_text(a)));
    }
    if s.view == Arrangement::Grid {
        out.push_str("view grid\n");
    }
    for l in &s.linked_x {
        out.push_str(&format!("link-x {}\n", named_text(l)));
    }
    for src in &s.sources {
        print_source(src, &mut out);
    }
    for (path, f) in &s.folders {
        out.push_str(&format!("folder {}\n", path_text(path)));
        if f.cards {
            out.push_str(&format!("  {OVERVIEW}\n"));
        }
        out.push_str(&format!("  focus {}\n", f.focus));
        if let Some(m) = f.maximized {
            out.push_str(&format!("  maximized {m}\n"));
        }
        if !f.max_group.is_empty() {
            let g: Vec<String> = f.max_group.iter().map(usize::to_string).collect();
            out.push_str(&format!("  max-group {}\n", g.join(" ")));
        }
        if let Some(h) = f.row_min {
            out.push_str(&format!("  row-min {}\n", ratio_text(h)));
        }
        print_node(&f.root, 1, &mut out);
    }
    for (path, d) in &s.desks {
        out.push_str(&format!("desktop {}\n", path_text(path)));
        out.push_str(&format!("  area {}\n", rect_text(d.area)));
        out.push_str(&format!("  usual {} {}\n", d.usual.0, d.usual.1));
        for w in &d.windows {
            let state = if w.minimized { "minimized" } else { "window" };
            let (frame, name) = (rect_text(w.frame), named_text(&w.window));
            out.push_str(&format!("  {state} {frame} {name}\n"));
        }
    }
    out
}

fn rect_text(r: Rect) -> String {
    format!("{} {} {} {}", r.x, r.y, r.width, r.height)
}

/// Four numbers from the start of `s`, and the rest.
fn parse_rect<'a>(s: &'a str, line: usize, what: &str) -> Result<(Rect, &'a str), String> {
    let mut rest = s;
    let mut v = [0.0; 4];
    for x in &mut v {
        let (w, r) = word(rest.trim_start());
        *x = w
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && n.abs() < 1e7)
            .ok_or_else(|| format!("line {line}: {what} {w:?} is not a number of pixels"))?;
        rest = r;
    }
    let [x, y, width, height] = v;
    if width <= 0.0 || height <= 0.0 {
        return Err(format!("line {line}: {what} {width} by {height} is empty"));
    }
    let r = Rect {
        x,
        y,
        width,
        height,
    };
    Ok((r, rest))
}

fn parse_size(s: &str, line: usize) -> Result<(f64, f64), String> {
    // The same rules as for a frame, which starts at a corner.
    let (r, _) =
        parse_rect(&format!("0 0 {}", s.trim()), line, "usual").map(|(r, rest)| (r, rest.len()))?;
    Ok((r.width, r.height))
}

/// A `desktop` block after its first line.
fn parse_desk(ls: &mut Lines<'_>, n: usize) -> Result<DeskLayout, String> {
    let area = match ls.next() {
        Some((n, l)) if word(l).0 == "area" => parse_rect(word(l).1, n, "area")?.0,
        _ => return Err(format!("line {n}: a desktop has no area")),
    };
    let mut usual = (area.width, area.height);
    if let Some((n, l)) = ls.peek()
        && let ("usual", size) = word(l)
    {
        usual = parse_size(size, n)?;
        ls.next();
    }
    let mut windows = Vec::new();
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        let minimized = match w {
            "window" => false,
            "minimized" => true,
            _ => break,
        };
        ls.next();
        let (frame, name) = parse_rect(rest, n, "window")?;
        windows.push(SavedWindow {
            window: parse_named(name, n, ls.ver)?,
            frame,
            minimized,
        });
    }
    Ok(DeskLayout {
        area,
        usual,
        windows,
    })
}

struct Lines<'a> {
    lines: Vec<(usize, &'a str)>,
    at: usize,
    /// The file's version: how a window is written.
    ver: u32,
}

impl<'a> Lines<'a> {
    fn peek(&self) -> Option<(usize, &'a str)> {
        self.lines.get(self.at).copied()
    }
    fn next(&mut self) -> Option<(usize, &'a str)> {
        let l = self.peek();
        self.at += 1;
        l
    }
}

fn word(line: &str) -> (&str, &str) {
    match line.split_once(' ') {
        Some((w, rest)) => (w, rest),
        None => (line, ""),
    }
}

fn index(s: &str, line: usize, what: &str) -> Result<usize, String> {
    s.trim()
        .parse::<usize>()
        .map_err(|_| format!("line {line}: {what} {s:?} is not a whole number"))
}

const MAX_DEPTH: usize = 64;

fn parse_node(ls: &mut Lines<'_>, depth: usize) -> Result<SavedNode, String> {
    if depth > MAX_DEPTH {
        return Err("splits nested deeper than 64".into());
    }
    let (n, line) = ls
        .next()
        .ok_or_else(|| "the file ends where a pane or split should be".to_string())?;
    let (w, rest) = word(line);
    match w {
        "pane" => {
            let active = index(rest, n, "active tab")?;
            let mut tabs = Vec::new();
            while let Some((_, l)) = ls.peek() {
                let (w, name) = word(l);
                if w != "tab" {
                    break;
                }
                ls.next();
                tabs.push(parse_named(name, n, ls.ver)?);
            }
            Ok(SavedNode::Pane { tabs, active })
        }
        "row" | "column" => {
            let ratio: f64 = rest
                .trim()
                .parse()
                .map_err(|_| format!("line {n}: ratio {rest:?} is not a number"))?;
            if !(ratio.is_finite() && ratio > 0.0 && ratio < 1.0) {
                return Err(format!("line {n}: ratio {ratio} is not between 0 and 1"));
            }
            let dir = if w == "row" { Dir::Row } else { Dir::Column };
            let a = parse_node(ls, depth + 1)?;
            let b = parse_node(ls, depth + 1)?;
            Ok(SavedNode::Split {
                dir,
                ratio,
                a: Box::new(a),
                b: Box::new(b),
            })
        }
        _ => Err(format!(
            "line {n}: expected pane, row or column, found {w:?}"
        )),
    }
}

fn leaves(n: &SavedNode) -> usize {
    match n {
        SavedNode::Pane { .. } => 1,
        SavedNode::Split { a, b, .. } => leaves(a) + leaves(b),
    }
}

/// A folder's head lines before its tree: `focus`, `maximized`, `max-group`, `row-min`, in any
/// order.
type Head = (usize, Option<usize>, Vec<usize>, Option<f64>);

fn parse_head(ls: &mut Lines<'_>) -> Result<Head, String> {
    let (mut focus, mut maximized, mut group, mut row_min) = (0usize, None, Vec::new(), None);
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        match w {
            "focus" => focus = index(rest, n, "focus")?,
            "maximized" => maximized = Some(index(rest, n, "maximized")?),
            "max-group" if ls.ver >= 4 => {
                group = rest
                    .split_whitespace()
                    .map(|g| index(g, n, "max-group pane"))
                    .collect::<Result<_, _>>()?;
            }
            "row-min" => {
                let h: f64 = rest
                    .trim()
                    .parse()
                    .map_err(|_| format!("line {n}: row-min {rest:?} is not a number"))?;
                if !(h.is_finite() && h > 0.0) {
                    return Err(format!("line {n}: row-min {h} is not a positive height"));
                }
                row_min = Some(h);
            }
            _ => break,
        }
        ls.next();
    }
    Ok((focus, maximized, group, row_min))
}

const MAX_SOURCES: usize = 100_000;
const MAX_SOURCE_COLUMNS: usize = 1_000_000;

fn parse_whole<T: std::str::FromStr>(s: &str, line: usize, what: &str) -> Result<T, String> {
    s.trim()
        .parse::<T>()
        .map_err(|_| format!("line {line}: {what} {s:?} is not a whole number"))
}

/// A `source` block: its first line is already taken (`head`, the window), the lines after it
/// are `sheet`, `kind`, `path`, `stamp` (all four required), `table`, `col`, and the settings.
fn parse_source(ls: &mut Lines<'_>, n: usize, head: &str) -> Result<Source, String> {
    let window = parse_named(head, n, ls.ver)?;
    let (mut sheet, mut dest, mut path, mut stamp) = (None, None, None, None);
    let (mut table, mut table_name) = (0usize, String::new());
    let mut columns: Vec<String> = Vec::new();
    let mut set = Settings::default();
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        match w {
            "sheet" => sheet = Some(unescape(rest, n)?),
            "kind" => dest = Some(parse_dest(rest, n)?),
            "path" => path = Some(PathBuf::from(unescape(rest, n)?)),
            "stamp" => {
                let (a, b) = word(rest.trim());
                stamp = Some((
                    parse_whole::<u64>(a, n, "size")?,
                    parse_whole::<u128>(b, n, "modification time")?,
                ));
            }
            "table" => {
                let (a, b) = word(rest);
                table = parse_whole::<usize>(a, n, "table")?;
                table_name = unescape(b, n)?;
            }
            "col" => {
                if columns.len() >= MAX_SOURCE_COLUMNS {
                    return Err(format!("line {n}: more than {MAX_SOURCE_COLUMNS} columns"));
                }
                columns.push(unescape(rest, n)?);
            }
            "encoding" => {
                set.encoding = Some(
                    Encoding::ALL
                        .into_iter()
                        .find(|e| e.label() == rest.trim())
                        .ok_or_else(|| format!("line {n}: unknown encoding {rest:?}"))?,
                );
            }
            "delimiter" => {
                set.delimiter = Some(
                    Delimiter::ALL
                        .into_iter()
                        .find(|d| d.label() == rest.trim())
                        .ok_or_else(|| format!("line {n}: unknown delimiter {rest:?}"))?,
                );
            }
            "decimal" => {
                set.decimal = Some(match rest.trim() {
                    "Point" => Decimal::Point,
                    "Comma" => Decimal::Comma,
                    other => return Err(format!("line {n}: unknown decimal {other:?}")),
                });
            }
            "headers" => set.header_lines = Some(parse_whole::<usize>(rest, n, "headers")?),
            "roles" => {
                set.roles = Some(
                    rest.split_whitespace()
                        .map(|r| match r {
                            "longname" => Ok(HeaderRole::LongName),
                            "units" => Ok(HeaderRole::Units),
                            "comments" => Ok(HeaderRole::Comments),
                            "skip" => Ok(HeaderRole::Skip),
                            other => Err(format!("line {n}: unknown header role {other:?}")),
                        })
                        .collect::<Result<_, _>>()?,
                );
            }
            "skip-comments" => {
                set.skip_comments = Some(match rest.trim() {
                    "yes" => true,
                    "no" => false,
                    other => {
                        return Err(format!(
                            "line {n}: skip-comments {other:?} is not yes or no"
                        ));
                    }
                });
            }
            "type" => {
                let (i, t) = word(rest.trim());
                let i = parse_whole::<usize>(i, n, "column index")?;
                if i >= MAX_SOURCE_COLUMNS {
                    return Err(format!("line {n}: column index {i} is too large"));
                }
                let t = match t.trim() {
                    "numeric" => ColType::Numeric,
                    "text" => ColType::Text,
                    "date" => ColType::Date,
                    other => return Err(format!("line {n}: unknown column type {other:?}")),
                };
                if set.types.len() <= i {
                    set.types.resize(i + 1, None);
                }
                set.types[i] = Some(t);
            }
            _ => break,
        }
        ls.next();
    }
    let missing = |what: &str| format!("line {n}: a source has no {what}");
    let (size, mtime) = stamp.ok_or_else(|| missing("stamp"))?;
    Ok(Source {
        window,
        sheet: sheet.ok_or_else(|| missing("sheet"))?,
        dest: dest.ok_or_else(|| missing("kind"))?,
        path: path.ok_or_else(|| missing("path"))?,
        size,
        mtime,
        table,
        table_name,
        columns,
        settings: set,
    })
}

/// `active`, `view` and `link-x` lines, `source` blocks, then one `folder` or `desktop` block
/// per rearranged folder.
fn parse_body(ls: &mut Lines<'_>) -> Result<Saved, String> {
    let (mut active, mut linked_x) = (None, Vec::new());
    let mut view = Arrangement::default();
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        match w {
            "active" => active = Some(parse_path(rest, n)?),
            "view" if ls.ver >= DESK_VERSION => {
                view = match rest.trim() {
                    "grid" => Arrangement::Grid,
                    "desktop" => Arrangement::Desktop,
                    other => {
                        return Err(format!("line {n}: view {other:?} is not desktop or grid"));
                    }
                };
            }
            "link-x" => linked_x.push(parse_named(rest, n, ls.ver)?),
            _ => break,
        }
        ls.next();
    }
    let mut sources = Vec::new();
    while ls.ver >= SOURCES_VERSION
        && let Some((n, l)) = ls.peek()
    {
        let (w, rest) = word(l);
        if w != "source" {
            break;
        }
        ls.next();
        if sources.len() >= MAX_SOURCES {
            return Err(format!("line {n}: more than {MAX_SOURCES} sources"));
        }
        sources.push(parse_source(ls, n, rest)?);
    }
    let mut folders: Vec<(FolderPath, FolderLayout)> = Vec::new();
    let mut desks: Vec<(FolderPath, DeskLayout)> = Vec::new();
    while let Some((n, l)) = ls.next() {
        let (w, rest) = word(l);
        if w == "desktop" && ls.ver >= DESK_VERSION {
            let path = parse_path(rest, n)?;
            if desks.iter().any(|(p, _)| *p == path) {
                return Err(format!(
                    "line {n}: desktop {} comes twice",
                    path_text(&path)
                ));
            }
            desks.push((path, parse_desk(ls, n)?));
            continue;
        }
        if w != "folder" {
            return Err(format!("line {n}: expected folder, found {w:?}"));
        }
        let path = parse_path(rest, n)?;
        if folders.iter().any(|(p, _)| *p == path) {
            return Err(format!("line {n}: folder {} comes twice", path_text(&path)));
        }
        let cards = ls.peek().is_some_and(|(_, l)| l == OVERVIEW);
        if cards {
            ls.next();
        }
        let (focus, maximized, max_group, row_min) = parse_head(ls)?;
        let root = parse_node(ls, 0)?;
        let count = leaves(&root);
        if focus >= count
            || maximized.is_some_and(|m| m >= count)
            || max_group.iter().any(|&g| g >= count)
        {
            return Err(format!(
                "line {n}: focus, maximized or max-group names a pane past the {count} there are"
            ));
        }
        let fl = FolderLayout {
            root,
            cards,
            focus,
            maximized,
            max_group,
            row_min,
        };
        folders.push((path, fl));
    }
    Ok(Saved {
        active,
        linked_x,
        view,
        desks,
        folders,
        sources,
    })
}

/// Reads a layout file of the current version. An older version is `Unusable::Older`; any
/// deviation from the format is `Unusable::Broken` and says where. The caller ignores the file
/// then and keeps the automatic arrangement.
pub fn parse(text: &str) -> Result<Saved, Unusable> {
    let lines: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty() && (!l.starts_with('#') || *l == OVERVIEW))
        .collect();
    let mut ls = Lines {
        lines,
        at: 0,
        ver: VERSION,
    };
    let (_, head) = ls.next().ok_or("the file is empty")?;
    let (magic, ver) = word(head);
    if magic != MAGIC && magic != LEGACY_MAGIC {
        return Err(format!("not a layout file (first line {head:?})").into());
    }
    let saved = match ver.trim().parse::<u32>() {
        Ok(v @ OLDEST_READ..=DESK_VERSION) => {
            ls.ver = v;
            parse_body(&mut ls)?
        }
        Ok(v @ 1..OLDEST_READ) => return Err(Unusable::Older(v)),
        _ => {
            return Err(Unusable::Broken(format!(
                "unknown layout version {:?} (this Exodus reads {DESK_VERSION})",
                ver.trim()
            )));
        }
    };
    if let Some((n, l)) = ls.next() {
        return Err(Unusable::Broken(format!(
            "line {n}: unexpected {l:?} after the layout"
        )));
    }
    Ok(saved)
}

/// A tree row to its window in the file (id and name); `None` for a row that is no window.
pub type NameOf<'a> = &'a dyn Fn(usize) -> Option<Named>;
/// A window in the file to its tree row; `None` when the project has no such window.
pub type RowOf<'a> = &'a dyn Fn(&Named) -> Option<usize>;

fn save_node(n: &Node, ws: &Workspace, name_of: NameOf<'_>) -> SavedNode {
    match n {
        Node::Leaf(id) => {
            let p = ws.panes.get(id).cloned().unwrap_or_default();
            // A tab whose window has no name cannot be found again; it is left out, and the
            // active index follows the tabs that stay.
            let mut tabs = Vec::new();
            let mut active = 0;
            for (i, t) in p.tabs.iter().enumerate() {
                if let Some(name) = name_of(*t) {
                    if i == p.active {
                        active = tabs.len();
                    }
                    tabs.push(name);
                }
            }
            SavedNode::Pane { tabs, active }
        }
        Node::Split { dir, ratio, a, b } => SavedNode::Split {
            dir: *dir,
            ratio: *ratio,
            a: Box::new(save_node(a, ws, name_of)),
            b: Box::new(save_node(b, ws, name_of)),
        },
    }
}

/// One folder's arrangement as `ws` has it, windows named by `name_of` (tree row to name).
pub fn save_folder(ws: &Workspace, name_of: NameOf<'_>) -> FolderLayout {
    let order = ws.leaves();
    let pos = |id: PaneId| order.iter().position(|&p| p == id);
    let maximized = ws.maximized.and_then(pos);
    FolderLayout {
        root: save_node(&ws.root, ws, name_of),
        focus: pos(ws.focus).unwrap_or(0),
        maximized,
        max_group: if maximized.is_some() {
            ws.max_group.iter().filter_map(|&g| pos(g)).collect()
        } else {
            Vec::new()
        },
        row_min: ws.row_min,
        cards: ws.cards,
    }
}

/// The whole file: the folder shown, the linked graphs and the workspaces of those `folders`
/// the user rearranged. A folder in its automatic arrangement is left out, so the next Exodus
/// arranges it by its own rules.
pub fn save(
    active: FolderPath,
    folders: &[(FolderPath, &Workspace)],
    linked_x: &[usize],
    name_of: NameOf<'_>,
) -> Saved {
    Saved {
        active: Some(active),
        linked_x: linked_x.iter().filter_map(|&g| name_of(g)).collect(),
        folders: folders
            .iter()
            .filter(|(_, ws)| ws.rearranged && ws.desk.is_none())
            .map(|(p, ws)| (p.clone(), save_folder(ws, name_of)))
            .collect(),
        desks: folders
            .iter()
            .filter(|(_, ws)| ws.rearranged)
            .filter_map(|(p, ws)| Some((p.clone(), save_desk(ws, name_of)?)))
            .collect(),
        ..Saved::default()
    }
}

/// A folder's desktop as `ws` has it. A window that fills the work area is saved where it lies
/// on the desk: a project opens on its desktop.
fn save_desk(ws: &Workspace, name_of: NameOf<'_>) -> Option<DeskLayout> {
    let d = ws.desk.as_ref()?;
    // A hundredth of a pixel is finer than anything shown.
    let tidy = |r: Rect| {
        let f = |v: f64| (v * 100.0).round() / 100.0;
        Rect {
            x: f(r.x),
            y: f(r.y),
            width: f(r.width),
            height: f(r.height),
        }
    };
    // The shelf first, in its order: a window taken off it comes to the front anyway.
    let up = d.order.iter().filter(|id| !d.minimized.contains(id));
    let windows = d
        .minimized
        .iter()
        .chain(up)
        .filter_map(|id| {
            Some(SavedWindow {
                window: name_of(ws.panes.get(id)?.current()?)?,
                frame: tidy(*d.frames.get(id)?),
                minimized: d.minimized.contains(id),
            })
        })
        .collect();
    Some(DeskLayout {
        area: tidy(d.extent),
        usual: d.usual,
        windows,
    })
}

/// A saved desktop made into a workspace again, and the names of the windows it cannot find.
pub fn restore_desk(s: &DeskLayout, row_of: RowOf<'_>) -> (Workspace, Vec<String>) {
    let mut missing = Vec::new();
    let mut windows: Vec<(usize, Rect, bool)> = Vec::new();
    for w in &s.windows {
        match row_of(&w.window) {
            Some(r) if windows.iter().all(|o| o.0 != r) => windows.push((r, w.frame, w.minimized)),
            Some(_) => {}
            None => missing.push(w.window.name.clone()),
        }
    }
    let mut ws = crate::desk::of(&windows, s.area, s.usual);
    ws.rearranged = true;
    (ws, missing)
}

/// A saved arrangement made into a workspace again, windows found by `row_of` (window in the
/// file to tree row). Names it cannot find are left out and returned. A pane left without tabs
/// stays, so the split looks as it was saved. It counts as rearranged, so it is saved again.
pub fn restore(s: &FolderLayout, row_of: RowOf<'_>) -> Option<(Workspace, Vec<String>)> {
    fn go(
        n: &SavedNode,
        row_of: RowOf<'_>,
        panes: &mut BTreeMap<PaneId, Pane>,
        missing: &mut Vec<String>,
    ) -> Node {
        match n {
            SavedNode::Pane { tabs, active } => {
                let id = panes.len() as PaneId + 1;
                let mut kept = Vec::new();
                let mut act = 0;
                for (i, name) in tabs.iter().enumerate() {
                    match row_of(name) {
                        Some(r) if !kept.contains(&r) => {
                            if i == *active {
                                act = kept.len();
                            }
                            kept.push(r);
                        }
                        Some(_) => {}
                        None => missing.push(name.name.clone()),
                    }
                }
                panes.insert(
                    id,
                    Pane {
                        tabs: kept,
                        active: act,
                    },
                );
                Node::Leaf(id)
            }
            SavedNode::Split { dir, ratio, a, b } => {
                let a = go(a, row_of, panes, missing);
                let b = go(b, row_of, panes, missing);
                Node::Split {
                    dir: *dir,
                    ratio: *ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }
            }
        }
    }
    let mut panes = BTreeMap::new();
    let mut missing = Vec::new();
    let root = go(&s.root, row_of, &mut panes, &mut missing);
    // Leaves are numbered in tree order from 1, so a tree position is an id less one.
    let id = |i: usize| i as PaneId + 1;
    let mut ws = Workspace::restore(root, panes, id(s.focus), s.maximized.map(id))?;
    ws.row_min = s.row_min;
    ws.cards = s.cards && s.max_group.is_empty();
    if ws.maximized.is_some() {
        ws.max_group = s
            .max_group
            .iter()
            .map(|&g| id(g))
            .filter(|g| ws.panes.contains_key(g) && Some(*g) != ws.maximized)
            .collect();
    }
    ws.rearranged = true;
    Some((ws, missing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::Edge;

    /// A pane whose windows have the ids 1, 2, ... in the order given.
    fn pane(tabs: &[&str], active: usize) -> SavedNode {
        SavedNode::Pane {
            tabs: tabs
                .iter()
                .enumerate()
                .map(|(i, s)| Named::new(i as u32 + 1, s))
                .collect(),
            active,
        }
    }

    fn path(p: &[&str]) -> FolderPath {
        p.iter().map(|s| s.to_string()).collect()
    }

    fn sample() -> Saved {
        Saved {
            view: Arrangement::Desktop,
            desks: Vec::new(),
            active: Some(path(&["Figures"])),
            linked_x: vec![Named::new(3, "Graph1"), Named::new(9, "Decay fit")],
            folders: vec![
                (
                    path(&[]),
                    FolderLayout {
                        root: pane(&["Book1"], 0),
                        focus: 0,
                        maximized: None,
                        max_group: Vec::new(),
                        row_min: None,
                        cards: false,
                    },
                ),
                (
                    path(&["Figures"]),
                    FolderLayout {
                        root: SavedNode::Split {
                            dir: Dir::Row,
                            ratio: 0.37,
                            a: Box::new(pane(&["Graph1", "Book1"], 1)),
                            b: Box::new(SavedNode::Split {
                                dir: Dir::Column,
                                ratio: 0.5,
                                a: Box::new(pane(&["Decay fit \\ two\nlines"], 0)),
                                b: Box::new(pane(&[], 0)),
                            }),
                        },
                        focus: 2,
                        maximized: Some(1),
                        max_group: vec![2],
                        row_min: None,
                        cards: false,
                    },
                ),
                (
                    path(&["Raw", "a/b \\ c"]),
                    FolderLayout {
                        root: pane(&["Book2"], 0),
                        focus: 0,
                        maximized: None,
                        max_group: Vec::new(),
                        row_min: Some(320.0),
                        cards: false,
                    },
                ),
            ],
            sources: Vec::new(),
        }
    }

    #[test]
    fn an_automatic_grid_can_reflow_after_reopen_and_older_files_keep_splits() {
        let mut saved = sample();
        let card = &mut saved.folders[1].1;
        card.cards = true;
        card.max_group.clear();
        let out = print(&saved);
        let reopened = parse(&out).unwrap();
        assert_eq!(saved, reopened);
        let (ws, _) = restore(&reopened.folders[1].1, &|t| Some(t.id as usize)).unwrap();
        assert!(ws.cards);
        let older = parse(&out.replace(OVERVIEW, "")).unwrap();
        let (old, _) = restore(&older.folders[1].1, &|t| Some(t.id as usize)).unwrap();
        assert!(!old.cards);
        assert_eq!(old.panes, ws.panes);
        assert_eq!(old.root, ws.root);
    }

    #[test]
    fn print_then_parse_gives_the_same_layout() {
        let s = sample();
        let text = print(&s);
        assert!(text.starts_with("exodus-layout 4\n"));
        assert_eq!(parse(&text).unwrap(), s);
        // Ratios survive exactly.
        let mut odd = sample();
        if let SavedNode::Split { ratio, .. } = &mut odd.folders[1].1.root {
            *ratio = 1.0 / 3.0;
        }
        assert_eq!(parse(&print(&odd)).unwrap(), odd);
    }

    #[test]
    fn the_printed_form_is_readable() {
        let text = print(&sample());
        assert!(text.contains("active /Figures\n"), "{text}");
        assert!(text.contains("link-x 9 Decay fit\n"));
        assert!(text.contains("folder /\n  focus 0\n  pane 0\n    tab 1 Book1\n"));
        assert!(text.contains(
            "folder /Figures\n  focus 2\n  maximized 1\n  max-group 2\n  row 0.37\n    pane 1\n      tab 1 Graph1\n"
        ));
        assert!(text.contains("folder /Raw/a\\/b \\\\ c\n"), "{text}");
        assert!(
            text.contains("  row-min 320\n  pane 0\n    tab 1 Book2\n"),
            "{text}"
        );
    }

    #[test]
    fn files_of_an_older_version_are_recognised_and_not_used() {
        let v1 = "exodus-layout 1\nfocus 1\nrow 0.25\n  pane 0\n    tab Graph1\n  pane 0\n    tab Book1\n";
        assert_eq!(parse(v1), Err(Unusable::Older(1)));
        let v2 = "# by hand\nordinate-layout 2\nactive /\nfolder /\n  focus 0\n  pane 0\n    tab Book1\n";
        assert_eq!(parse(v2), Err(Unusable::Older(2)));
        // Whatever follows the first line: an older file is not read at all.
        assert_eq!(
            parse("exodus-layout 2\nnonsense\n"),
            Err(Unusable::Older(2))
        );
        // A newer or unknown version is broken, not older.
        for v in [
            "exodus-layout 7\n",
            "exodus-layout 0\n",
            "exodus-layout x\n",
        ] {
            assert!(matches!(parse(v), Err(Unusable::Broken(_))), "{v}");
        }
    }

    #[test]
    fn a_file_without_folders_keeps_the_folder_shown_and_the_links() {
        let s = Saved {
            view: Arrangement::Desktop,
            desks: Vec::new(),
            active: Some(path(&["Raw"])),
            linked_x: vec![Named::new(4, "Graph1")],
            folders: Vec::new(),
            sources: Vec::new(),
        };
        let text = print(&s);
        assert_eq!(text, "exodus-layout 4\nactive /Raw\nlink-x 4 Graph1\n");
        assert_eq!(parse(&text).unwrap(), s);
        assert_eq!(parse("exodus-layout 4\n").unwrap().folders.len(), 0);
        assert_eq!(parse("exodus-layout 3\n").unwrap().folders.len(), 0);
    }

    /// Two windows on a desk, one of them minimized, in a project that shows the grid.
    fn desks() -> Saved {
        let window = |id, name: &str, x, minimized| SavedWindow {
            window: Named::new(id, name),
            frame: Rect {
                x,
                y: -12.5,
                width: 640.0,
                height: 480.25,
            },
            minimized,
        };
        Saved {
            view: Arrangement::Grid,
            desks: vec![(
                path(&["Raw"]),
                DeskLayout {
                    area: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 1900.0,
                        height: 900.0,
                    },
                    usual: (640.0, 480.0),
                    windows: vec![
                        window(4, "Graph 1", 10.0, false),
                        window(9, "Book1", 300.0, true),
                    ],
                },
            )],
            active: None,
            linked_x: Vec::new(),
            folders: Vec::new(),
            sources: Vec::new(),
        }
    }

    #[test]
    fn a_desktop_is_written_as_version_6_and_read_back() {
        let s = desks();
        let text = print(&s);
        assert_eq!(
            text,
            "exodus-layout 6\nview grid\ndesktop /Raw\n  area 0 0 1900 900\n  usual 640 480\n  \
             window 10 -12.5 640 480.25 4 Graph 1\n  minimized 300 -12.5 640 480.25 9 Book1\n"
        );
        assert_eq!(parse(&text).unwrap(), s);
        let row = |n: &Named| ["Graph 1", "Book1"].iter().position(|w| *w == n.name);
        let (ws, missing) = restore_desk(&s.desks[0].1, &row);
        assert!(missing.is_empty());
        let desk = ws.desk.as_ref().unwrap();
        assert_eq!((desk.frames.len(), desk.minimized.len()), (2, 1));
        // A window that is gone is named and the rest is shown.
        let (ws, missing) = restore_desk(&s.desks[0].1, &|n| (n.name == "Book1").then_some(0));
        assert_eq!((ws.panes.len(), missing), (1, vec!["Graph 1".to_string()]));
    }

    #[test]
    fn a_broken_desktop_is_refused_with_its_line() {
        let good = print(&desks());
        for (from, to) in [
            ("  area 0 0 1900 900\n", ""),
            ("area 0 0 1900 900", "area 0 0 1900"),
            ("area 0 0 1900 900", "area 0 0 NaN 900"),
            ("area 0 0 1900 900", "area 0 0 1900 -1"),
            ("usual 640 480", "usual 640"),
            ("usual 640 480", "usual inf 480"),
            ("view grid", "view heap"),
            ("window 10 ", "window ten "),
        ] {
            assert!(good.contains(from), "{from}");
            let text = good.replacen(from, to, 1);
            assert!(
                matches!(parse(&text), Err(Unusable::Broken(e)) if e.contains("line")),
                "{from:?} as {to:?}"
            );
        }
    }

    #[test]
    fn a_workspace_survives_save_and_restore() {
        let names = ["Graph1", "Graph2", "Book1", "Notes"];
        let name_of = |t: usize| names.get(t).map(|s| Named::new(t as u32 + 1, s));
        let row_of = |n: &Named| names.iter().position(|s| *s == n.name);
        let mut ws = Workspace::new(Some(0));
        ws.add_tab(1, 2);
        let right = ws.split(1, Edge::Right, 1);
        ws.split(right, Edge::Bottom, 3);
        ws.set_ratio(&[], 0.3);
        ws.focus = right;
        ws.row_min = Some(320.0);
        let mut other = Workspace::new(Some(3));
        other.rearranged = true;
        let saved = save(
            vec!["A".into()],
            &[(vec!["A".into()], &ws), (vec![], &other)],
            &[0, 1],
            &name_of,
        );
        let back = parse(&print(&saved)).unwrap();
        assert_eq!(back, saved);
        assert_eq!(
            back.linked_x,
            vec![Named::new(1, "Graph1"), Named::new(2, "Graph2")]
        );
        let (ws2, missing) = restore(&back.folders[0].1, &row_of).unwrap();
        assert!(missing.is_empty());
        let area = exodus_scene::Rect {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        let rects = |w: &Workspace| w.layout(area).0.iter().map(|p| p.1).collect::<Vec<_>>();
        assert_eq!(rects(&ws2), rects(&ws));
        let tabs = |w: &Workspace| {
            w.leaves()
                .iter()
                .map(|id| (w.panes[id].tabs.clone(), w.panes[id].active))
                .collect::<Vec<_>>()
        };
        assert_eq!(tabs(&ws2), tabs(&ws));
        assert_eq!(ws2.focused().tabs, vec![1]);
        assert_eq!(ws2.row_min, Some(320.0));
        assert!(
            ws2.rearranged,
            "a restored arrangement is the user's, saved again"
        );
        let (o2, _) = restore(&back.folders[1].1, &row_of).unwrap();
        assert_eq!(tabs(&o2), tabs(&other));
        // A window the project lost is left out and named.
        let fewer = |n: &Named| (n.name != "Graph2").then(|| row_of(n)).flatten();
        let (_, missing) = restore(&back.folders[0].1, &fewer).unwrap();
        assert_eq!(missing, vec!["Graph2".to_string()]);
    }

    #[test]
    fn the_example_of_the_format_document_reads() {
        let doc = include_str!("../../../docs/layout-file.md");
        let ex = doc
            .split("```\n")
            .find(|b| b.starts_with("exodus-layout 4"))
            .expect("the document shows a version 4 file");
        let l = parse(ex).expect("the example reads");
        assert_eq!(l.folders.len(), 3);
    }

    #[test]
    fn broken_or_foreign_files_are_errors_not_guesses() {
        let broken = |s: &str| matches!(parse(s), Err(Unusable::Broken(_)));
        assert!(broken(""));
        assert!(broken("something else 3\npane 0\n"));
        let Err(Unusable::Broken(v)) = parse("exodus-layout 7\npane 0\n") else {
            panic!("version 7 is not ours");
        };
        assert!(v.contains("unknown layout version"), "{v}");
        let deep = format!("exodus-layout 3\nfolder /\n{}", "row 0.5\n".repeat(100));
        assert!(broken(&deep));
        for v3 in [
            // A tree outside a folder, a folder twice, bad paths, bad heads and trees.
            "exodus-layout 3\npane 0\n",
            "exodus-layout 3\nfolder /\npane 0\nfolder /\npane 0\n",
            "exodus-layout 3\nfolder Raw\npane 0\n",
            "exodus-layout 3\nfolder /Raw//x\npane 0\n",
            "exodus-layout 3\nfolder /Raw\\q\npane 0\n",
            "exodus-layout 3\nactive Raw\nfolder /\npane 0\n",
            "exodus-layout 3\nfolder /\nfocus 1\npane 0\n",
            "exodus-layout 3\nfolder /\nmaximized 2\npane 0\n",
            "exodus-layout 3\nfolder /\nrow-min 0\npane 0\n",
            "exodus-layout 3\nfolder /\nrow-min x\npane 0\n",
            "exodus-layout 3\nfolder /\n",
            "exodus-layout 3\nfolder /\nrow 0.5\npane 0\n",
            "exodus-layout 3\nfolder /\nrow 1.5\npane 0\npane 0\n",
            "exodus-layout 3\nfolder /\npane x\n",
            "exodus-layout 3\nfolder /\npane 0\n  tab a\\q\n",
            "exodus-layout 3\nfolder /\npane 0\nlink-x Graph1\n",
        ] {
            assert!(broken(v3), "{v3}");
        }
        // Comments and blank lines are fine.
        let ok =
            parse("# saved by hand\nordinate-layout 3\n\nfolder /\n# x\n  pane 0\n  tab Graph1\n")
                .unwrap();
        assert_eq!(ok.folders[0].0, path(&[]));
        assert_eq!(
            ok.folders[0].1.root,
            SavedNode::Pane {
                tabs: vec![Named::new(0, "Graph1")],
                active: 0
            }
        );
    }

    #[test]
    fn only_rearranged_folders_are_saved() {
        let names = ["Graph1", "Graph2"];
        let name_of = |t: usize| names.get(t).map(|s| Named::new(t as u32 + 1, s));
        let auto = Workspace::new(Some(0));
        let mut moved = Workspace::new(Some(0));
        moved.split(1, Edge::Right, 1);
        // Only looked at: a tab chosen, the focus moved. Still automatic.
        let mut looked = Workspace::new(Some(0));
        looked.add_tab(1, 0);
        looked.focus = 1;
        let saved = save(
            vec!["B".into()],
            &[
                (vec!["A".into()], &auto),
                (vec!["B".into()], &moved),
                (vec!["C".into()], &looked),
            ],
            &[],
            &name_of,
        );
        let kept: Vec<&FolderPath> = saved.folders.iter().map(|f| &f.0).collect();
        assert_eq!(kept, vec![&vec!["B".to_string()]]);
        // Nothing rearranged: the folder shown is all there is.
        let saved = save(vec![], &[(vec![], &auto)], &[], &name_of);
        assert_eq!(print(&saved), "exodus-layout 4\nactive /\n");
    }

    #[test]
    fn two_windows_of_one_name_keep_their_ids_and_a_version_3_file_still_reads() {
        // QA3 R2: two books named Book1 (ids 21 and 30); the pane shows the one with id 30.
        let s = Saved {
            view: Arrangement::Desktop,
            desks: Vec::new(),
            active: None,
            linked_x: Vec::new(),
            sources: Vec::new(),
            folders: vec![(
                path(&["Folder1"]),
                FolderLayout {
                    root: SavedNode::Pane {
                        tabs: vec![Named::new(30, "Book1"), Named::new(21, "Book1")],
                        active: 0,
                    },
                    focus: 0,
                    maximized: None,
                    max_group: Vec::new(),
                    row_min: None,
                    cards: false,
                },
            )],
        };
        let text = print(&s);
        assert!(
            text.contains("tab 30 Book1\n      tab 21 Book1\n")
                || text.contains("tab 30 Book1\n    tab 21 Book1\n"),
            "{text}"
        );
        assert_eq!(parse(&text).unwrap(), s);
        // Version 3 named windows only: they read with id 0, and by name.
        let v3 =
            parse("exodus-layout 3\nlink-x Graph 1\nfolder /\n  pane 0\n    tab Book 1\n").unwrap();
        assert_eq!(v3.linked_x, vec![Named::new(0, "Graph 1")]);
        assert_eq!(
            v3.folders[0].1.root,
            SavedNode::Pane {
                tabs: vec![Named::new(0, "Book 1")],
                active: 0,
            }
        );
        // In version 4 the id is required, and max-group is not a version 3 line.
        assert!(parse("exodus-layout 4\nfolder /\n  pane 0\n    tab Book1\n").is_err());
        assert!(parse("exodus-layout 3\nfolder /\n  max-group 0\n  pane 0\n").is_err());
    }

    fn source(sheet: &str, dest: Dest) -> Source {
        Source {
            window: Named::new(7, "Book1"),
            sheet: sheet.to_string(),
            dest,
            path: PathBuf::from("/data/run 1\\x/messung.csv"),
            size: 1234,
            mtime: 1_700_000_000_123_456_789,
            table: 1,
            table_name: "Run 2".into(),
            columns: vec!["A".into(), "B".into(), "my col".into()],
            settings: Settings {
                encoding: Some(Encoding::Latin1),
                delimiter: Some(Delimiter::Semicolon),
                decimal: Some(Decimal::Comma),
                header_lines: Some(2),
                roles: Some(vec![HeaderRole::LongName, HeaderRole::Skip]),
                skip_comments: Some(false),
                types: vec![None, Some(ColType::Text), None, Some(ColType::Date)],
            },
        }
    }

    #[test]
    fn what_a_sheet_remembers_of_its_file_survives_print_and_parse() {
        let mut s = sample();
        s.sources = vec![
            source("messung", Dest::NewBook),
            source("two\nlines", Dest::Append),
            Source {
                settings: Settings::default(),
                columns: Vec::new(),
                table_name: String::new(),
                table: 0,
                ..source("x", Dest::NewSheet)
            },
        ];
        let text = print(&s);
        assert!(text.starts_with("exodus-layout 5\n"), "{text}");
        assert_eq!(parse(&text).unwrap(), s);
    }

    #[test]
    fn a_layout_without_sources_is_still_written_as_version_4() {
        assert!(print(&sample()).starts_with("exodus-layout 4\n"));
        assert!(
            parse("exodus-layout 3\nlink-x Graph1\n")
                .unwrap()
                .sources
                .is_empty()
        );
    }

    #[test]
    fn a_broken_source_names_its_line() {
        let ok = print(&Saved {
            view: Arrangement::Desktop,
            desks: Vec::new(),
            sources: vec![source("a", Dest::NewBook)],
            ..Saved::default()
        });
        assert!(parse(&ok).is_ok());
        for (from, to) in [
            ("kind book", "kind shelf"),
            ("stamp 1234 ", "stamp x "),
            ("encoding Latin-1", "encoding Klingon"),
            ("roles longname skip", "roles longname wrong"),
            ("type 1 text", "type 1 purple"),
            ("  path ", "  gone "),
        ] {
            let bad = ok.replace(from, to);
            assert!(parse(&bad).is_err(), "{to}");
        }
        // Version 4 has no source block.
        assert!(parse(&ok.replace("exodus-layout 5", "exodus-layout 4")).is_err());
    }

    #[test]
    fn the_panes_shown_with_a_maximized_one_survive_save_and_restore() {
        // QA3 R3: a pane split off a maximized one is shown with it; after reopen too.
        let name_of = |t: usize| Some(Named::new(t as u32 + 1, &format!("W{t}")));
        let row_of = |n: &Named| Some(n.id as usize - 1);
        let mut ws = Workspace::new(Some(0));
        let b = ws.split(1, Edge::Right, 1);
        ws.split(b, Edge::Right, 2);
        ws.maximized = Some(1);
        ws.max_group.insert(b);
        ws.rearranged = true;
        let saved = save(vec![], &[(vec![], &ws)], &[], &name_of);
        let back = parse(&print(&saved)).unwrap();
        assert_eq!(back.folders[0].1.max_group, vec![1]);
        let (ws2, _) = restore(&back.folders[0].1, &row_of).unwrap();
        assert_eq!(ws2.maximized, Some(1));
        assert_eq!(ws2.shown(), ws.shown());
    }
}
