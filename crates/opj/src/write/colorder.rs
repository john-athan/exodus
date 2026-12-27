//! Moving worksheet columns: the sheet's column order is the order of the column records in its
//! layer, apart from the order of the datasets (823 of the corpus's 9 846 worksheet layers
//! differ, e.g. `11126499__glyceric-acid.OPJ`, `10715905__Fig2b.opju`; `docs/format/opju.md`).
//! Plots name datasets, so they follow. Only the records change places; no dataset moves.

use super::*;

/// Whether a formula names a column by its position (`col(2)`, `wcol(2)`).
fn by_position(text: &str) -> bool {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let t = t.to_ascii_lowercase();
    t.split("col(")
        .skip(1)
        .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

impl ProjectEdit {
    /// Puts the columns of a sheet into `order` (every short name of the sheet once). This must
    /// be the only edit: save the others first.
    pub fn reorder_columns(&mut self, book: WindowId, sheet: &str, order: &[String]) -> Result<()> {
        self.check_text_allowed("a move of columns")?;
        if self.cols.iter().any(|c| {
            c.values_dirty || c.curve_dirty || c.label_dirty || c.mask_dirty || c.new || c.deleted
        }) || !self.layers.is_empty()
            || !self.formulas.is_empty()
        {
            return Err(refuse(
                "columns are moved on their own, after the other edits",
            ));
        }
        let name = self.sheet_of(book, sheet, None)?;
        let idx = self.sheet_cols(book, sheet);
        let Some(&first) = idx.first() else {
            return Err(refuse(format!(
                "{name:?} has no worksheet window in the file, only values, so it has no column order to change"
            )));
        };
        let (win, layer) = (self.cols[first].win, self.cols[first].layer);
        let records = match &self.backend {
            Backend::Opj(rf) => rf.windows[win].layers[layer].curves.len(),
            Backend::Opju(o, _) => o.tree().windows[win].layers[layer].curves.len(),
        };
        if records != idx.len()
            || idx
                .iter()
                .enumerate()
                .any(|(k, &i)| self.cols[i].curve != k)
        {
            return Err(refuse(
                "the sheet holds records that are no columns, so their places cannot be told",
            ));
        }
        // Slot `k` of the new order takes the record now at `from[k]`.
        let mut from = Vec::with_capacity(order.len());
        for n in order {
            let at = idx
                .iter()
                .position(|&i| &self.cols[i].cref.column == n)
                .filter(|k| !from.contains(k))
                .ok_or_else(|| refuse(format!("column {n:?} is not there once")))?;
            from.push(at);
        }
        if from.len() != idx.len() {
            return Err(refuse("the new order does not name every column"));
        }
        for &i in &idx {
            if let Some(graph) = heatmap_of(&self.after.root, &self.cols[i].cref) {
                return Err(refuse(format!(
                    "the heatmap in {graph} draws a block of this sheet's cells by their places"
                )));
            }
        }
        if self.after.root.all_windows().iter().any(|w| {
            let Window::Workbook(b) = w else { return false };
            b.sheets.iter().flat_map(|s| &s.columns).any(|c| {
                c.formula
                    .as_deref()
                    .is_some_and(|f| by_position(&f.formula) || by_position(&f.script))
            })
        }) {
            return Err(refuse(
                "a column formula of this project names a column by its position",
            ));
        }
        let ws = find_sheet_mut(&mut self.after.root, &self.cols[first].cref)
            .ok_or_else(|| refuse(format!("no sheet {sheet:?} in {name:?}")))?;
        if ws.columns.len() != from.len() {
            return Err(refuse("the sheet's columns are not all stored"));
        }
        ws.columns = from.iter().map(|&k| ws.columns[k].clone()).collect();
        self.reorder.push((win, layer, from));
        self.edited_books.insert(book);
        Ok(())
    }
}
