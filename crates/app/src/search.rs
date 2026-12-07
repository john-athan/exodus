//! Project search: the index and the query. Pure; the sidebar that shows it is `searchview.rs`.
//!
//! Everything searched is folded (case and diacritics dropped, so "uber" finds "\u{fc}ber") and
//! written as lines into arenas, one string per window for its names and texts and one per
//! worksheet column for its cells. A query is its words, folded the same way; a line matches when
//! it holds every word as a substring. Scanning an arena is one `str::find` for the longest word
//! and a check of the others on the line around each hit, so a million cells take milliseconds.
//!
//! Memory is bounded: cell text beyond [`MAX_CELL_BYTES`] is left out and the index says so
//! ([`Index::truncated`]). Matrix values are not searched, only the names of matrices.

use crate::rows::{self, Kind, Row};
use crate::sheetedit;
use crate::table;
use exodus_model::{Cell, ColumnData, Project, Window, WindowId, is_missing};
use exodus_scene::{Color, FontFamily};
use std::collections::HashSet;
use std::ops::Range;

/// The most results kept for the list; the count goes on past it.
pub const MAX_HITS: usize = 500;
/// Folded cell text kept in the index, in bytes.
pub const MAX_CELL_BYTES: usize = 64 << 20;
/// A note or text longer than this many lines is indexed only up to it.
const MAX_LINES_PER_TEXT: usize = 20_000;
/// A snippet longer than this many characters is cut around the match.
const SNIPPET_CHARS: usize = 72;

// -- folding ------------------------------------------------------------------------------------

/// What a lowercase letter with a mark reads as without it.
fn base(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{e0}'..='\u{e5}' | '\u{101}' | '\u{103}' | '\u{105}' => "a",
        '\u{e6}' => "ae",
        '\u{e7}' | '\u{107}' | '\u{109}' | '\u{10b}' | '\u{10d}' => "c",
        '\u{10f}' | '\u{111}' => "d",
        '\u{e8}'..='\u{eb}' | '\u{113}' | '\u{115}' | '\u{117}' | '\u{119}' | '\u{11b}' => "e",
        '\u{11d}' | '\u{11f}' | '\u{121}' | '\u{123}' => "g",
        '\u{125}' | '\u{127}' => "h",
        '\u{ec}'..='\u{ef}' | '\u{129}' | '\u{12b}' | '\u{12d}' | '\u{12f}' | '\u{131}' => "i",
        '\u{135}' => "j",
        '\u{137}' => "k",
        '\u{13a}' | '\u{13c}' | '\u{13e}' | '\u{140}' | '\u{142}' => "l",
        '\u{f1}' | '\u{144}' | '\u{146}' | '\u{148}' => "n",
        '\u{f2}'..='\u{f6}' | '\u{f8}' | '\u{14d}' | '\u{14f}' | '\u{151}' => "o",
        '\u{153}' => "oe",
        '\u{155}' | '\u{157}' | '\u{159}' => "r",
        '\u{15b}' | '\u{15d}' | '\u{15f}' | '\u{161}' => "s",
        '\u{df}' => "ss",
        '\u{163}' | '\u{165}' | '\u{167}' => "t",
        '\u{f9}'..='\u{fc}'
        | '\u{169}'
        | '\u{16b}'
        | '\u{16d}'
        | '\u{16f}'
        | '\u{171}'
        | '\u{173}' => "u",
        '\u{175}' => "w",
        '\u{fd}' | '\u{ff}' | '\u{177}' => "y",
        '\u{17a}' | '\u{17c}' | '\u{17e}' => "z",
        _ => return None,
    })
}

/// Calls `f` with what `c` folds to: nothing for a combining mark, else its lowercase without
/// diacritics (one or two characters).
fn fold_char(c: char, f: &mut impl FnMut(char)) {
    if c.is_ascii() {
        f(c.to_ascii_lowercase());
        return;
    }
    if ('\u{300}'..='\u{36f}').contains(&c) {
        return;
    }
    for l in c.to_lowercase() {
        match base(l) {
            Some(b) => b.chars().for_each(&mut *f),
            None => f(l),
        }
    }
}

/// Appends `s` folded to `out`; a control character (a line break in a cell) becomes a space.
pub fn push_folded(out: &mut String, s: &str) {
    if s.is_ascii() {
        out.extend(s.bytes().map(|b| {
            if b.is_ascii_control() {
                ' '
            } else {
                b.to_ascii_lowercase() as char
            }
        }));
        return;
    }
    for c in s.chars() {
        if c.is_control() {
            out.push(' ');
        } else {
            fold_char(c, &mut |x| out.push(x));
        }
    }
}

/// `s` folded: lowercase, no diacritics, no control characters.
pub fn fold(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    push_folded(&mut o, s);
    o
}

