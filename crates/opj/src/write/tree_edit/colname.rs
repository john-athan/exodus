//! The short name of a worksheet column.
//!
//! The name is in the column's header in the worksheet layer and at the end of its dataset's
//! name (`Book1_B`, `Book1_B@2`). Records name a column by number; texts name it: column and
//! cell formulas (`col(B)`, `B*2`), references (`[Book1]Sheet1!B`, `!(A,B)`), the dataset name
//! and the comments of saved fits. A column that a text names keeps its name: Exodus rewrites
//! no formula.

use super::*;

/// Letters and digits, at most what the column header holds.
pub(super) fn column_name_refusal(name: &str) -> Option<String> {
    let ok = !name.is_empty()
        && name.len() < CURVE_NAME_LEN
        && name.bytes().all(|b| b.is_ascii_alphanumeric());
    (!ok).then(|| {
        format!(
            "a column's short name takes 1 to {} letters and digits",
            CURVE_NAME_LEN - 1
        )
    })
}

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

/// The places of `needle` in `hay`, in any case of letters.
fn places<'a>(hay: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let n = needle.len();
    (0..(hay.len() + 1).saturating_sub(n.max(1)))
        .filter(move |&i| n > 0 && hay[i..i + n].eq_ignore_ascii_case(needle))
}

/// Whether the dataset `name` is named; the first sheet's name is also the start of the other
/// sheets' (`Book1_B@2`), which are other datasets.
fn names_dataset(hay: &[u8], name: &[u8], first_sheet: bool) -> bool {
    places(hay, name).any(|i| {
        (i == 0 || !word(hay[i - 1]))
            && hay
                .get(i + name.len())
                .is_none_or(|&b| !word(b) && !(first_sheet && b == b'@'))
    })
}

/// Whether a reference (`Sheet1!B`, `]1!B`, `!(A,B)`, `!B"label"`) or `col(B)` names `name` of
/// the sheet `sheet`. A `!` after anything else is not a reference: binary parts hold many.
fn referred(hay: &[u8], sheet: &[u8], name: &[u8]) -> bool {
    let in_list = |b: &u8| word(*b) || matches!(b, b' ' | b',' | b':' | b'"' | b'\'' | b'(' | b')');
    let after = |from: usize, open: bool| {
        let rest = &hay[from.min(hay.len())..];
        let end = rest
            .iter()
            .take(48)
            .position(|b| !in_list(b) || (!open && matches!(b, b' ' | b')')))
            .unwrap_or(rest.len().min(48));
        rest[..end]
            .split(|&b| !word(b))
            .any(|t| t.eq_ignore_ascii_case(name))
    };
    let after_sheet = |i: usize| {
        let before = &hay[..i];
        let before = before.strip_suffix(b"\"").unwrap_or(before);
        let ends = |e: &[u8]| {
            before.len() >= e.len() && before[before.len() - e.len()..].eq_ignore_ascii_case(e)
        };
        let number = before
            .iter()
            .rev()
            .take_while(|b| b.is_ascii_digit())
            .count();
        ends(sheet) || (number > 0 && before[..before.len() - number].ends_with(b"]"))
    };
    let bang = places(hay, b"!").any(|i| {
        let open = hay.get(i + 1) == Some(&b'(');
        (open || after_sheet(i)) && after(i + 1, open)
    });
    bang || [&b"col("[..], b"wcol("]
        .iter()
        .any(|call| places(hay, call).any(|i| after(i + call.len(), false)))
}

/// Whether `text` holds `name` as a word of its own.
fn token(text: &str, name: &str) -> bool {
    contains_name(text.as_bytes(), name.as_bytes())
}

