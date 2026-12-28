//! Renaming a column's short name in its header: double click on the header, or Rename Column
//! in its menu. The rename is a structural step (`TreeEdit::ColumnName`): the file is changed
//! at once, as one undo step, and everything that names the column follows or the rename is
//! refused with the reason.

use crate::layout::{self, Grid};
use crate::sheetview::{CellEdit, Target};
use crate::textedit::TextEdit;
use crate::view::Viewer;
use exodus_opj::TreeEdit;
use exodus_scene::Rect;

/// The header cell of column `col` of grid `g`.
pub fn head_rect(g: &Grid, col: usize, sx: f64) -> Rect {
    let c = g.cell_rect(0, col, sx, 0.0);
    Rect {
        x: c.x,
        y: g.head.y,
        width: c.width,
        height: g.head.height,
    }
}

/// The field a column's name is typed in: the top of its header cell.
pub fn field_rect(g: &Grid, col: usize, sx: f64) -> Rect {
    let h = head_rect(g, col, sx);
    Rect {
        x: h.x + 2.0,
        y: h.y + 1.0,
        width: h.width - 4.0,
        height: layout::GRID_ROW.min(h.height) - 1.0,
    }
}

impl Viewer {
    /// Starts typing the short name of column `col`.
    pub fn begin_column_name(&mut self, book_row: usize, sheet: usize, col: usize) {
        if self.cell_edit.is_some() {
            self.commit_or_drop();
        }
        if self.save.doc.is_none() {
            self.sheet_warning =
                Some("This project has no file behind it, so its columns keep their names".into());
            return;
        }
        let Some(name) = self
            .worksheet(book_row, sheet)
            .and_then(|ws| ws.columns.get(col))
            .map(|c| c.name.clone())
        else {
            return;
        };
        self.context_menu = None;
        self.cell_edit = Some(CellEdit {
            book_row,
            sheet,
            target: Target::ColumnName(col),
            edit: TextEdit::new(&name),
            confirm: None,
            refusal: None,
        });
    }

    /// Writes the typed name; a refused one stays in its field with the reason.
    pub(crate) fn commit_column_name(&mut self, e: CellEdit, col: usize) -> bool {
        let text = e.edit.text.trim().to_string();
        let Some(column) = self
            .worksheet(e.book_row, e.sheet)
            .and_then(|ws| ws.columns.get(col))
            .map(|c| c.name.clone())
        else {
            self.cell_edit = None;
            return true;
        };
        self.cell_edit = None;
        if text == column {
            return true;
        }
        let op = TreeEdit::ColumnName {
            book: self.window_id(e.book_row),
            sheet: e.sheet,
            column: column.clone(),
            name: text,
        };
        let refused = std::rc::Rc::new(std::cell::Cell::new(false));
        let told = refused.clone();
        self.restructure_then(op, &format!("Rename column {column}"), move |v, done| {
            if !done {
                let mut e = e;
                e.refusal = v.sheet_warning.clone();
                v.cell_edit = Some(e);
                told.set(true);
            }
        });
        !refused.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{ColumnRef, Project, Window};
    use exodus_plot::ProjectData;
    use std::collections::BTreeMap;

    /// Every graph of the project as drawn.
    fn drawn(p: &Project) -> Vec<String> {
        let data = ProjectData::from_project(p);
        p.root
            .all_windows()
            .into_iter()
            .filter_map(|w| match w {
                Window::Graph(g) => Some(
                    exodus_plot::layout_with_warnings(g, &data, &exodus_scene::ApproxMetrics)
                        .map_or_else(|e| format!("{e:?}"), |l| format!("{:?}", l.scene)),
                ),
                _ => None,
            })
            .collect()
    }

    /// Up to three plotted columns of the project, each of another sheet or name.
    fn plotted(p: &Project) -> Vec<ColumnRef> {
        let mut out: Vec<ColumnRef> = Vec::new();
        for w in p.root.all_windows() {
            let Window::Graph(g) = w else { continue };
            for r in g.layers.iter().flat_map(|l| &l.plots).map(|p| &p.y) {
                if out.len() < 3 && !out.contains(r) && !r.book_id.is_none() {
                    out.push(r.clone());
                }
            }
        }
        out
    }

    /// Over the corpus: a renamed plotted column leaves every graph drawn as before (the new
    /// name stands where the old one was shown), or the rename is refused.
    #[test]
    fn graphs_draw_the_same_after_a_column_rename_over_the_corpus() {
        let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .expect("corpus")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                }) && p.metadata().is_ok_and(|m| m.len() <= 4_000_000)
            })
            .collect();
        files.sort();
        let (mut renamed, mut same, mut shown) = (0, 0, 0);
        let mut refused = BTreeMap::<String, usize>::new();
        let mut wrong = Vec::new();
        for f in &files {
            let Ok(bytes) = std::fs::read(f) else {
                continue;
            };
            let file = f.file_name().unwrap().to_string_lossy().into_owned();
            let open = || {
                Viewer::load_bytes(&file, bytes.clone()).map(|(mut v, b)| {
                    v.finish_open(std::env::temp_dir().join(&file), b);
                    v
                })
            };
            let Ok(first) = open() else { continue };
            for r in plotted(&first.project) {
                let Some(Window::Workbook(b)) = first.project.root.window(r.book_id) else {
                    continue;
                };
                let Some(sheet) = b.sheets.iter().position(|s| s.name == r.sheet) else {
                    continue;
                };
                let taken: Vec<&str> = b.sheets[sheet]
                    .columns
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect();
                // As long as the old name, so that a label that shows it keeps its place.
                let Some(name) = "QZKXVHNRS"
                    .chars()
                    .map(|c| c.to_string().repeat(r.column.len().clamp(1, 11)))
                    .find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n)))
                else {
                    continue;
                };
                let mut v = open().expect("opened before");
                let before = drawn(&v.project);
                let op = TreeEdit::ColumnName {
                    book: r.book_id,
                    sheet,
                    column: r.column.clone(),
                    name: name.clone(),
                };
                if !v.restructure(op, "Rename column") {
                    let why = v.sheet_warning.clone().unwrap_or_default();
                    let why = why.split(" is named by ").nth(1).map_or(why.clone(), |w| {
                        format!(
                            "named by {}",
                            w.split([' ', ',']).take(3).collect::<Vec<_>>().join(" ")
                        )
                    });
                    *refused.entry(why).or_default() += 1;
                    continue;
                }
                renamed += 1;
                let after = drawn(&v.project);
                if after == before {
                    same += 1;
                } else if after.len() == before.len()
                    && before
                        .iter()
                        .zip(&after)
                        .all(|(a, b)| a == b || (b.contains(&name) && a.len() == b.len()))
                {
                    shown += 1;
                } else {
                    wrong.push(format!("{file}: {} of {}", r.column, r.book));
                }
            }
        }
        eprintln!("renamed {renamed}: {same} drawn alike, {shown} show the new name");
        eprintln!("refused: {refused:#?}");
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
        assert!(renamed > 0);
    }
}