/// `s` folded, and for each character of the result the index of the character of `s` it came
/// from, so a match in the folded text can be shown in the original.
fn fold_mapped(s: &str) -> (String, Vec<u32>) {
    let mut o = String::with_capacity(s.len());
    let mut map = Vec::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        if c.is_control() {
            o.push(' ');
            map.push(i as u32);
        } else {
            fold_char(c, &mut |x| {
                o.push(x);
                map.push(i as u32);
            });
        }
    }
    (o, map)
}

// -- the query ----------------------------------------------------------------------------------

/// What was typed: its words, folded. A line matches when it holds every word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub words: Vec<String>,
    /// The longest word: the one the arenas are scanned for.
    pivot: usize,
}

impl Query {
    pub fn new(text: &str) -> Query {
        let mut words: Vec<String> = fold(text).split_whitespace().map(str::to_string).collect();
        words.sort();
        words.dedup();
        let pivot = (0..words.len())
            .max_by_key(|&i| words[i].chars().count())
            .unwrap_or(0);
        Query { words, pivot }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether the folded `line` holds every word.
    pub fn matches(&self, line: &str) -> bool {
        !self.is_empty() && self.words.iter().all(|w| line.contains(w.as_str()))
    }

    /// The character ranges of `text` that the words match (merged, in order).
    pub fn marks(&self, text: &str) -> Vec<Range<usize>> {
        let (folded, map) = fold_mapped(text);
        let at: Vec<usize> = folded.char_indices().map(|(b, _)| b).collect();
        let char_of = |byte: usize| at.partition_point(|&b| b < byte);
        let mut out: Vec<Range<usize>> = Vec::new();
        for w in &self.words {
            let mut from = 0;
            while let Some(i) = folded[from..].find(w.as_str()) {
                let (a, z) = (from + i, from + i + w.len());
                let (ca, cz) = (char_of(a), char_of(z));
                if let (Some(&oa), Some(&oz)) = (map.get(ca), map.get(cz.saturating_sub(1))) {
                    out.push(oa as usize..oz as usize + 1);
                }
                from = z;
            }
        }
        out.sort_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for r in out {
            match merged.last_mut() {
                Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
                _ => merged.push(r),
            }
        }
        merged
    }
}

// -- what a hit points at -----------------------------------------------------------------------

/// Where in its window a hit is. Counts are as the worksheet and the graph hold them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The folder's name.
    Folder,
    /// The window's name and long name.
    Window,
    /// A sheet's name.
    Sheet(u32),
    ColName(u32, u32),
    ColLong(u32, u32),
    ColUnits(u32, u32),
    ColComment(u32, u32),
    Cell {
        sheet: u32,
        col: u32,
        row: u32,
    },
    /// A line of a note (logical lines, as stored).
    NoteLine(u32),
    /// An axis title of a layer: `y` for the Y axis.
    Axis {
        layer: u32,
        y: bool,
    },
    Legend {
        layer: u32,
    },
    Text {
        layer: u32,
        index: u32,
    },
    Plot {
        layer: u32,
        plot: u32,
    },
}

impl At {
    /// Matches on the window's or folder's own name are shown in the tree; every other hit
    /// counts as content.
    pub fn is_content(self) -> bool {
        !matches!(self, At::Folder | At::Window)
    }

    /// A short tag for the results list.
    pub fn tag(self) -> &'static str {
        match self {
            At::Folder => "FOLDER",
            At::Window => "NAME",
            At::Sheet(_) => "SHEET",
            At::ColName(..) => "COL",
            At::ColLong(..) => "LONG",
            At::ColUnits(..) => "UNIT",
            At::ColComment(..) => "CMT",
            At::Cell { .. } => "CELL",
            At::NoteLine(_) => "NOTE",
            At::Axis { .. } => "AXIS",
            At::Legend { .. } => "LEGEND",
            At::Text { .. } => "TEXT",
            At::Plot { .. } => "PLOT",
        }
    }
}

/// One result: where it is and the text around the match, with the match to emphasise.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The tree row of the window (or folder).
    pub row: usize,
    pub at: At,
    /// A short stretch of the original text, cut around the match.
    pub snippet: String,
    /// Character ranges of `snippet` to emphasise.
    pub marks: Vec<Range<usize>>,
    /// What it is, in words, for the tooltip ("Cell B[12] of Sheet1", "Column long name").
    pub what: String,
    /// The whole matching text (a cell is short; a note line may be long).
    pub text: String,
}

/// The answer to a query.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    /// The first [`MAX_HITS`] hits, windows in tree order, each window's hits together.
    pub hits: Vec<Hit>,
    /// How many hits there are in all.
    pub total: usize,
    /// Per tree row: how many content hits it has (all of them, not only the kept ones).
    pub content: std::collections::HashMap<usize, usize>,
    /// Per tree row: whether the tree shows it (a match, or the folder of one).
    pub keep: Vec<bool>,
    /// Whether cell text was left out of the index.
    pub truncated: bool,
}

