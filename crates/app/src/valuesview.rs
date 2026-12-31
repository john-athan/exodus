//! "Set Column Values" in the window: the formula form the column inspector shows when its
//! button or the context menu item is used. The rules (compile, rows, values, the undoable
//! operations) are pure and tested in `formula.rs`; this file keeps the form's state, joins it
//! to the keys and clicks, and draws it.
//!
//! The form is a formula field, two row fields (empty means the first and the last row), an
//! error line with the span underlined in the field, and Apply and Cancel. Apply writes the
//! values and the formula as one undoable command, so graphs that plot from the column lay
//! out again and Cmd-Z gives the old cells and formula back. The column recalculates from
//! then on when the cells it reads change (`colcalc.rs`); Save stores the formula in the file.

use crate::colcalc;
use crate::fitcustom::underline;
use crate::formula::{self, Diag};
use crate::gridsel::Shape;
use crate::layout::{self, FIELD_H, FIELD_LABEL, INSPECTOR_PAD, NOTE_LINE};
use crate::paint::{Painter, sans};
use crate::platform::Modifiers;
use crate::sheetedit::{self, Op};
use crate::textedit::{Outcome, TextEdit};
use crate::view::Viewer;
use exodus_model::{SetFormula, Worksheet};
use exodus_scene::{Color, HAlign, Point, Rect};

/// Shown in an empty formula field.
pub const PLACEHOLDER: &str = "col(A)*2 + 1";

/// Shown under an empty formula field.
const HINT: &str = "col(A) or A is column A in the same row, col(A)[k] its row k, i the row number; mean, sum, total, sd, diff, interp work on whole columns.";

/// The three fields of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Formula = 0,
    From = 1,
    To = 2,
}

pub const SLOTS: [Slot; 3] = [Slot::Formula, Slot::From, Slot::To];

/// The form, for one column of one sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct SetValues {
    pub book_row: usize,
    pub sheet: usize,
    pub col: usize,
    /// Formula, first row, last row.
    pub fields: [TextEdit; 3],
    pub focus: Slot,
    /// Why Apply did nothing (a row range that is not one, a refusal of the sheet).
    pub refusal: Option<String>,
}

/// What the formula field's text is, for the line under it.
#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    Hint,
    Error(Diag),
    Fine,
}

impl Check {
    pub fn of(ws: &Worksheet, col: usize, text: &str) -> Check {
        if text.trim().is_empty() {
            return Check::Hint;
        }
        match formula::compile(ws, col, text) {
            Ok(_) => Check::Fine,
            Err(d) => Check::Error(d),
        }
    }

    /// The sentence under the field and whether it warns.
    pub fn line(&self) -> Option<(&str, bool)> {
        match self {
            Check::Hint => Some((HINT, false)),
            Check::Error(d) => Some((d.message.as_str(), true)),
            Check::Fine => None,
        }
    }
}

/// The boxes of the form, shared by drawing and clicking. It starts where the inspector's
/// own fields (long name, units, comments) start and replaces them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormPanel {
    pub formula: Rect,
    /// Lines under the formula field (the error, or the hint).
    pub note: Rect,
    pub from: Rect,
    pub to: Rect,
    /// The line under the row fields: what empty means, or why Apply did nothing.
    pub rows_note: Rect,
    pub apply: Rect,
    pub cancel: Rect,
    /// First free y below the form.
    pub bottom: f64,
}

impl FormPanel {
    /// The field under `p`.
    pub fn slot_at(&self, p: Point) -> Option<Slot> {
        [
            (Slot::Formula, self.formula),
            (Slot::From, self.from),
            (Slot::To, self.to),
        ]
        .into_iter()
        .find(|(_, r)| layout::contains(*r, p))
        .map(|(s, _)| s)
    }

    pub fn field(&self, s: Slot) -> Rect {
        match s {
            Slot::Formula => self.formula,
            Slot::From => self.from,
            Slot::To => self.to,
        }
    }
}

