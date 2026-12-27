//! The column formula in the window: the F(x) line of the column inspector, the recompute that
//! joins an edit's undo step, and Set Column Values storing the formula (`colcalc.rs` holds
//! the rules).

use crate::colcalc;
use crate::layout::{self, FIELD_H, FIELD_LABEL, NOTE_LINE};
use crate::paint::{Painter, mono};
use crate::sheetedit::{self, Op};
use crate::view::Viewer;
use exodus_model::{ColumnRef, SetFormula, Window, Worksheet};
use exodus_scene::{HAlign, Point, Rect};

impl Viewer {
    /// `ops` with the live column formulas they set off, and what to tell the person about it.
    pub fn follow_formulas(
        &self,
        book_row: usize,
        sheet: usize,
        ops: Vec<Op>,
    ) -> (Vec<Op>, Option<String>) {
        let Some(before) = self.worksheet(book_row, sheet) else {
            return (ops, None);
        };
        if !before.columns.iter().any(|c| c.formula.is_some()) {
            return (ops, None);
        }
        // What the person types into a computed column stays until its inputs change.
        let typed: Vec<&str> = ops
            .iter()
            .filter_map(|op| match op {
                // Taking cells away or moving a mask writes no value.
                Op::Splice { col, new, .. } if sheetedit::len(new) > 0 => before.columns.get(*col),
                Op::Retype { col, .. } => before.columns.get(*col),
                _ => None,
            })
            .filter(|c| c.formula.as_deref().is_some_and(|f| f.live))
            .map(|c| c.name.as_str())
            .collect();
        let sets_formula = ops.iter().any(|op| matches!(op, Op::Formula { .. }));
        let note = (!typed.is_empty() && !sets_formula).then(|| {
            format!(
                "{} has a formula: it writes over typed values when the cells it reads change",
                typed.join(", ")
            )
        });
        let mut after = before.clone();
        if sheetedit::apply(&mut after, &ops, true).is_err() {
            return (ops, note);
        }
        // Cell formulas of the sheet are computed first: a column formula may read them.
        let id = self.window_id(book_row);
        if self.computed.in_sheet(id, sheet) {
            let mut project = self.project.clone();
            if let Some(Window::Workbook(b)) = project.root.window_mut(id)
                && let Some(s) = b.sheets.get_mut(sheet)
            {
                *s = after.clone();
                self.computed.apply(&mut project);
                if let Some(Window::Workbook(b)) = project.root.window(id)
                    && let Some(s) = b.sheets.get(sheet)
                {
                    after = s.clone();
                }
            }
        }
        match colcalc::follow(before, after) {
            Ok(more) if more.is_empty() => (ops, note),
            Ok(more) => {
                let mut all = ops.clone();
                all.extend(more);
                match self.computed_refusal(book_row, sheet, &all) {
                    None => (all, note),
                    Some(why) => (ops, Some(format!("Formulas not computed: {why}"))),
                }
            }
            Err(why) => (ops, Some(why)),
        }
    }

    /// The column `col` of sheet `sheet` as Save names it.
    fn column_ref(&self, book_row: usize, sheet: usize, col: usize) -> Option<ColumnRef> {
        let ws = self.worksheet(book_row, sheet)?;
        Some(ColumnRef {
            book: self.book_name(book_row),
            book_id: self.window_id(book_row),
            sheet: ws.name.clone(),
            column: ws.columns.get(col)?.name.clone(),
        })
    }

    /// Why Save could not write `formula` on the column; `None` when it can, or when there is
    /// no file to write to.
    pub fn formula_unwritable(
        &self,
        book_row: usize,
        sheet: usize,
        col: usize,
        formula: Option<&SetFormula>,
    ) -> Option<String> {
        let doc = self.save.doc.as_ref()?;
        let cref = self.column_ref(book_row, sheet, col)?;
        let mut project = self.project.clone();
        let Some(Window::Workbook(b)) = project.root.window_mut(cref.book_id) else {
            return None;
        };
        let c = b.sheets.get_mut(sheet)?.columns.get_mut(col)?;
        c.formula = formula.cloned().map(Box::new);
        crate::save::formula_refusal(&doc.bytes, &project, &self.computed, &cref)
    }

    /// The boxes of the F(x) line under the column inspector's button, when the one selected
    /// column has a formula: the formula's box, then the status lines.
    pub fn formula_line(&self, ins: Rect, ws: &Worksheet, col: usize) -> Option<FormulaLine> {
        let (mut status, live) = colcalc::status(ws, col)?;
        let f = ws.columns[col].formula.as_deref()?;
        if f.unsaved {
            status.push_str(" Kept while the project is open: the file cannot hold it.");
        }
        let panel = crate::sheetview::column_panel(ins);
        let field = Rect {
            y: panel.bottom + FIELD_LABEL,
            height: FIELD_H,
            ..panel.fields[0]
        };
        let lines = self.note_lines(&status, field.width);
        let mut tip = format!("F(x) = {}", f.formula);
        if !f.script.is_empty() {
            tip.push_str(&format!("\nBefore Formula Script: {}", f.script));
        }
        if let Some((a, b)) = f.rows {
            let b = if b == 0 {
                "the end".into()
            } else {
                b.to_string()
            };
            tip.push_str(&format!("\nRows {a} to {b}"));
        }
        tip.push('\n');
        tip.push_str(&status);
        let text = if f.formula.trim().is_empty() {
            "(script only)".into()
        } else {
            f.formula.clone()
        };
        Some(FormulaLine {
            field,
            bottom: field.y + field.height + 6.0 + lines.len() as f64 * NOTE_LINE + 10.0,
            text,
            lines,
            live,
            tip,
        })
    }

    /// Draws the F(x) line; returns the y below it.
    pub fn draw_formula_line(&self, p: &mut Painter<'_>, line: &FormulaLine) -> f64 {
        let th = p.th;
        let r = line.field;
        p.text(r.x, r.y - 10.0, "F(x)", 11.0, false, th.muted, HAlign::Left);
        p.round(r, 6.0, Some(th.inset), None);
        let ink = if line.live { th.text } else { th.muted };
        let run = p.fit_run(mono(&line.text, 12.0, ink), r.width - 18.0);
        p.runs(r.x + 9.0, r.y + r.height / 2.0, vec![run], HAlign::Left);
        for (i, l) in line.lines.iter().enumerate() {
            let y = r.y + r.height + 12.0 + i as f64 * NOTE_LINE;
            p.text(r.x, y, l, 11.0, false, th.muted, HAlign::Left);
        }
        line.bottom
    }

    /// The tooltip of the F(x) line, when `pos` is on it.
    pub fn formula_tip(&self, pos: Point) -> Option<String> {
        if self.set_values.is_some() {
            return None;
        }
        let ins = self.detail_inspector()?;
        let (b, s, sel) = self.cells_sel()?;
        if sel.shape != crate::gridsel::Shape::Columns {
            return None;
        }
        let ext = self.extent(b, s);
        let block = sel.block(ext.rows, ext.cols);
        if block.width() != 1 {
            return None;
        }
        let line = self.formula_line(ins, self.worksheet(b, s)?, block.cols.start)?;
        let all = Rect {
            height: line.bottom - line.field.y,
            ..line.field
        };
        layout::contains(all, pos).then_some(line.tip)
    }
}

/// The F(x) line as drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaLine {
    pub field: Rect,
    pub bottom: f64,
    pub text: String,
    pub lines: Vec<String>,
    pub live: bool,
    pub tip: String,
}