impl Results {
    /// The first kept hit of the window at `row`, a content hit first.
    pub fn first_of(&self, row: usize) -> Option<usize> {
        let mut any = None;
        for (i, h) in self.hits.iter().enumerate() {
            if h.row == row {
                if h.at.is_content() {
                    return Some(i);
                }
                any.get_or_insert(i);
            }
        }
        any
    }
}

// -- the index ----------------------------------------------------------------------------------

/// One worksheet column's cells, folded, one line per row (an empty line for an empty cell).
#[derive(Debug)]
struct Block {
    sheet: u32,
    col: u32,
    /// Whether the column shows dates.
    date: bool,
    text: String,
}

/// What one window (or folder) holds.
#[derive(Debug)]
struct Entry {
    /// Tree row.
    row: usize,
    /// Names and texts, folded, one line each; `ats[i]` says what line `i` is.
    small: String,
    ats: Vec<At>,
    blocks: Vec<Block>,
}

#[derive(Debug, Default)]
pub struct Index {
    entries: Vec<Entry>,
    cell_bytes: usize,
    pub cells: usize,
    /// Cells past [`MAX_CELL_BYTES`] are not in the index.
    pub truncated: bool,
}

/// An Origin text as plain characters: escapes (`\g(m)`, `\+(2)`) resolved.
pub fn plain(s: &str) -> String {
    if !s.contains('\\') && !s.contains('%') {
        return s.to_string();
    }
    let st = exodus_plot::Style::new(12.0, FontFamily::Sans, Color::BLACK);
    exodus_plot::parse_rich_text(s, &st)
        .runs
        .iter()
        .map(|r| r.text.as_str())
        .collect()
}

impl Entry {
    fn new(row: usize) -> Entry {
        Entry {
            row,
            small: String::new(),
            ats: Vec::new(),
            blocks: Vec::new(),
        }
    }

    /// Adds a line `text` for `at`, when it says anything.
    fn line(&mut self, at: At, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        push_folded(&mut self.small, text);
        self.small.push('\n');
        self.ats.push(at);
    }

    /// A text of several lines (a note, a text object), one line each.
    fn lines(&mut self, text: &str, at: impl Fn(u32) -> At) {
        for (i, l) in text.lines().enumerate().take(MAX_LINES_PER_TEXT) {
            self.line(at(i as u32), l);
        }
    }
}

/// A cell as the grid shows it, empty for none or missing.
pub fn cell_display(ws: &exodus_model::Worksheet, col: usize, row: usize, date: bool) -> String {
    let Some(c) = ws.columns.get(col) else {
        return String::new();
    };
    let num = |x: f64| {
        if is_missing(x) {
            String::new()
        } else if date && let Some(d) = crate::dates::format(x) {
            d
        } else {
            table::number(x)
        }
    };
    match &c.data {
        ColumnData::Numeric(v) => v.get(row).map_or(String::new(), |&x| num(x)),
        ColumnData::Text(v) => v.get(row).cloned().unwrap_or_default(),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Number(x)) => num(*x),
            Some(Cell::Text(s)) => s.clone(),
            _ => String::new(),
        },
    }
}