/// The form in the inspector `ins`, from `top` (the y of the first field's label), with
/// `note_lines` lines under the formula and `rows_lines` under the row fields.
pub fn form_panel(ins: Rect, top: f64, note_lines: usize, rows_lines: usize) -> FormPanel {
    let x = ins.x + INSPECTOR_PAD;
    let w = ins.width - 2.0 * INSPECTOR_PAD;
    let mut y = top;
    let formula = Rect {
        x,
        y: y + FIELD_LABEL,
        width: w,
        height: FIELD_H,
    };
    y += FIELD_LABEL + FIELD_H + 4.0;
    let note = Rect {
        x,
        y,
        width: w,
        height: note_lines as f64 * NOTE_LINE + if note_lines > 0 { 4.0 } else { 0.0 },
    };
    y += note.height + 10.0;
    let half = ((w - 10.0) / 2.0).floor();
    let from = Rect {
        x,
        y: y + FIELD_LABEL,
        width: half,
        height: FIELD_H,
    };
    let to = Rect {
        x: x + w - half,
        ..from
    };
    y += FIELD_LABEL + FIELD_H + 4.0;
    let rows_note = Rect {
        x,
        y,
        width: w,
        height: rows_lines.max(1) as f64 * NOTE_LINE + 4.0,
    };
    y += rows_note.height + 10.0;
    let bw = ((w - 8.0) / 2.0).floor();
    let apply = Rect {
        x,
        y,
        width: bw,
        height: 28.0,
    };
    let cancel = Rect {
        x: x + w - bw,
        ..apply
    };
    y += 28.0 + 18.0;
    FormPanel {
        formula,
        note,
        from,
        to,
        rows_note,
        apply,
        cancel,
        bottom: y,
    }
}

impl Viewer {
    /// Drops the form when the selection is no longer its column.
    pub fn sync_set_values(&mut self) {
        let Some(f) = &self.set_values else { return };
        let keep = self.cells_sel().is_some_and(|(b, s, sel)| {
            let ext = self.extent(b, s);
            b == f.book_row && s == f.sheet && sel.shape == Shape::Columns && {
                let blk = sel.block(ext.rows, ext.cols);
                blk.width() == 1 && blk.cols.start == f.col
            }
        });
        if !keep {
            self.set_values = None;
        }
    }

    /// The form's boxes in the inspector `ins`.
    pub fn form_rects(&self, ins: Rect) -> Option<FormPanel> {
        let f = self.set_values.as_ref()?;
        let ws = self.worksheet(f.book_row, f.sheet)?;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let panel = crate::sheetview::column_panel(ins);
        let top = panel.fields[0].y - FIELD_LABEL;
        let note = Check::of(ws, f.col, &f.fields[0].text)
            .line()
            .map_or(0, |(s, _)| self.note_lines(s, w).len());
        let rows = self.note_lines(&self.rows_line(f, ws), w).len();
        Some(form_panel(ins, top, note, rows))
    }

    /// The line under the row fields.
    fn rows_line(&self, f: &SetValues, ws: &Worksheet) -> String {
        if let Some(r) = &f.refusal {
            return r.clone();
        }
        let total = sheetedit::rows(ws);
        match formula::parse_rows(&f.fields[1].text, &f.fields[2].text, total) {
            Ok((a, z)) => {
                format!("Rows {a} to {z} of {total}. Empty means the first and the last.")
            }
            Err(e) => e,
        }
    }

    fn rows_warns(&self, f: &SetValues, ws: &Worksheet) -> bool {
        f.refusal.is_some()
            || formula::parse_rows(&f.fields[1].text, &f.fields[2].text, sheetedit::rows(ws))
                .is_err()
    }

    /// Opens the form for the one selected column; the column's formula is in the field.
    pub fn open_set_values(&mut self) {
        let Some((b, s, sel)) = self.cells_sel() else {
            return;
        };
        let ext = self.extent(b, s);
        let blk = sel.block(ext.rows, ext.cols);
        if sel.shape != Shape::Columns || blk.width() != 1 {
            self.flash = Some("Select one column to set its values".into());
            return;
        }
        let col = blk.cols.start;
        self.commit_or_drop();
        self.inspector = true;
        let stored = self
            .worksheet(b, s)
            .and_then(|ws| ws.columns.get(col)?.formula.clone())
            .unwrap_or_default();
        let text = stored.formula.clone();
        let (from, to) = match stored.rows {
            Some((a, 0)) => (a.to_string(), String::new()),
            Some((a, z)) => (a.to_string(), z.to_string()),
            None => (String::new(), String::new()),
        };
        let mut formula = TextEdit::new(&text);
        formula.anchor = None;
        self.set_values = Some(SetValues {
            book_row: b,
            sheet: s,
            col,
            fields: [formula, TextEdit::new(&from), TextEdit::new(&to)],
            focus: Slot::Formula,
            refusal: None,
        });
    }

