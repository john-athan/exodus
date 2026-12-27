//! Find and replace in the focused sheet, and Go to Row: a small bar over the top right of the
//! work area, not a dialog. Matching ignores case and looks at a cell's full precision text and
//! at what the grid shows. A replacement is typed text like any other: a numeric column takes
//! only what reads as a number. Everything replaced is one undo step.

use crate::gridsel::GridSel;
use crate::layout;
use crate::paint::Painter;
use crate::sheetedit::{self, Kind, Value, Verdict};
use crate::sheetlive;
use crate::textedit::{self, Outcome, TextEdit};
use crate::view::Viewer;
use exodus_model::{Cell, ColumnData, Worksheet, is_missing};
use exodus_scene::{HAlign, Point, Rect};

const WIDTH: f64 = 380.0;
const LINE: f64 = 36.0;
const PAD: f64 = 8.0;
const FIELD_W: f64 = 210.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Find,
    Row,
}

#[derive(Clone, Debug)]
pub struct Bar {
    pub mode: Mode,
    /// What to find (or the row number), and what to put there.
    pub fields: [TextEdit; 2],
    /// The field with the keyboard; `None` after a click elsewhere.
    pub focus: Option<usize>,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Previous,
    Next,
    Replace,
    All,
    Go,
    Close,
}

impl Button {
    fn label(self) -> &'static str {
        match self {
            Button::Previous => "\u{2039}",
            Button::Next => "\u{203a}",
            Button::Replace => "Replace",
            Button::All => "All",
            Button::Go => "Go",
            Button::Close => "\u{00d7}",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Button::Previous => "Previous match (Shift-Return)",
            Button::Next => "Next match (Return)",
            Button::Replace => "Replace in this cell and go to the next match",
            Button::All => "Replace in every cell of the sheet, one undo step",
            Button::Go => "Go to the row (Return)",
            Button::Close => "Close (Esc)",
        }
    }

    fn width(self) -> f64 {
        match self {
            Button::Replace => 72.0,
            Button::All | Button::Go => 40.0,
            _ => 30.0,
        }
    }
}

struct Geometry {
    bar: Rect,
    fields: Vec<Rect>,
    buttons: Vec<(Button, Rect)>,
}

/// A cell's two texts: what is stored in full, and what the grid shows.
fn texts(d: &ColumnData, r: usize) -> Option<String> {
    let number = |x: f64| (!is_missing(x)).then(|| crate::table::exact(x));
    match d {
        ColumnData::Numeric(v) => v.get(r).and_then(|&x| number(x)),
        ColumnData::Text(v) => v.get(r).filter(|t| !t.is_empty()).cloned(),
        ColumnData::Mixed(v) => match v.get(r)? {
            Cell::Number(x) => number(*x),
            Cell::Text(t) => Some(t.clone()),
            Cell::Empty => None,
        },
    }
}

fn value_at(d: &ColumnData, r: usize) -> Value {
    let number = |x: f64| {
        if is_missing(x) {
            Value::Missing
        } else {
            Value::Number(x)
        }
    };
    match d {
        ColumnData::Numeric(v) => v.get(r).map_or(Value::Missing, |&x| number(x)),
        ColumnData::Text(v) => v.get(r).map_or(Value::Missing, |t| Value::Text(t.clone())),
        ColumnData::Mixed(v) => match v.get(r) {
            Some(Cell::Number(x)) => number(*x),
            Some(Cell::Text(t)) => Value::Text(t.clone()),
            _ => Value::Missing,
        },
    }
}