fn column_len(c: &exodus_model::Column) -> usize {
    match &c.data {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

/// Folds one column's cells into `out`, one line per row; numbers in the grid's format, with
/// one `format` buffer reused. Stops at `room` bytes (the column is then left out).
fn fold_column(
    out: &mut String,
    c: &exodus_model::Column,
    date: bool,
    room: usize,
) -> Option<usize> {
    let n = column_len(c);
    out.reserve((n * 8).min(room));
    let mut count = 0;
    for r in 0..n {
        match &c.data {
            ColumnData::Numeric(v) => {
                let x = v[r];
                if !is_missing(x) {
                    count += 1;
                    match date.then(|| crate::dates::format(x)).flatten() {
                        Some(d) => push_folded(out, &d),
                        None => out.push_str(&table::number(x)),
                    }
                }
            }
            ColumnData::Text(v) => {
                if !v[r].is_empty() && !v[r].starts_with("cell://") {
                    count += 1;
                    push_folded(out, &v[r]);
                }
            }
            ColumnData::Mixed(v) => match &v[r] {
                Cell::Number(x) if !is_missing(*x) => {
                    count += 1;
                    match date.then(|| crate::dates::format(*x)).flatten() {
                        Some(d) => push_folded(out, &d),
                        None => out.push_str(&table::number(*x)),
                    }
                }
                Cell::Text(s) if !s.is_empty() && !s.starts_with("cell://") => {
                    count += 1;
                    push_folded(out, s);
                }
                _ => {}
            },
        }
        out.push('\n');
        if out.len() > room {
            return None;
        }
    }
    Some(count)
}

/// A column to fold into the index.
struct Job<'a> {
    entry: usize,
    sheet: u32,
    col: u32,
    date: bool,
    column: &'a exodus_model::Column,
}

fn has_cells(c: &exodus_model::Column) -> bool {
    match &c.data {
        ColumnData::Numeric(v) => v.iter().any(|&x| !is_missing(x)),
        ColumnData::Text(v) => v.iter().any(|t| !t.is_empty()),
        ColumnData::Mixed(v) => v.iter().any(|c| !matches!(c, Cell::Empty)),
    }
}

type DateCols = HashSet<(WindowId, String, String)>;

impl Index {
    /// Indexes `project`, whose tree rows are `rows`. `dates` are the columns shown as dates.
    pub fn build(project: &Project, rows: &[Row], dates: &DateCols) -> Index {
        let mut ix = Index::default();
        let mut jobs: Vec<Job> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            if row.kind == Kind::Folder {
                if i > 0 {
                    let mut e = Entry::new(i);
                    e.line(At::Folder, &row.text);
                    ix.entries.push(e);
                }
                continue;
            }
            let Some(w) = rows::window(project, row) else {
                continue;
            };
            let mut e = Entry::new(i);
            match w {
                Window::Workbook(b) => {
                    e.line(At::Window, &rows::display_name(&b.name, &b.label));
                    for (si, s) in b.sheets.iter().enumerate() {
                        e.line(At::Sheet(si as u32), &s.name);
                        for (ci, c) in s.columns.iter().enumerate() {
                            let (si, ci) = (si as u32, ci as u32);
                            e.line(At::ColName(si, ci), &c.name);
                            e.line(At::ColLong(si, ci), &c.long_name);
                            e.line(At::ColUnits(si, ci), &c.units);
                            e.line(At::ColComment(si, ci), &c.comments);
                            let date = dates.contains(&(b.id, s.name.clone(), c.name.clone()));
                            jobs.push(Job {
                                entry: ix.entries.len(),
                                sheet: si,
                                col: ci,
                                date,
                                column: c,
                            });
                        }
                    }
                }
                Window::Matrix(m) => {
                    e.line(At::Window, &rows::display_name(&m.name, &m.label));
                    for (si, s) in m.sheets.iter().enumerate() {
                        e.line(At::Sheet(si as u32), &s.name);
                    }
                }
                Window::Note(n) => {
                    e.line(At::Window, &n.name);
                    e.lines(&n.text, At::NoteLine);
                }
                Window::Graph(g) => {
                    e.line(At::Window, &rows::display_name(&g.name, &g.label));
                    for (li, l) in g.layers.iter().enumerate() {
                        let li = li as u32;
                        e.line(
                            At::Axis {
                                layer: li,
                                y: false,
                            },
                            &plain(&l.x.title),
                        );
                        e.line(At::Axis { layer: li, y: true }, &plain(&l.y.title));
                        if let Some(t) = &l.legend {
                            e.lines(&plain(&t.text), |_| At::Legend { layer: li });
                        }
                        for (ti, t) in l.texts.iter().enumerate() {
                            e.lines(&plain(&t.text), |_| At::Text {
                                layer: li,
                                index: ti as u32,
                            });
                        }
                        for (pi, p) in l.plots.iter().enumerate() {
                            e.line(
                                At::Plot {
                                    layer: li,
                                    plot: pi as u32,
                                },
                                &p.name,
                            );
                        }
                    }
                }
            }
            ix.entries.push(e);
        }
        ix.fold_columns(jobs);
        ix
    }

    /// Folds the cells of every column, on as many threads as the machine has, and keeps
    /// them (in tree order) while they fit in [`MAX_CELL_BYTES`].
    fn fold_columns(&mut self, jobs: Vec<Job<'_>>) {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let used = AtomicUsize::new(0);
        let done: Mutex<Vec<(usize, String, usize)>> = Mutex::new(Vec::new());
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8));
        std::thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| {
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        let Some(j) = jobs.get(k) else { break };
                        if used.load(Ordering::Relaxed) > MAX_CELL_BYTES {
                            break;
                        }
                        let mut text = String::new();
                        if let Some(n) = fold_column(&mut text, j.column, j.date, MAX_CELL_BYTES)
                            && n > 0
                        {
                            used.fetch_add(text.len(), Ordering::Relaxed);
                            text.shrink_to_fit();
                            if let Ok(mut d) = done.lock() {
                                d.push((k, text, n));
                            }
                        }
                    }
                });
            }
        });
        let mut done = done.into_inner().unwrap_or_default();
        done.sort_by_key(|d| d.0);
        let mut taken = vec![false; jobs.len()];
        for (k, text, n) in done {
            if self.cell_bytes + text.len() > MAX_CELL_BYTES {
                continue;
            }
            taken[k] = true;
            self.cell_bytes += text.len();
            self.cells += n;
            let j = &jobs[k];
            self.entries[j.entry].blocks.push(Block {
                sheet: j.sheet,
                col: j.col,
                date: j.date,
                text,
            });
        }
        // A column that has cells and is not in the index: left out, say so.
        self.truncated = jobs
            .iter()
            .enumerate()
            .any(|(k, j)| !taken[k] && column_len(j.column) > 0 && has_cells(j.column));
    }

    /// Bytes of folded text held.
    pub fn bytes(&self) -> usize {
        self.cell_bytes
            + self
                .entries
                .iter()
                .map(|e| e.small.len() + e.ats.len() * std::mem::size_of::<At>())
                .sum::<usize>()
    }

    /// The matches of `q` in tree order, the first [`MAX_HITS`] with their text.
    pub fn search(&self, project: &Project, rows: &[Row], q: &Query) -> Results {
        let mut res = Results {
            keep: vec![false; rows.len()],
            truncated: self.truncated,
            ..Results::default()
        };
        if q.is_empty() {
            return res;
        }
        let mut kept: Vec<(usize, At, bool)> = Vec::new();
        let mut found: Vec<(At, bool)> = Vec::new();
        for e in &self.entries {
            found.clear();
            scan(&e.small, q, |line| found.push((e.ats[line], false)));
            for b in &e.blocks {
                scan(&b.text, q, |row| {
                    found.push((
                        At::Cell {
                            sheet: b.sheet,
                            col: b.col,
                            row: row as u32,
                        },
                        b.date,
                    ));
                });
            }
            if found.is_empty() {
                continue;
            }
            res.keep[e.row] = true;
            let content = found.iter().filter(|(a, _)| a.is_content()).count();
            if content > 0 {
                res.content.insert(e.row, content);
            }
            res.total += found.len();
            for &(a, date) in &found {
                if kept.len() < MAX_HITS {
                    kept.push((e.row, a, date));
                }
            }
        }
        // The folders of every match show too, open.
        let mut stack: Vec<usize> = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            while stack.last().is_some_and(|&f| rows[f].depth >= r.depth) {
                stack.pop();
            }
            if res.keep[i] {
                for &f in &stack {
                    res.keep[f] = true;
                }
            }
            if r.kind == Kind::Folder {
                stack.push(i);
            }
        }
        res.hits = kept
            .into_iter()
            .filter_map(|(row, at, date)| hit(project, rows, q, row, at, date))
            .collect();
        res
    }
}