    pub fn close_set_values(&mut self) {
        self.set_values = None;
    }

    /// Computes the values and writes them, with the formula, as one undoable command. An
    /// empty field removes the column's formula and keeps its values.
    pub fn apply_set_values(&mut self) {
        let Some(f) = self.set_values.clone() else {
            return;
        };
        let Some(ws) = self.worksheet(f.book_row, f.sheet) else {
            self.set_values = None;
            return;
        };
        let text = f.fields[0].text.trim().to_string();
        let refuse = |v: &mut Viewer, why: String, slot: Slot| {
            if let Some(sv) = v.set_values.as_mut() {
                sv.refusal = Some(why);
                sv.focus = slot;
            }
        };
        let name = ws.columns[f.col].name.clone();
        let old = ws.columns[f.col].formula.clone();
        if text.is_empty() && old.is_some() {
            if let Some(why) = self.formula_unwritable(f.book_row, f.sheet, f.col, None) {
                return refuse(self, why, Slot::Formula);
            }
            self.set_values = None;
            let ops = vec![Op::Formula {
                col: f.col,
                old,
                new: None,
            }];
            let label = format!("Remove the formula of {name}");
            self.run_sheet(f.book_row, f.sheet, ops, &label);
            return;
        }
        // An empty last row reaches as far as what the formula reads.
        let inputs = match formula::compile(ws, f.col, &text) {
            Ok(c) => c.input_rows(&formula::SheetColumns { ws, this: f.col }),
            Err(d) => return refuse(self, d.message, Slot::Formula),
        };
        let total = sheetedit::rows(ws).max(inputs.min(formula::MAX_ROWS));
        let (from, to) = (&f.fields[1].text, &f.fields[2].text);
        let (first, last) = match formula::parse_rows(from, to, total) {
            Ok(r) => r,
            Err(e) => return refuse(self, e, Slot::From),
        };
        let plan = match formula::plan(ws, f.col, &text, first, last) {
            Ok(p) => p,
            Err(e) => return refuse(self, e, Slot::Formula),
        };
        let mut ops = match formula::ops(ws, f.col, &plan) {
            Ok(o) => o,
            Err(e) => return refuse(self, e, Slot::Formula),
        };
        let open_end = to.trim().is_empty();
        let mut new = SetFormula {
            rows: (!from.trim().is_empty() || !open_end)
                .then_some((first, if open_end { 0 } else { last })),
            ..SetFormula::new(text)
        };
        // A column that reads itself would change again each time it were computed.
        let mut after = ws.clone();
        after.columns[f.col].formula = Some(Box::new(new.clone()));
        new.live = colcalc::compiled(&after, f.col).is_ok_and(|(_, r)| !r.contains(&f.col));
        after.columns[f.col].formula = Some(Box::new(SetFormula {
            live: true,
            ..new.clone()
        }));
        if new.live
            && let Some(path) = colcalc::cycle_through(&after, f.col)
        {
            return refuse(
                self,
                format!(
                    "That would be a loop: {}. A formula cannot read its own result.",
                    path.join(" reads ")
                ),
                Slot::Formula,
            );
        }
        let script = old.as_deref().is_some_and(|o| !o.script.is_empty());
        let mut warning = None;
        if let Some(why) = self.formula_unwritable(f.book_row, f.sheet, f.col, Some(&new)) {
            // The file's own formula would stay and compute other values than these.
            if old.as_deref().is_some_and(|o| !o.unsaved) {
                return refuse(
                    self,
                    format!("The file's formula cannot be replaced: {why}"),
                    Slot::Formula,
                );
            }
            new.unsaved = true;
            warning = Some(format!("The values are saved, the formula is not: {why}"));
        }
        if script {
            warning.get_or_insert(format!(
                "{name} had a Before Formula Script: the new formula replaces both"
            ));
        }
        let new = Some(Box::new(new));
        if old != new {
            ops.push(Op::Formula {
                col: f.col,
                old,
                new,
            });
        }
        self.set_values = None;
        if ops.is_empty() {
            self.flash = Some(format!(
                "{name} already holds this formula and these values"
            ));
        } else if self.run_sheet(f.book_row, f.sheet, ops, &plan.label)
            && let Some(w) = warning
        {
            self.sheet_warning = Some(w);
        }
    }

    /// The focused field of the form.
    pub fn form_field(&self) -> Option<&TextEdit> {
        let f = self.set_values.as_ref()?;
        Some(&f.fields[f.focus as usize])
    }