/// `text` with every match of `find` (ignoring case) replaced by `with`; `None` without one.
pub fn replaced(text: &str, find: &str, with: &str) -> Option<String> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let t: Vec<char> = text.chars().collect();
    let f: Vec<char> = find.chars().map(lower).collect();
    if f.is_empty() {
        return None;
    }
    let mut out = String::new();
    let (mut i, mut any) = (0, false);
    while i < t.len() {
        if i + f.len() <= t.len()
            && t[i..i + f.len()]
                .iter()
                .map(|&c| lower(c))
                .eq(f.iter().copied())
        {
            out.push_str(with);
            i += f.len();
            any = true;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    any.then_some(out)
}

/// The next cell holding `find` after `from` (before it with `back`), row by row, wrapping.
/// `shown` is what the grid writes in a cell.
pub fn next_match(
    ws: &Worksheet,
    find: &str,
    from: (usize, usize),
    back: bool,
    shown: &dyn Fn(usize, usize) -> String,
) -> Option<(usize, usize)> {
    let (rows, cols) = (sheetedit::rows(ws), ws.columns.len());
    let n = rows.checked_mul(cols)?;
    if n == 0 || find.is_empty() {
        return None;
    }
    let find = find.to_lowercase();
    let start = from.0.min(rows - 1) * cols + from.1.min(cols - 1);
    (1..=n)
        .map(|k| {
            if back {
                (start + n - k) % n
            } else {
                (start + k) % n
            }
        })
        .map(|i| (i / cols, i % cols))
        .find(|&(r, c)| {
            texts(&ws.columns[c].data, r).is_some_and(|t| {
                t.to_lowercase().contains(&find) || shown(r, c).to_lowercase().contains(&find)
            })
        })
}

/// What Replace would store in one cell. A number is replaced only whole: when what is
/// searched is the number as the grid shows it or in full, never a run of its digits, which
/// would change digits nobody sees. A text is replaced where it matches.
pub fn replacement(
    ws: &Worksheet,
    (r, c): (usize, usize),
    find: &str,
    with: &str,
    shown: &str,
) -> Result<Option<Value>, String> {
    let col = &ws.columns[c];
    let new = match value_at(&col.data, r) {
        Value::Missing => return Ok(None),
        Value::Text(t) => match replaced(&t, find, with) {
            Some(new) => new,
            None => return Ok(None),
        },
        Value::Number(x) => {
            let same = shown.replace('\u{2212}', "-") == find
                || find.trim().parse::<f64>().is_ok_and(|f| f == x);
            if !same {
                return Ok(None);
            }
            with.to_string()
        }
    };
    // A text cell of a Text & Numeric column stays text whatever it reads as.
    let kind = sheetedit::kind(&col.data);
    match sheetedit::decide(kind, &col.name, &new) {
        Verdict::Store(v) => Ok(Some(v)),
        Verdict::Confirm { .. } if kind == Kind::Numeric => Err(format!(
            "{} holds numbers and \"{new}\" is not one",
            col.name
        )),
        Verdict::Confirm { value, .. } => Ok(Some(value)),
        Verdict::Refuse(why) => Err(why.replace(" Esc cancels.", "")),
    }
}

impl Viewer {
    pub(crate) fn open_find(&mut self, mode: Mode) {
        if self.focused_sheet().is_none() {
            return;
        }
        if self.cell_edit.is_some() {
            self.commit_or_drop();
        }
        self.search.focused = false;
        let keep = self
            .tools
            .find
            .as_ref()
            .filter(|b| b.mode == mode)
            .map(|b| [b.fields[0].text.clone(), b.fields[1].text.clone()])
            .unwrap_or_default();
        self.tools.find = Some(Bar {
            mode,
            fields: [TextEdit::new(&keep[0]), TextEdit::new(&keep[1])],
            focus: Some(0),
            note: String::new(),
        });
    }

    fn find_geometry(&mut self) -> Option<Geometry> {
        self.focused_sheet()?;
        let center = self.chrome().center;
        let bar = self.tools.find.as_ref()?;
        let lines = if bar.mode == Mode::Find { 2.0 } else { 1.0 };
        let note = if bar.note.is_empty() { 0.0 } else { 20.0 };
        let r = Rect {
            x: (center.x + center.width - WIDTH - 16.0).max(center.x),
            y: center.y + 44.0,
            width: WIDTH,
            height: lines * LINE + PAD + note,
        };
        let field = |k: f64| Rect {
            x: r.x + PAD,
            y: r.y + PAD + k * LINE,
            width: FIELD_W,
            height: 28.0,
        };
        let mut buttons = Vec::new();
        let mut row = |k: f64, list: &[Button]| {
            let mut x = r.x + PAD + FIELD_W + PAD;
            for &b in list {
                buttons.push((
                    b,
                    Rect {
                        x,
                        width: b.width(),
                        ..field(k)
                    },
                ));
                x += b.width() + 4.0;
            }
        };
        let fields = match bar.mode {
            Mode::Find => {
                row(0.0, &[Button::Previous, Button::Next, Button::Close]);
                row(1.0, &[Button::Replace, Button::All]);
                vec![field(0.0), field(1.0)]
            }
            Mode::Row => {
                row(0.0, &[Button::Go, Button::Close]);
                vec![field(0.0)]
            }
        };
        Some(Geometry {
            bar: r,
            fields,
            buttons,
        })
    }

    /// The field with the keyboard and its box, for typing and input methods.
    pub(crate) fn find_field_box(&mut self) -> Option<Rect> {
        let k = self.tools.find.as_ref()?.focus?;
        self.find_geometry()?.fields.get(k).copied()
    }

    pub(crate) fn find_field(&self) -> Option<&TextEdit> {
        let b = self.tools.find.as_ref()?;
        b.focus.map(|k| &b.fields[k])
    }

    pub(crate) fn find_field_mut(&mut self) -> Option<&mut TextEdit> {
        let b = self.tools.find.as_mut()?;
        b.focus.map(|k| &mut b.fields[k])
    }

    fn find_note(&mut self, note: impl Into<String>) {
        if let Some(b) = self.tools.find.as_mut() {
            b.note = note.into();
        }
    }

    /// Selects the next match and scrolls to it.
    fn find_next(&mut self, back: bool) {
        let Some((book_row, sheet)) = self.focused_sheet() else {
            return;
        };
        let Some(find) = self.tools.find.as_ref().map(|b| b.fields[0].text.clone()) else {
            return;
        };
        let from = self
            .cells_sel()
            .filter(|s| (s.0, s.1) == (book_row, sheet))
            .map(|s| (s.2.cursor.row, s.2.cursor.col));
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        // Without a cursor the search starts before the first cell (after the last going back).
        let end = (
            sheetedit::rows(ws).saturating_sub(1),
            ws.columns.len().saturating_sub(1),
        );
        let from = from.unwrap_or(if back { (0, 0) } else { end });
        let Some(win) = self.window(book_row) else {
            return;
        };
        let shown = |r: usize, c: usize| self.shown_cell(book_row, win, sheet, c, r).0;
        match next_match(ws, &find, from, back, &shown) {
            Some((r, c)) => {
                self.select_cells(book_row, sheet, GridSel::cell(r, c));
                self.reveal_cursor();
                self.find_note("");
            }
            None => self.find_note(if find.is_empty() {
                ""
            } else {
                "Not found in this sheet"
            }),
        }
    }

    /// Replaces in the cell under the cursor (`all` false) or in every cell of the sheet.
    fn find_replace(&mut self, all: bool) {
        let Some((book_row, sheet)) = self.focused_sheet() else {
            return;
        };
        let Some(bar) = self.tools.find.as_ref() else {
            return;
        };
        let (find, with) = (bar.fields[0].text.clone(), bar.fields[1].text.clone());
        let cursor = self
            .cells_sel()
            .filter(|s| (s.0, s.1) == (book_row, sheet))
            .map(|s| (s.2.cursor.row, s.2.cursor.col));
        let id = self.window_id(book_row);
        if self.computed.in_sheet(id, sheet) {
            self.find_note("This sheet holds computed cells: nothing replaced");
            return;
        }
        let (Some(ws), Some(win)) = (self.worksheet(book_row, sheet), self.window(book_row)) else {
            return;
        };
        let columns: Vec<usize> = match cursor {
            Some((_, c)) if !all => vec![c],
            _ if all => (0..ws.columns.len()).collect(),
            _ => Vec::new(),
        };
        let mut ops = Vec::new();
        let (mut done, mut kept, mut why) = (0usize, 0usize, String::new());
        let mut computed = Vec::new();
        for c in columns {
            let rows = match cursor {
                Some((r, _)) if !all => r..(r + 1).min(sheetedit::len(&ws.columns[c].data)),
                _ => 0..sheetedit::len(&ws.columns[c].data),
            };
            if sheetlive::is_live(ws, c) {
                let hit = rows.clone().any(|r| {
                    let shown = self.shown_cell(book_row, win, sheet, c, r).0;
                    !matches!(replacement(ws, (r, c), &find, &with, &shown), Ok(None))
                });
                if hit {
                    computed.push(c);
                }
                continue;
            }
            let mut new: Vec<(usize, Value)> = Vec::new();
            for r in rows {
                let shown = self.shown_cell(book_row, win, sheet, c, r).0;
                match replacement(ws, (r, c), &find, &with, &shown) {
                    Ok(Some(v)) => new.push((r, v)),
                    Ok(None) => {}
                    Err(e) => {
                        kept += 1;
                        why = e;
                    }
                }
            }
            let (Some(&(first, _)), Some(&(last, _))) = (new.first(), new.last()) else {
                continue;
            };
            done += new.len();
            // One write per column: the cells between two matches keep their value.
            let mut values: Vec<Value> = (first..=last)
                .map(|r| value_at(&ws.columns[c].data, r))
                .collect();
            for (r, v) in new {
                values[r - first] = v;
            }
            match sheetedit::set_cells(ws, c, first, &values, false) {
                Ok(o) => ops.extend(o),
                Err(e) => {
                    self.find_note(e);
                    return;
                }
            }
        }
        let computed = sheetlive::computed_note(ws, &computed);
        if done > 0 {
            let label = format!("Replace \"{find}\" with \"{with}\"");
            if !self.run_sheet(book_row, sheet, ops, &label) {
                return;
            }
        }
        let cells = |n: usize| if n == 1 { "cell" } else { "cells" };
        let mut note = format!("{done} {} replaced", cells(done));
        if kept > 0 {
            note = format!("{note}, {kept} {} kept: {why}", cells(kept));
        }
        if let Some(why) = &computed {
            note = format!("{note}; {why}");
        }
        if !all {
            self.find_next(false);
        }
        if all || kept > 0 || computed.is_some() {
            self.find_note(note);
        }
    }

    /// Selects the row of the typed number and scrolls to it.
    fn go_to_row(&mut self) {
        let Some((book_row, sheet)) = self.focused_sheet() else {
            return;
        };
        let Some(text) = self.tools.find.as_ref().map(|b| b.fields[0].text.clone()) else {
            return;
        };
        let Some(n) = self.worksheet(book_row, sheet).map(sheetedit::rows) else {
            return;
        };
        let col = self
            .cells_sel()
            .filter(|s| (s.0, s.1) == (book_row, sheet))
            .map_or(0, |s| s.2.cursor.col);
        match text.trim().parse::<usize>() {
            Ok(r) if r >= 1 && r <= n => {
                self.select_cells(book_row, sheet, GridSel::cell(r - 1, col));
                self.reveal_cursor();
                self.tools.find = None;
            }
            _ => self.find_note(format!("Type a row number from 1 to {n}")),
        }
    }

    fn find_button(&mut self, b: Button) {
        match b {
            Button::Previous => self.find_next(true),
            Button::Next => self.find_next(false),
            Button::Replace => self.find_replace(false),
            Button::All => self.find_replace(true),
            Button::Go => self.go_to_row(),
            Button::Close => self.tools.find = None,
        }
    }

    pub(crate) fn find_key(
        &mut self,
        text: &str,
        key: u16,
        mods: crate::platform::Modifiers,
    ) -> bool {
        let Some(bar) = self.tools.find.as_mut() else {
            return false;
        };
        let Some(k) = bar.focus else {
            return false;
        };
        let mode = bar.mode;
        match key {
            textedit::KEY_ESC => self.tools.find = None,
            textedit::KEY_RETURN | textedit::KEY_ENTER => match (mode, k) {
                (Mode::Row, _) => self.go_to_row(),
                (Mode::Find, 0) => self.find_next(mods.shift),
                (Mode::Find, _) => self.find_replace(false),
            },
            _ => match bar.fields[k].key(text, key, mods.shift, mods.cmd) {
                Outcome::Ignored => return false,
                Outcome::Next { .. } if mode == Mode::Find => bar.focus = Some(1 - k),
                Outcome::Cancel => self.tools.find = None,
                _ => bar.note.clear(),
            },
        }
        true
    }

    /// A press on the bar. A press elsewhere takes the keyboard from it.
    pub(crate) fn find_press(&mut self, pos: Point) -> bool {
        let Some(g) = self.find_geometry() else {
            return false;
        };
        if !layout::contains(g.bar, pos) {
            if let Some(b) = self.tools.find.as_mut() {
                b.focus = None;
            }
            return false;
        }
        if let Some(&(b, _)) = g.buttons.iter().find(|(_, r)| layout::contains(*r, pos)) {
            // After replacing, Cmd-Z is about the sheet, not the field.
            if matches!(b, Button::Replace | Button::All)
                && let Some(bar) = self.tools.find.as_mut()
            {
                bar.focus = None;
            }
            self.find_button(b);
        } else if let Some(k) = g.fields.iter().position(|r| layout::contains(*r, pos))
            && let Some(b) = self.tools.find.as_mut()
        {
            if b.focus != Some(k) {
                b.focus = Some(k);
                let t = b.fields[k].text.clone();
                b.fields[k] = TextEdit::new(&t);
            }
            self.search.focused = false;
        }
        true
    }

    pub(crate) fn find_tooltip(&mut self, pos: Point) -> Option<String> {
        let g = self.find_geometry()?;
        if let Some((b, _)) = g.buttons.iter().find(|(_, r)| layout::contains(*r, pos)) {
            return Some(b.tip().to_string());
        }
        let k = g.fields.iter().position(|r| layout::contains(*r, pos))?;
        let row = self.tools.find.as_ref()?.mode == Mode::Row;
        Some(
            match (row, k) {
                (true, _) => "Row number",
                (false, 0) => "Text or number to find in this sheet",
                (false, _) => "Replace with",
            }
            .to_string(),
        )
    }

    pub(crate) fn paint_find(&mut self, p: &mut Painter<'_>) {
        let (Some(g), Some(bar)) = (self.find_geometry(), self.tools.find.clone()) else {
            return;
        };
        let th = p.th;
        p.round(g.bar, 10.0, Some(th.panel), Some(th.line));
        let hints = match bar.mode {
            Mode::Find => ["Find", "Replace with"],
            Mode::Row => ["Row number", ""],
        };
        for (k, &r) in g.fields.iter().enumerate() {
            let e = &bar.fields[k];
            if bar.focus == Some(k) {
                self.edit_box(p, r, e, false);
            } else {
                p.round(r, 6.0, None, Some(th.line));
                p.clip(r);
                p.text(
                    r.x + 9.0,
                    r.y + r.height / 2.0,
                    &e.text,
                    13.0,
                    false,
                    th.text,
                    HAlign::Left,
                );
                p.unclip();
            }
            if e.text.is_empty() && e.marked.is_none() {
                p.text(
                    r.x + 14.0,
                    r.y + r.height / 2.0,
                    hints[k],
                    13.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
            }
        }
        for &(b, r) in &g.buttons {
            p.round(r, 6.0, None, Some(th.line));
            p.text(
                r.x + r.width / 2.0,
                r.y + r.height / 2.0,
                b.label(),
                13.0,
                false,
                th.text,
                HAlign::Center,
            );
        }
        if !bar.note.is_empty() {
            p.clip(g.bar);
            p.text(
                g.bar.x + PAD,
                g.bar.y + g.bar.height - 12.0,
                &bar.note,
                12.0,
                false,
                th.muted,
                HAlign::Left,
            );
            p.unclip();
        }
    }

    /// `find:next`, `find:replace`, `find:all`, `find:close`, `find:go`, `find:field`,
    /// `find:with` for scripts.
    pub fn find_target(&mut self, arg: &str) -> Option<Point> {
        let g = self.find_geometry()?;
        let want = match arg {
            "field" => return g.fields.first().map(|r| mid(*r)),
            "with" => return g.fields.get(1).map(|r| mid(*r)),
            "previous" => Button::Previous,
            "next" => Button::Next,
            "replace" => Button::Replace,
            "all" => Button::All,
            "go" => Button::Go,
            "close" => Button::Close,
            _ => return None,
        };
        g.buttons
            .iter()
            .find(|(b, _)| *b == want)
            .map(|(_, r)| mid(*r))
    }
}

fn mid(r: Rect) -> Point {
    Point {
        x: r.x + r.width / 2.0,
        y: r.y + r.height / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, MISSING};

    fn sheet() -> Worksheet {
        let col = |name: &str, data| Column {
            name: name.into(),
            data,
            ..Column::default()
        };
        Worksheet {
            name: "S".into(),
            columns: vec![
                col("A", ColumnData::Numeric(vec![1.5, MISSING, 15.0])),
                col(
                    "B",
                    ColumnData::Text(vec!["Sample".into(), "x".into(), "sample 15".into()]),
                ),
            ],
        }
    }

    #[test]
    fn matches_go_row_by_row_and_wrap() {
        let ws = sheet();
        let shown = |_: usize, _: usize| String::new();
        assert_eq!(next_match(&ws, "15", (0, 0), false, &shown), Some((2, 0)));
        assert_eq!(
            next_match(&ws, "SAMPLE", (0, 1), false, &shown),
            Some((2, 1))
        );
        assert_eq!(
            next_match(&ws, "sample", (2, 1), false, &shown),
            Some((0, 1))
        );
        assert_eq!(
            next_match(&ws, "sample", (0, 1), true, &shown),
            Some((2, 1))
        );
        assert_eq!(next_match(&ws, "nothing", (0, 0), false, &shown), None);
    }

    #[test]
    fn replacing_keeps_numbers_numbers() {
        assert_eq!(replaced("aAbAa", "aa", "_").as_deref(), Some("_b_"));
        let ws = sheet();
        assert_eq!(
            replacement(&ws, (0, 0), "1.5", "2", "1.5"),
            Ok(Some(Value::Number(2.0)))
        );
        // Part of a number is not a match for Replace; the whole number is.
        assert_eq!(replacement(&ws, (0, 0), ".5", "x", "1.5"), Ok(None));
        assert!(replacement(&ws, (0, 0), "1.50", "x", "1.5").is_err());
        assert_eq!(
            replacement(&ws, (0, 1), "sample", "ref", "Sample"),
            Ok(Some(Value::Text("ref".into())))
        );
        assert_eq!(replacement(&ws, (1, 0), "1", "2", ""), Ok(None));
    }
}