/// Calls `f` with the number of each line of the folded `text` that holds every word of `q`.
fn scan(text: &str, q: &Query, mut f: impl FnMut(usize)) {
    let pivot = q.words[q.pivot].as_str();
    let bytes = text.as_bytes();
    // Lines before `counted`, so a hit's line number costs the lines since the last hit.
    let (mut counted, mut line_no) = (0usize, 0usize);
    let mut from = 0;
    while let Some(i) = text[from..].find(pivot) {
        let at = from + i;
        let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
        let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        if start >= counted {
            line_no += bytes[counted..start]
                .iter()
                .filter(|&&b| b == b'\n')
                .count();
            counted = start;
        }
        let line = &text[start..end];
        if q.words
            .iter()
            .enumerate()
            .all(|(k, w)| k == q.pivot || line.contains(w.as_str()))
        {
            f(line_no);
        }
        from = end + 1;
        if from >= text.len() {
            break;
        }
    }
}

/// The text a hit points at, from the project. Empty for something that no longer exists.
pub fn text_of(project: &Project, rows: &[Row], row: usize, at: At, date: bool) -> Option<String> {
    let r = rows.get(row)?;
    if at == At::Folder {
        return Some(r.text.clone());
    }
    let w = rows::window(project, r)?;
    Some(match (w, at) {
        (Window::Workbook(b), At::Window) => rows::display_name(&b.name, &b.label),
        (Window::Matrix(m), At::Window) => rows::display_name(&m.name, &m.label),
        (Window::Graph(g), At::Window) => rows::display_name(&g.name, &g.label),
        (Window::Note(n), At::Window) => n.name.clone(),
        (Window::Workbook(b), At::Sheet(s)) => b.sheets.get(s as usize)?.name.clone(),
        (Window::Matrix(m), At::Sheet(s)) => m.sheets.get(s as usize)?.name.clone(),
        (Window::Workbook(b), At::ColName(s, c)) => column(b, s, c)?.name.clone(),
        (Window::Workbook(b), At::ColLong(s, c)) => column(b, s, c)?.long_name.clone(),
        (Window::Workbook(b), At::ColUnits(s, c)) => column(b, s, c)?.units.clone(),
        (Window::Workbook(b), At::ColComment(s, c)) => column(b, s, c)?.comments.clone(),
        (Window::Workbook(b), At::Cell { sheet, col, row }) => cell_display(
            b.sheets.get(sheet as usize)?,
            col as usize,
            row as usize,
            date,
        ),
        (Window::Note(n), At::NoteLine(i)) => n.text.lines().nth(i as usize)?.to_string(),
        (Window::Graph(g), At::Axis { layer, y }) => {
            let l = g.layers.get(layer as usize)?;
            plain(if y { &l.y.title } else { &l.x.title })
        }
        (Window::Graph(g), At::Legend { layer }) => {
            plain(&g.layers.get(layer as usize)?.legend.as_ref()?.text)
        }
        (Window::Graph(g), At::Text { layer, index }) => plain(
            &g.layers
                .get(layer as usize)?
                .texts
                .get(index as usize)?
                .text,
        ),
        (Window::Graph(g), At::Plot { layer, plot }) => g
            .layers
            .get(layer as usize)?
            .plots
            .get(plot as usize)?
            .name
            .clone(),
        _ => return None,
    })
}