impl Job<'_> {
    pub(super) fn column_name(
        &mut self,
        book: WindowId,
        sheet: usize,
        old: &str,
        new: &str,
    ) -> Result<()> {
        let w = self.win(book)?;
        let Window::Workbook(b) = self.window(book)? else {
            return Err(refuse("only a worksheet's columns have short names"));
        };
        let book_name = b.name.clone();
        let s = b.sheets.get(sheet).ok_or_else(|| refuse("no such sheet"))?;
        let sheet_name = s.name.clone();
        if old == new {
            return Err(refuse("that is its name already"));
        }
        if let Some(why) = column_name_refusal(new) {
            return Err(refuse(why));
        }
        let held = s.columns.iter().filter(|c| c.name == old).count();
        if held != 1 {
            return Err(refuse(format!(
                "{sheet_name} holds {held} columns named {old}"
            )));
        }
        if s.columns
            .iter()
            .any(|c| c.name != old && c.name.eq_ignore_ascii_case(new))
        {
            return Err(refuse(format!("{sheet_name} has a column {new} already")));
        }
        if b.sheets.len() != self.rf.windows[w].layers.len() {
            return Err(refuse("the sheets of this book cannot be told apart"));
        }
        let layer = layer_of(&self.rf.windows[w], sheet);
        // The column's record and its dataset.
        let dataset = |h: &[u8]| u16_at(h, CURVE_DS).and_then(|d| usize::from(d).checked_sub(1));
        let found = self.rf.windows[w].layers[layer]
            .curves
            .iter()
            .enumerate()
            .find_map(|(k, c)| {
                let d = dataset(&c.header.payload)?;
                let ds = self.pe.graph.ds_names.get(d)?;
                let tail = ds.rsplit_once('_')?.1;
                let column = tail.split('@').next()?;
                column.eq_ignore_ascii_case(old).then(|| (k, d, ds.clone()))
            });
        let Some((k, d, ds)) = found else {
            return Err(refuse(format!(
                "the column {old} is not in the sheet's records"
            )));
        };
        let at = ds.rfind('_').expect("found by it");
        let suffix = ds[at..].find('@').map_or("", |p| &ds[at + p..]);
        let renamed = format!("{}_{new}{suffix}", &ds[..at]);
        if renamed.len() >= DS_NAME_LEN {
            return Err(refuse(format!(
                "the dataset name {renamed} is longer than the file holds"
            )));
        }
        // An `.opju` keeps the formula by the column's name.
        if self.tree().is_some()
            && s.columns
                .iter()
                .any(|c| c.name == old && c.formula.is_some())
        {
            return Err(refuse(format!(
                "{old} has a column formula, which this file keeps by the column's name"
            )));
        }
        self.column_is_named(w, layer, k, d, &book_name, &sheet_name, old, &ds)?;

        let field = |h: &mut [u8], at: usize, len: usize, s: &str| -> Result<()> {
            let f = h
                .get_mut(at..at + len)
                .ok_or_else(|| refuse("a header is too short to hold the name"))?;
            f.fill(0);
            f[..s.len()].copy_from_slice(s.as_bytes());
            Ok(())
        };
        let mut h = self.rf.datasets[d].header.payload.clone();
        field(&mut h, DS_NAME_OFF, DS_NAME_LEN, &renamed)?;
        if let Some(t) = self.tree() {
            self.token(&t.datasets[d].header, &h)?;
        }
        self.rf.datasets[d].header.payload = h;
        let mut h = self.rf.windows[w].layers[layer].curves[k]
            .header
            .payload
            .clone();
        field(&mut h, CURVE_NAME, CURVE_NAME_LEN, new)?;
        if let Some(t) = self.tree() {
            self.token(&t.windows[w].layers[layer].curves[k].header, &h)?;
        }
        self.rf.windows[w].layers[layer].curves[k].header.payload = h;

        if let Window::Workbook(b) = self.model_window(book)? {
            for c in &mut b.sheets[sheet].columns {
                if c.name == old {
                    c.name = new.into();
                }
            }
        }
        fn plain(n: &str) -> &str {
            n.split('@').next().unwrap_or(n)
        }
        fn refs(f: &mut Folder, of: &(WindowId, &str, &str), new: &str, plots: (&str, &str)) {
            let (id, sheet, old) = *of;
            for w in &mut f.windows {
                let Window::Graph(g) = w else { continue };
                for p in g.layers.iter_mut().flat_map(|l| &mut l.plots) {
                    if p.y.book_id == id && p.y.sheet == sheet && p.y.column == old {
                        if p.name.eq_ignore_ascii_case(plots.0) {
                            p.name = plots.1.into();
                        } else if p.name.eq_ignore_ascii_case(plain(plots.0)) {
                            p.name = plain(plots.1).into();
                        }
                    }
                }
                g.refs_mut(&mut |r| {
                    if r.book_id == id && r.sheet == sheet && r.column == old {
                        r.column = new.into();
                    }
                });
            }
            for s in &mut f.folders {
                refs(s, of, new, plots);
            }
        }
        refs(
            &mut self.model.root,
            &(book, &sheet_name, old),
            new,
            (&ds, &renamed),
        );
        self.renamed = Some((old.to_string(), new.to_string()));
        Ok(())
    }

    /// Refuses a column that a text of the project names.
    #[allow(clippy::too_many_arguments)]
    fn column_is_named(
        &mut self,
        w: usize,
        layer: usize,
        curve: usize,
        ds: usize,
        book: &str,
        sheet: &str,
        old: &str,
        dataset: &str,
    ) -> Result<()> {
        let why = |what: &str| {
            refuse(format!(
                "{old} is named by {what}, which Exodus does not rewrite; change the long name instead"
            ))
        };
        // The records, with the column's own two name fields blanked for the search.
        let blank = |h: &mut [u8], at: usize, len: usize| {
            if let Some(f) = h.get_mut(at..at + len) {
                f.fill(0);
            }
        };
        let kept = (
            self.rf.datasets[ds].header.payload.clone(),
            self.rf.windows[w].layers[layer].curves[curve]
                .header
                .payload
                .clone(),
        );
        blank(
            &mut self.rf.datasets[ds].header.payload,
            DS_NAME_OFF,
            DS_NAME_LEN,
        );
        blank(
            &mut self.rf.windows[w].layers[layer].curves[curve]
                .header
                .payload,
            CURVE_NAME,
            CURVE_NAME_LEN,
        );
        let hay = self.pe.haystacks(&self.rf, &Own::default());
        self.rf.datasets[ds].header.payload = kept.0;
        self.rf.windows[w].layers[layer].curves[curve]
            .header
            .payload = kept.1;
        let first_sheet = !dataset.contains('@');
        for h in hay {
            // The `.opju` storage of the column itself is read from the file, not from `rf`.
            let near = h.window == Some(w)
                || contains_name(&h.bytes, sheet.as_bytes())
                || contains_name(&h.bytes, book.as_bytes());
            if names_dataset(&h.bytes, dataset.as_bytes(), first_sheet)
                || (near && referred(&h.bytes, sheet.as_bytes(), old.as_bytes()))
            {
                return Err(why(&h.what));
            }
        }
        // Formulas, links and comments as the reader gives them: a formula of the sheet names
        // its columns bare.
        for win in self.pe.before.project.root.all_windows() {
            let Window::Workbook(b) = win else { continue };
            for s in &b.sheets {
                let here = b.name == book && s.name == sheet;
                for c in &s.columns {
                    let names = |t: &str| {
                        let about = here || token(t, book) || token(t, sheet);
                        (here && token(t, old))
                            || (about && referred(t.as_bytes(), sheet.as_bytes(), old.as_bytes()))
                    };
                    let what = || format!("column {} of {}, sheet {}", c.name, b.name, s.name);
                    if let Some(f) = &c.formula
                        && (names(&f.formula) || names(&f.script))
                    {
                        return Err(why(&format!("the formula of {}", what())));
                    }
                    if referred(c.comments.as_bytes(), sheet.as_bytes(), old.as_bytes())
                        && token(&c.comments, sheet)
                    {
                        return Err(why(&format!("the comments of {} (a saved fit)", what())));
                    }
                    let cell = |t: &String| (t.starts_with('=') || t.contains("://")) && names(t);
                    let in_cell = match &c.data {
                        ColumnData::Numeric(_) => false,
                        ColumnData::Text(v) => v.iter().any(cell),
                        ColumnData::Mixed(v) => v.iter().any(|x| match x {
                            Cell::Text(t) => cell(t),
                            _ => false,
                        }),
                    };
                    if in_cell {
                        return Err(why(&format!("a cell of {}", what())));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_names_a_column() {
        for t in [
            "[Book1]Sheet1!B",
            "Sheet1!(A,B)",
            "[Book1]1!A:B",
            "Sheet1!B\"Signal\"[1:8]",
            "col(B)*2",
            "wcol(\"B\")",
        ] {
            assert!(referred(t.as_bytes(), b"Sheet1", b"B"), "{t}");
        }
        for t in [
            "[Book1]Sheet1!A",
            "Sheet1!BB[1]",
            "col(AB)",
            "B",
            "Sheet1! then B",
        ] {
            assert!(!referred(t.as_bytes(), b"Sheet1", b"B"), "{t}");
        }
        assert!(names_dataset(b"x Book1_B y", b"book1_b", true));
        assert!(!names_dataset(b"Book1_B@2", b"Book1_B", true));
        assert!(!names_dataset(b"Book1_BB", b"Book1_B", true));
    }
}
