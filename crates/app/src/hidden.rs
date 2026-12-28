//! Hidden worksheet columns: the file's mark. They have no width in the grid until the person
//! asks for them, the caption counts them, the cursor steps over them, and a change that would
//! reach into one that is not shown is refused. The mark itself is kept as it was.

use crate::gridsel::{GridSel, Move};
use crate::view::Viewer;
use std::ops::Range;

impl Viewer {
    fn hidden_count(&self, book: usize, sheet: usize) -> usize {
        self.worksheet(book, sheet)
            .map_or(0, |ws| ws.columns.iter().filter(|c| c.hidden).count())
    }

    pub(crate) fn shows_hidden(&self, book: usize, sheet: usize) -> bool {
        let key = (self.window_id(book), self.sheet_name(book, sheet));
        self.hidden_shown.contains(&key)
    }

    /// Column `col` is marked hidden and not shown on request.
    fn unseen(&self, book: usize, sheet: usize, col: usize) -> bool {
        !self.shows_hidden(book, sheet)
            && self
                .worksheet(book, sheet)
                .and_then(|ws| ws.columns.get(col))
                .is_some_and(|c| c.hidden)
    }

    /// What the sheet's caption adds about its hidden columns.
    pub(crate) fn hidden_note(&self, book: usize, sheet: usize) -> String {
        let n = self.hidden_count(book, sheet);
        if n == 0 {
            return String::new();
        }
        let what = crate::draw::plural(n, "hidden column", "hidden columns");
        let shown = if self.shows_hidden(book, sheet) {
            ", shown"
        } else {
            ""
        };
        format!("  \u{b7}  {what}{shown}")
    }

    /// What the header of a hidden column that is shown says to the pointer.
    pub(crate) fn hidden_tip(&self, book: usize, sheet: usize, col: usize) -> Option<String> {
        let c = self.worksheet(book, sheet)?.columns.get(col)?;
        c.hidden
            .then(|| format!("Column {} is hidden in Origin", c.name))
    }

    /// What a copy or cut of the selected cells adds when hidden columns go along.
    pub(crate) fn hidden_taken(&self) -> String {
        let Some((book, sheet, sel)) = self.cells_sel() else {
            return String::new();
        };
        let Some(ws) = self.worksheet(book, sheet) else {
            return String::new();
        };
        // The columns do not depend on how many rows there are.
        let cols = sel.block(0, ws.columns.len()).cols;
        let names: Vec<&str> = ws
            .columns
            .get(cols)
            .unwrap_or_default()
            .iter()
            .filter(|c| c.hidden)
            .map(|c| c.name.as_str())
            .collect();
        match names.len() {
            0 => String::new(),
            1 => format!(", with hidden column {}", names[0]),
            _ => format!(", with hidden columns {}", names.join(", ")),
        }
    }

    /// The title of the header menu's item, for a sheet that has hidden columns.
    pub(crate) fn hidden_toggle(&self, book: usize, sheet: usize) -> Option<String> {
        let n = self.hidden_count(book, sheet);
        let verb = if self.shows_hidden(book, sheet) {
            "Hide"
        } else {
            "Show"
        };
        let what = crate::draw::plural(n, "Hidden Column", "Hidden Columns");
        (n > 0).then(|| format!("{verb} {what}"))
    }

    pub(crate) fn toggle_hidden(&mut self, book: usize, sheet: usize) {
        let key = (self.window_id(book), self.sheet_name(book, sheet));
        if !self.hidden_shown.remove(&key) {
            self.hidden_shown.insert(key);
        }
    }

    /// Refuses a change of the columns `cols` that would reach into one not shown.
    pub(crate) fn reaches_hidden(&mut self, book: usize, sheet: usize, cols: Range<usize>) -> bool {
        let hit = cols.into_iter().any(|c| self.unseen(book, sheet, c));
        if hit {
            self.sheet_warning = Some(
                "Not done: the change reaches into a hidden column. Show the hidden columns first"
                    .into(),
            );
        }
        hit
    }

    /// A cursor that moved sideways onto a hidden column goes on to the next one shown, or
    /// stays where it was.
    pub(crate) fn past_hidden(&self, book: usize, sheet: usize, next: GridSel, m: Move) -> GridSel {
        let n = self.worksheet(book, sheet).map_or(0, |ws| ws.columns.len());
        let back = matches!(m, Move::Left);
        let mut col = next.cursor.col;
        while col < n && self.unseen(book, sheet, col) {
            match (back, col) {
                (true, 0) => break,
                (true, _) => col -= 1,
                (false, _) => col += 1,
            }
        }
        // Past the last or first one shown: the nearest shown column the other way.
        while col > 0 && (col >= n || self.unseen(book, sheet, col)) {
            col -= 1;
        }
        while col + 1 < n && self.unseen(book, sheet, col) {
            col += 1;
        }
        let mut out = next;
        if out.anchor == out.cursor {
            out.anchor.col = col;
        }
        out.cursor.col = col;
        out
    }
}