fn column(b: &exodus_model::Workbook, s: u32, c: u32) -> Option<&exodus_model::Column> {
    b.sheets.get(s as usize)?.columns.get(c as usize)
}

/// A hit with its text. For a text of several lines (a legend, a text object) the line that
/// matches is the snippet.
fn hit(project: &Project, rows: &[Row], q: &Query, row: usize, at: At, date: bool) -> Option<Hit> {
    let text = text_of(project, rows, row, at, date)?;
    // A text of several lines: the line that matches.
    let line = text
        .lines()
        .find(|l| q.matches(&fold(l)))
        .unwrap_or(&text)
        .to_string();
    let what = describe(project, rows, row, at, &line);
    let (snippet, marks) = snippet(q, &line);
    Some(Hit {
        row,
        at,
        snippet,
        marks,
        what,
        text: line,
    })
}

/// In words: "Cell B[12] of Sheet1", "Column long name".
fn describe(project: &Project, rows: &[Row], row: usize, at: At, _line: &str) -> String {
    let w = rows.get(row).and_then(|r| rows::window(project, r));
    let sheet_name = |s: u32| {
        match w {
            Some(Window::Workbook(b)) => b.sheets.get(s as usize).map(|x| x.name.clone()),
            _ => None,
        }
        .unwrap_or_default()
    };
    let col_name = |s: u32, c: u32| {
        match w {
            Some(Window::Workbook(b)) => column(b, s, c).map(|x| x.name.clone()),
            _ => None,
        }
        .unwrap_or_default()
    };
    match at {
        At::Folder => "Folder name".into(),
        At::Window => "Window name and long name".into(),
        At::Sheet(_) => "Sheet name".into(),
        At::ColName(s, c) => format!("Column name of {} in {}", col_name(s, c), sheet_name(s)),
        At::ColLong(s, c) => format!(
            "Long name of column {} in {}",
            col_name(s, c),
            sheet_name(s)
        ),
        At::ColUnits(s, c) => format!("Units of column {} in {}", col_name(s, c), sheet_name(s)),
        At::ColComment(s, c) => {
            format!("Comments of column {} in {}", col_name(s, c), sheet_name(s))
        }
        At::Cell { sheet, col, row } => match w {
            Some(Window::Workbook(b)) => match b.sheets.get(sheet as usize) {
                Some(ws) => format!(
                    "Cell {} of {}",
                    sheetedit::cell_name(ws, row as usize, col as usize),
                    ws.name
                ),
                None => "Cell".into(),
            },
            _ => "Cell".into(),
        },
        At::NoteLine(i) => format!("Note, line {}", i + 1),
        At::Axis { layer, y } => format!(
            "{} axis title, layer {}",
            if y { "Y" } else { "X" },
            layer + 1
        ),
        At::Legend { layer } => format!("Legend, layer {}", layer + 1),
        At::Text { layer, .. } => format!("Text on the graph, layer {}", layer + 1),
        At::Plot { layer, .. } => format!("Plot name, layer {}", layer + 1),
    }
}