    /// The box of the focused field, on screen.
    pub fn form_field_box(&self) -> Option<Rect> {
        let ins = self.detail_inspector()?;
        let f = self.set_values.as_ref()?;
        Some(self.form_rects(ins)?.field(f.focus))
    }

    /// A key while the form is open. Returns false when the form does not take it.
    pub fn form_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        self.sync_set_values();
        let Some(f) = self.set_values.as_mut() else {
            return false;
        };
        let slot = f.focus as usize;
        if mods.cmd && key == crate::view::KEY_Z {
            f.fields[slot].revert();
            return true;
        }
        let out = f.fields[slot].key(text, key, mods.shift, mods.cmd);
        f.refusal = None;
        match out {
            Outcome::Edited => {}
            Outcome::Ignored => return false,
            Outcome::Commit => self.apply_set_values(),
            Outcome::Next { back } => {
                let n = SLOTS.len();
                let next = (slot + if back { n - 1 } else { 1 }) % n;
                f.focus = SLOTS[next];
                // A field entered with Tab has all its text selected.
                f.fields[next] = TextEdit::new(&f.fields[next].text.clone());
            }
            Outcome::Cancel => self.close_set_values(),
        }
        true
    }

    /// A press in the inspector while the form is open. It always takes the press.
    pub fn press_form(&mut self, ins: Rect, pos: Point) {
        let Some(panel) = self.form_rects(ins) else {
            return;
        };
        if layout::contains(panel.apply, pos) {
            self.apply_set_values();
        } else if layout::contains(panel.cancel, pos) {
            self.close_set_values();
        } else if let Some(slot) = panel.slot_at(pos) {
            let b = panel.field(slot);
            let ui = self.ui;
            let Some(f) = self.set_values.as_ref() else {
                return;
            };
            let shift = self.edit_scroll(&f.fields[slot as usize], b.width - 18.0);
            if let Some(f) = self.set_values.as_mut() {
                f.focus = slot;
                f.fields[slot as usize].place(pos.x - (b.x + 9.0) + shift, &|s: &str| {
                    exodus_scene::TextMetrics::width(
                        &ui,
                        &crate::paint::sans(s, 13.0, false, Color::BLACK),
                    )
                });
            }
        }
    }

    /// Draws the form in place of the column's own fields; returns the y below it.
    pub fn draw_set_values(&self, p: &mut Painter<'_>, ins: Rect) -> Option<f64> {
        let f = self.set_values.as_ref()?;
        let ws = self.worksheet(f.book_row, f.sheet)?;
        let panel = self.form_rects(ins)?;
        let th = p.th;
        let label = |p: &mut Painter<'_>, r: Rect, s: &str| {
            p.text(r.x, r.y - 10.0, s, 11.0, false, th.muted, HAlign::Left);
        };
        let check = Check::of(ws, f.col, &f.fields[0].text);
        let bad = matches!(check, Check::Error(_));
        label(p, panel.formula, "Formula");
        label(p, panel.from, "From row");
        label(p, panel.to, "To row");
        for slot in SLOTS {
            let r = panel.field(slot);
            let e = &f.fields[slot as usize];
            let rows_bad = slot != Slot::Formula && self.rows_warns(f, ws);
            if f.focus == slot {
                self.edit_box(p, r, e, if slot == Slot::Formula { bad } else { rows_bad });
            } else {
                p.round(r, 6.0, Some(th.field), Some(th.line));
                let (shown, col) = if e.text.is_empty() {
                    match slot {
                        Slot::Formula => (PLACEHOLDER, th.muted),
                        Slot::From => ("first", th.muted),
                        Slot::To => ("last", th.muted),
                    }
                } else {
                    (e.text.as_str(), th.text)
                };
                let run = p.fit_run(sans(shown, 13.0, false, col), r.width - 18.0);
                p.runs(r.x + 9.0, r.y + r.height / 2.0, vec![run], HAlign::Left);
            }
        }
        if let Check::Error(d) = &check {
            let text = &f.fields[0].text;
            let focused = f.focus == Slot::Formula;
            let r = panel.formula;
            if let Some(range) = d.chars(text)
                && (focused || p.text_width(text, 13.0, false) <= r.width - 18.0)
            {
                let shift = if focused {
                    self.edit_scroll(&f.fields[0], r.width - 18.0)
                } else {
                    0.0
                };
                underline(p, r, text, range, shift, th.warn);
            }
        }
        if let Some((line, warn)) = check.line() {
            let col = if warn { th.warn } else { th.muted };
            for (i, l) in self.note_lines(line, panel.note.width).iter().enumerate() {
                p.text(
                    panel.note.x,
                    panel.note.y + 8.0 + i as f64 * NOTE_LINE,
                    l,
                    11.0,
                    false,
                    col,
                    HAlign::Left,
                );
            }
        }
        let rows = self.rows_line(f, ws);
        let col = if self.rows_warns(f, ws) {
            th.warn
        } else {
            th.muted
        };
        for (i, l) in self
            .note_lines(&rows, panel.rows_note.width)
            .iter()
            .enumerate()
        {
            p.text(
                panel.rows_note.x,
                panel.rows_note.y + 8.0 + i as f64 * NOTE_LINE,
                l,
                11.0,
                false,
                col,
                HAlign::Left,
            );
        }
        let ready = matches!(check, Check::Fine);
        for (b, name, primary) in [
            (panel.apply, "Apply", true),
            (panel.cancel, "Cancel", false),
        ] {
            if primary && ready {
                p.round(b, 6.0, Some(th.accent), None);
            } else {
                p.round(b, 6.0, Some(th.field), Some(th.line));
            }
            let fg = match (primary, ready) {
                (true, true) => th.on_accent,
                (true, false) => th.muted,
                _ => th.text,
            };
            p.text(
                b.x + b.width / 2.0,
                b.y + b.height / 2.0,
                name,
                12.0,
                true,
                fg,
                HAlign::Center,
            );
        }
        Some(panel.bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, ColumnData, Designation};

    fn sheet() -> Worksheet {
        let col = |name: &str, d: ColumnData| Column {
            name: name.into(),
            long_name: String::new(),
            units: String::new(),
            comments: String::new(),
            designation: Designation::Y,
            data: d,
            mask: Default::default(),
            formula: None,
            width: 0,
            hidden: false,
            sampling: None,
        };
        Worksheet {
            name: "Sheet1".into(),
            columns: vec![
                col("A", ColumnData::Numeric(vec![1.0, 2.0])),
                col("B", ColumnData::Numeric(vec![0.0; 2])),
            ],
        }
    }

    #[test]
    fn the_line_under_the_field_follows_the_text() {
        let ws = sheet();
        assert_eq!(Check::of(&ws, 1, "  "), Check::Hint);
        assert_eq!(Check::of(&ws, 1, "col(A)*2"), Check::Fine);
        let Check::Error(d) = Check::of(&ws, 1, "col(A) +") else {
            panic!("not an error");
        };
        assert!(d.chars("col(A) +").is_some());
        assert_eq!(Check::Fine.line(), None);
        assert_eq!(Check::Hint.line().map(|l| l.1), Some(false));
        assert_eq!(Check::of(&ws, 1, "col(Q)").line().map(|l| l.1), Some(true));
    }

    #[test]
    fn the_form_stacks_without_overlap_and_inside_the_inspector() {
        let ins = Rect {
            x: 1140.0,
            y: 40.0,
            width: 300.0,
            height: 800.0,
        };
        let p = form_panel(ins, 200.0, 2, 1);
        assert!(p.note.y >= p.formula.y + p.formula.height);
        assert!(p.from.y >= p.note.y + p.note.height);
        assert!(p.rows_note.y >= p.from.y + p.from.height);
        assert!(p.apply.y >= p.rows_note.y + p.rows_note.height);
        assert!(p.from.x + p.from.width < p.to.x);
        assert_eq!(p.to.x + p.to.width, 1440.0 - INSPECTOR_PAD);
        assert!(p.apply.x + p.apply.width < p.cancel.x);
        assert!(p.bottom > p.apply.y + p.apply.height);
        let at = |r: Rect| Point {
            x: r.x + 2.0,
            y: r.y + 2.0,
        };
        assert_eq!(p.slot_at(at(p.formula)), Some(Slot::Formula));
        assert_eq!(p.slot_at(at(p.from)), Some(Slot::From));
        assert_eq!(p.slot_at(at(p.to)), Some(Slot::To));
        assert_eq!(p.slot_at(at(p.apply)), None);
        // No error line: the form is shorter.
        let q = form_panel(ins, 200.0, 0, 1);
        assert!(q.bottom < p.bottom);
    }
}