/// A short stretch of `text` around the first match, and the match's marks in it.
fn snippet(q: &Query, text: &str) -> (String, Vec<Range<usize>>) {
    let text = text.trim();
    let chars: Vec<char> = text.chars().collect();
    let marks = q.marks(text);
    if chars.len() <= SNIPPET_CHARS {
        return (text.to_string(), marks);
    }
    let first = marks.first().map_or(0, |m| m.start);
    let from = first.saturating_sub(14).min(chars.len() - SNIPPET_CHARS);
    let to = from + SNIPPET_CHARS;
    let mut s = String::new();
    let lead = from > 0;
    if lead {
        s.push('\u{2026}');
    }
    s.extend(&chars[from..to]);
    if to < chars.len() {
        s.push('\u{2026}');
    }
    let shift = usize::from(lead);
    let marks = marks
        .into_iter()
        .filter(|m| m.end > from && m.start < to)
        .map(|m| m.start.max(from) - from + shift..m.end.min(to) - from + shift)
        .collect();
    (s, marks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{
        Axis, Column, Designation, Folder, Graph, Layer, Note, Plot, TextLabel, Workbook, Worksheet,
    };

    fn col(name: &str, long: &str, units: &str, v: &[f64]) -> Column {
        Column {
            name: name.into(),
            long_name: long.into(),
            units: units.into(),
            designation: Designation::Y,
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        }
    }

    fn project() -> Project {
        let mut raw = Folder {
            name: "Rohdaten".into(),
            ..Folder::default()
        };
        raw.windows.push(Window::Workbook(Workbook {
            name: "Book1".into(),
            label: "Messung \u{c4}nderung".into(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    col("A", "Time", "s", &[0.5, 1.25, 12.5]),
                    Column {
                        name: "B".into(),
                        long_name: "Gr\u{f6}\u{df}e".into(),
                        comments: "from the cold run".into(),
                        data: ColumnData::Text(vec!["alpha".into(), "Beta gamma".into()]),
                        ..Column::default()
                    },
                ],
            }],
            ..Workbook::default()
        }));
        let mut g = Graph {
            name: "Graph1".into(),
            label: "Decay".into(),
            ..Graph::default()
        };
        let mut layer = Layer::default();
        layer.x = Axis {
            title: "Time (\\g(m)s)".into(),
            ..layer.x.clone()
        };
        layer.texts.push(TextLabel {
            text: "Fit: tau = 3 ms".into(),
            ..TextLabel::default()
        });
        layer.plots.push(Plot {
            name: "Book1_B".into(),
            ..Plot::default()
        });
        g.layers.push(layer);
        let mut fig = Folder {
            name: "Figures".into(),
            ..Folder::default()
        };
        fig.windows.push(Window::Graph(g));
        fig.windows.push(Window::Note(Note {
            name: "Readme".into(),
            text: "First line\nSecond line mentions Uber alles\n".into(),
            ..Note::default()
        }));
        Project {
            root: Folder {
                folders: vec![raw, fig],
                ..Folder::default()
            },
            ..Project::default()
        }
    }

    fn run(p: &Project, q: &str) -> Results {
        let mut p = p.clone();
        p.assign_window_ids();
        let rows = rows::flatten(&p);
        let ix = Index::build(&p, &rows, &HashSet::new());
        ix.search(&p, &rows, &Query::new(q))
    }

    #[test]
    fn folding_drops_case_marks_and_sharp_s() {
        assert_eq!(fold("\u{dc}ber Gr\u{f6}\u{df}e"), "uber grosse");
        assert_eq!(fold("Cr\u{e8}me Br\u{fb}l\u{e9}e"), "creme brulee");
        assert_eq!(fold("e\u{301}"), "e");
        assert_eq!(fold("a\tb\nc"), "a b c");
        assert_eq!(fold("\u{3bc}m"), "\u{3bc}m");
    }

    #[test]
    fn a_query_is_its_folded_words_and_a_line_needs_all_of_them() {
        let q = Query::new("  UBER   alles ");
        assert_eq!(q.words, ["alles", "uber"]);
        assert!(q.matches(&fold("Second line mentions \u{dc}ber alles")));
        assert!(!q.matches(&fold("only \u{fc}ber")));
        assert!(Query::new("   ").is_empty());
        // A substring counts: "lin" is inside "line".
        assert!(Query::new("lin").matches("a line"));
    }

    #[test]
    fn marks_are_in_the_original_text() {
        let q = Query::new("uber");
        assert_eq!(q.marks("Das \u{dc}ber-Ding"), vec![4..8]);
        let q = Query::new("grosse e");
        // "Gr\u{f6}\u{df}e": ss from one character; "e" also inside it, merged.
        assert_eq!(q.marks("Gr\u{f6}\u{df}e"), vec![0..5]);
        assert!(Query::new("zzz").marks("abc").is_empty());
    }

    #[test]
    fn the_index_finds_every_kind_of_place() {
        let p = project();
        // A folder name.
        let r = run(&p, "rohdat");
        assert_eq!((r.total, r.hits[0].at), (1, At::Folder));
        // Without diacritics, from a window's long name.
        let r = run(&p, "anderung");
        assert_eq!(r.hits[0].at, At::Window);
        assert!(r.content.is_empty());
        // A column's long name with a sharp s.
        let r = run(&p, "grosse");
        assert_eq!(r.hits[0].at, At::ColLong(0, 1));
        // A number as displayed.
        let r = run(&p, "12.5");
        assert_eq!(
            r.hits[0].at,
            At::Cell {
                sheet: 0,
                col: 0,
                row: 2
            }
        );
        assert_eq!(r.hits[0].what, "Cell A[3] of Sheet1");
        // Text cells, case and words.
        let r = run(&p, "GAMMA beta");
        assert_eq!(
            r.hits[0].at,
            At::Cell {
                sheet: 0,
                col: 1,
                row: 1
            }
        );
        // An axis title with an escape: the mu is a letter of the text.
        let r = run(&p, "time");
        assert!(
            r.hits
                .iter()
                .any(|h| matches!(h.at, At::Axis { y: false, .. }))
        );
        assert!(r.hits.iter().any(|h| matches!(h.at, At::ColLong(0, 0))));
        // A text on the graph, a plot name, a note line.
        assert!(matches!(run(&p, "tau").hits[0].at, At::Text { .. }));
        assert!(matches!(run(&p, "book1_b").hits[0].at, At::Plot { .. }));
        let r = run(&p, "uber");
        assert_eq!(r.hits[0].at, At::NoteLine(1));
        assert_eq!(r.hits[0].snippet, "Second line mentions Uber alles");
        assert_eq!(r.hits[0].marks, vec![21..25]);
    }

    #[test]
    fn the_tree_keeps_matches_and_their_folders() {
        let p = project();
        let r = run(&p, "tau");
        let mut q = p.clone();
        q.assign_window_ids();
        let rows = rows::flatten(&q);
        let shown: Vec<&str> = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| *i > 0 && r.keep[*i])
            .map(|(_, r)| r.text.as_str())
            .collect();
        assert_eq!(shown, ["Figures", "Graph1  Decay"]);
        assert_eq!(r.content.values().copied().sum::<usize>(), 1);
    }

    #[test]
    fn no_match_and_an_empty_query_find_nothing() {
        let p = project();
        assert_eq!(run(&p, "zzzz").total, 0);
        assert_eq!(run(&p, "").total, 0);
    }

    #[test]
    fn results_are_capped_and_the_count_goes_on() {
        let mut p = project();
        let n = MAX_HITS + 40;
        if let Window::Workbook(b) = &mut p.root.folders[0].windows[0] {
            b.sheets[0].columns[0].data = ColumnData::Numeric(vec![7.0; n]);
        }
        let r = run(&p, "7");
        assert_eq!(r.hits.len(), MAX_HITS);
        assert!(r.total >= n);
        // Row numbers survive the scan between hits.
        assert!(
            matches!(r.hits[MAX_HITS - 1].at, At::Cell { row, .. } if row as usize == MAX_HITS - 1)
        );
    }

    #[test]
    fn the_line_of_a_hit_is_found_by_its_position() {
        let mut p = project();
        if let Window::Workbook(b) = &mut p.root.folders[0].windows[0] {
            let mut v = vec![0.0; 1000];
            v[640] = 31337.0;
            b.sheets[0].columns[0].data = ColumnData::Numeric(v);
        }
        let r = run(&p, "31337");
        assert_eq!(r.total, 1);
        assert!(matches!(
            r.hits[0].at,
            At::Cell {
                row: 640,
                col: 0,
                ..
            }
        ));
        assert_eq!(r.hits[0].text, "31337");
    }

    #[test]
    fn index_lines_agree_with_the_texts_they_point_at() {
        let mut p = project();
        p.assign_window_ids();
        let rows = rows::flatten(&p);
        let ix = Index::build(&p, &rows, &HashSet::new());
        for e in &ix.entries {
            let lines: Vec<&str> = e.small.lines().collect();
            assert_eq!(lines.len(), e.ats.len());
            for (l, &at) in lines.iter().zip(&e.ats) {
                let t = text_of(&p, &rows, e.row, at, false).unwrap();
                let first = t.lines().find(|x| !x.trim().is_empty()).unwrap_or("");
                // A text of several lines has one index line each.
                let want = fold(first);
                if t.lines().count() <= 1 {
                    assert_eq!(*l, want, "{at:?}");
                }
            }
        }
    }

    #[test]
    fn a_long_text_is_cut_around_the_match() {
        let long = format!("{} needle {}", "x".repeat(100), "y".repeat(100));
        let q = Query::new("needle");
        let (s, marks) = snippet(&q, &long);
        assert!(s.chars().count() <= SNIPPET_CHARS + 2);
        let m = &marks[0];
        let found: String = s.chars().skip(m.start).take(m.len()).collect();
        assert_eq!(found, "needle");
        assert!(s.starts_with('\u{2026}') && s.ends_with('\u{2026}'));
    }
}
