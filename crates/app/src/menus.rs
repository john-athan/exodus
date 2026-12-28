//! What the native menu bar does in a window: the Edit, View and File items the platform asks
//! about (enabled, title, check mark) and carries out, and where typed text goes. A text field
//! being typed into takes Undo, Cut, Copy, Paste and Select All; otherwise they act on the
//! worksheet selection and the undo history.

use crate::platform::{Action, MenuState, Performed};
use crate::rows::Kind;
use crate::selection::Selection;
use crate::table;
use crate::textedit::TextEdit;
use crate::treeedit::TreeCmd;
use crate::view::Viewer;
use exodus_model::Window;
use exodus_scene::{Color, Rect, TextMetrics};

fn on(enabled: bool) -> MenuState {
    MenuState {
        enabled,
        ..MenuState::default()
    }
}

fn titled(enabled: bool, title: impl Into<String>) -> MenuState {
    MenuState {
        enabled,
        title: Some(title.into()),
        checked: false,
    }
}

/// The first line of pasted text: a field holds one line.
fn one_line(s: &str) -> &str {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

impl Viewer {
    /// The field being typed into: a start value of a fit, an axis field, a worksheet cell or
    /// column field.
    pub fn field(&self) -> Option<&TextEdit> {
        if self.search.focused {
            return Some(&self.search.edit);
        }
        if let Some((_, e)) = &self.curves.edit {
            return Some(e);
        }
        if let Some(e) = self.find_field() {
            return Some(e);
        }
        if let Some(f) = &self.tree.rename {
            return Some(&f.edit);
        }
        if let Some(f) = &self.tree.note {
            return Some(&f.edit);
        }
        if let Some(e) = &self.style.edit {
            return Some(&e.edit);
        }
        match (
            &self.param_edit,
            &self.formula_edit,
            &self.editing,
            &self.cell_edit,
        ) {
            (Some(p), _, _, _) => Some(&p.edit),
            (None, Some(f), _, _) => Some(&f.edit),
            (None, None, Some(e), _) => Some(&e.edit),
            (None, None, None, Some(c)) => Some(&c.edit),
            (None, None, None, None) => self.form_field(),
        }
    }

    pub fn field_mut(&mut self) -> Option<&mut TextEdit> {
        if self.search.focused {
            return Some(&mut self.search.edit);
        }
        if self.curves.edit.is_some() {
            return self.curves.edit.as_mut().map(|(_, e)| e);
        }
        if self.find_field().is_some() {
            return self.find_field_mut();
        }
        if let Some(f) = self.tree.rename.as_mut() {
            return Some(&mut f.edit);
        }
        if let Some(f) = self.tree.note.as_mut() {
            return Some(&mut f.edit);
        }
        if let Some(e) = self.style.edit.as_mut() {
            return Some(&mut e.edit);
        }
        if let Some(e) = self.analysis.edit.as_mut() {
            return Some(e);
        }
        if let Some(p) = self.param_edit.as_mut() {
            return Some(&mut p.edit);
        }
        if let Some(f) = self.formula_edit.as_mut() {
            return Some(&mut f.edit);
        }
        if let Some(e) = self.editing.as_mut() {
            return Some(&mut e.edit);
        }
        if let Some(c) = self.cell_edit.as_mut() {
            return Some(&mut c.edit);
        }
        self.set_values
            .as_mut()
            .map(|f| &mut f.fields[f.focus as usize])
    }

    /// Where the caret of the open field is on screen (where a composition starts), for the
    /// input methods' candidate window. `None` when no field has the keyboard.
    pub fn caret_box(&mut self) -> Option<Rect> {
        let (b, e) = if self.search.focused {
            (self.search_field_box(), self.search.edit.clone())
        } else if let Some(e) = self.find_field().cloned() {
            (self.find_field_box()?, e)
        } else if let Some(e) = self.analysis.edit.clone() {
            (self.analysis.edit_at?, e)
        } else if let Some((n, e)) = self.curves.edit.clone() {
            (self.curves.rect(&n)?, e)
        } else if let Some(s) = self.style.edit.clone() {
            (self.style_field_box()?, s.edit)
        } else if let Some(p) = self.param_edit.clone() {
            (self.param_field()?, p.edit)
        } else if let Some(f) = self.formula_edit.clone() {
            (self.formula_field()?, f.edit)
        } else if let Some(e) = self.editing.clone() {
            (self.editing_box()?, e.edit)
        } else if let Some(c) = self.cell_edit.clone() {
            (self.cell_edit_box()?, c.edit)
        } else if self.set_values.is_some() {
            (self.form_field_box()?, self.form_field()?.clone())
        } else {
            // A cell selected in the focused grid takes typing (and input methods) too: the
            // first key starts editing it.
            let (b, s, sel) = self.cells_in_focus()?;
            let c = self.cell_box(b, s, sel.cursor)?;
            return Some(Rect {
                x: c.x + 9.0,
                width: 1.0,
                ..c
            });
        };
        let x0 = b.x + 9.0 - self.edit_scroll(&e, b.width - 18.0);
        let (shown, caret, marked) = e.shown();
        let at = marked.map_or(caret, |m| m.start);
        let prefix: String = shown.chars().take(at).collect();
        let x = x0
            + self
                .ui
                .width(&crate::paint::sans(&prefix, 13.0, false, Color::BLACK));
        Some(Rect {
            x: x.round(),
            y: b.y,
            width: 1.0,
            height: b.height,
        })
    }

    /// The tree row and sheet of the grid in the focused pane, if it shows one.
    pub(crate) fn focused_sheet(&mut self) -> Option<(usize, usize)> {
        let views = self.pane_views();
        let v = views.into_iter().find(|v| v.focused)?;
        let (key, sheet, _) = v.grid?;
        Some((key.book, sheet))
    }

    /// Whether a paste would go into a worksheet: cells or rows of one are selected.
    fn sheet_paste_target(&self) -> bool {
        match &self.sel {
            Selection::Cells { .. } => true,
            Selection::Rows { book, .. } => {
                matches!(
                    self.row_of(*book).and_then(|r| self.window(r)),
                    Some(Window::Workbook(_))
                )
            }
            _ => false,
        }
    }

    /// The selected worksheet rows as tab-separated values, and how many rows.
    pub fn selected_rows_text(&self) -> Option<(String, usize)> {
        let Selection::Rows { book, sheet, rows } = &self.sel else {
            return None;
        };
        let w = self.window(self.row_of(*book)?)?;
        let s = table::sheet_index(w, sheet);
        Some((table::tsv(w, s, rows.iter().copied()), rows.len()))
    }

    fn graph_in_focus(&self) -> bool {
        self.ws
            .focused()
            .current()
            .is_some_and(|t| self.rows[t].kind == Kind::Graph)
    }

    /// How the menu item of `action` shows now.
    pub fn menu_item(&mut self, action: Action) -> MenuState {
        // A sheet over the window waits for its answer, as AppKit's sheets do.
        if self.save.sheet.is_some()
            || self.export_open()
            || self.import_open()
            || self.studio.guide
        {
            return MenuState::default();
        }
        let field = self.field().cloned();
        let typed_selection = field.as_ref().is_some_and(|e| e.selection().is_some());
        match action {
            Action::Undo => match (&field, self.history.undo_label()) {
                (Some(e), _) => titled(e.text != e.original, "Undo Typing"),
                (None, Some(l)) => titled(true, format!("Undo {l}")),
                (None, None) => titled(false, "Undo"),
            },
            Action::Redo => match (&field, self.history.redo_label()) {
                (None, Some(l)) => titled(true, format!("Redo {l}")),
                _ => titled(false, "Redo"),
            },
            Action::Cut => on(match field {
                Some(_) => typed_selection,
                None => matches!(self.sel, Selection::Cells { .. }),
            }),
            Action::Copy => on(match field {
                Some(_) => typed_selection,
                None => matches!(self.sel, Selection::Rows { .. } | Selection::Cells { .. }),
            }),
            Action::Paste => on(field.is_some() || self.sheet_paste_target()),
            Action::SelectAll => on(field.is_some() || self.focused_sheet().is_some()),
            Action::ToggleInspector => titled(
                true,
                if self.chrome().inspector.is_some() {
                    "Hide Inspector"
                } else {
                    "Show Inspector"
                },
            ),
            Action::ExportGraph | Action::CopyGraph => on(self.graph_page_ready()),
            Action::FitPage | Action::ZoomIn | Action::ZoomOut => on(self.graph_in_focus()),
            Action::CloseTab => {
                if self.ws.focused().current().is_some() {
                    titled(true, "Close Tab")
                } else {
                    titled(true, "Close Window")
                }
            }
            Action::Plot => on(self.can_plot()),
            Action::AddText
            | Action::DrawLine
            | Action::DrawArrow
            | Action::DrawRectangle
            | Action::DrawEllipse
            | Action::LayerAndPage => on(self.graph_in_focus() && self.is_idle_for_keys()),
            Action::Find => on(true),
            Action::ExportCsv
            | Action::ExportTsv
            | Action::CopyWithLabels
            | Action::SortAscending
            | Action::SortDescending
            | Action::FindInSheet
            | Action::GoToRow
            | Action::Mask
            | Action::Unmask
            | Action::FillDown
            | Action::FillSeries
            | Action::RemoveDuplicates
            | Action::Transpose => self.tool_menu_item(action),
            Action::InsertSheet => on(field.is_none() && self.focused_sheet().is_some()),
            Action::Describe | Action::Compare | Action::Quality => {
                on(self.cells_in_focus().is_some())
            }
            Action::Process => on(self.can_open_curves(false)),
            Action::Peaks => on(self.can_open_curves(true)),
            Action::NewWorkbook | Action::NewFolder | Action::NewNote => {
                on(field.is_none() && self.save.doc.is_some())
            }
            Action::Rename | Action::DeleteItem => {
                on(field.is_none() && self.save.doc.is_some() && self.tree_subject().is_some())
            }
            Action::Duplicate => on(field.is_none()
                && self.save.doc.is_some()
                && self
                    .tree_subject()
                    .is_some_and(|r| matches!(self.rows[r].kind, Kind::Workbook | Kind::Graph))),
            Action::Save | Action::SaveAs => on(self.save.doc.is_some()),
        }
    }

    /// Closes the focused pane's tab (Cmd-W, Close Tab). A cell field whose grid goes with it
    /// cannot stay open: what it holds is stored when the cell takes it, else dropped with a
    /// note in the status bar that lasts until the next edit (`commit_or_drop`), never silently.
    pub fn close_focused_tab(&mut self) {
        let f = self.ws.focus;
        let a = self.ws.focused().active;
        self.close_tab_at(f, a);
    }

    /// Closes tab `idx` of `pane` the way Close Tab does.
    pub(crate) fn close_tab_at(&mut self, pane: crate::split::PaneId, idx: usize) {
        self.ws.close_tab(pane, idx);
        if let Some(b) = self.cell_edit.as_ref().map(|e| e.book_row)
            && !self
                .pane_views()
                .iter()
                .any(|v| v.grid.as_ref().is_some_and(|(k, _, _)| k.book == b))
        {
            self.commit_or_drop();
        }
    }

    /// Carries out a menu item's `action`.
    pub fn act(&mut self, action: Action, pasted: Option<&str>) -> Performed {
        if self.save.sheet.is_some()
            || self.export_open()
            || self.import_open()
            || self.studio.guide
        {
            return Performed::NOTHING;
        }
        // As with a key: what the last worksheet command said is stale now (a menu Undo of a
        // column delete must not keep saying "Cmd-Z brings it back").
        self.sheet_warning = None;
        // What is typed into a name or a note is kept before the file is written.
        if matches!(action, Action::Save | Action::SaveAs) {
            self.commit_name();
            self.commit_note();
            // The file is written with what the fields held.
            self.tree_wait();
        }
        let mut done = Performed::redraw();
        // Another menu command closes the plot strip: the strip shows the data as they are.
        if action != Action::Plot {
            self.newgraph.strip = None;
        }
        match action {
            Action::Undo => {
                // Undo Typing reverts the open field; a cell's question about the text typed
                // before goes with that text.
                let cell = self.param_edit.is_none()
                    && self.formula_edit.is_none()
                    && self.editing.is_none();
                match self.cell_edit.as_mut() {
                    Some(c) if cell => c.revert(),
                    _ => match self.field_mut() {
                        Some(e) => e.revert(),
                        None => self.undo(false),
                    },
                }
            }
            Action::Redo => {
                if self.field().is_none() {
                    self.undo(true);
                }
            }
            Action::Cut | Action::Copy => {
                if let Some(e) = self.field_mut() {
                    let Some((a, b)) = e.selection() else {
                        return Performed::NOTHING;
                    };
                    done.copied = Some(e.text.chars().skip(a).take(b - a).collect());
                    if action == Action::Cut {
                        e.insert("");
                    }
                } else if let Some((text, what)) = self.copy_cells() {
                    done.copied = Some(text);
                    let hidden = self.hidden_taken();
                    if action == Action::Cut {
                        self.clear_cells();
                        self.flash = Some(format!("Cut {what}{hidden}"));
                    } else {
                        self.flash = Some(format!("Copied {what} as tab-separated values{hidden}"));
                    }
                } else if action == Action::Cut {
                    return Performed::NOTHING;
                } else if let Some((text, n)) = self.selected_rows_text() {
                    done.copied = Some(text);
                    self.flash = Some(format!(
                        "Copied {n} row{} as tab-separated values",
                        if n == 1 { "" } else { "s" }
                    ));
                }
            }
            Action::Paste => {
                if self.field().is_none() {
                    if !self.sheet_paste_target() {
                        return Performed::NOTHING;
                    }
                    self.paste_cells(pasted.unwrap_or_default());
                    self.follow_selection();
                    return done;
                }
                let text = one_line(pasted.unwrap_or_default()).to_string();
                if let Some(e) = self.field_mut() {
                    e.insert(&text);
                }
            }
            Action::SelectAll => {
                if let Some(e) = self.field_mut() {
                    e.key("", crate::textedit::KEY_A, false, true);
                } else if let Some((book, sheet)) = self.focused_sheet()
                    && let Some(t) = self.window(book).and_then(|w| table::of_window(w, sheet))
                {
                    if t.editable {
                        // A worksheet: every cell, as a range (cheap however long the sheet).
                        if t.rows == 0 || t.heads.is_empty() {
                            self.sel = Selection::None;
                        } else {
                            let mut g = crate::gridsel::GridSel::cell(0, 0);
                            g.cursor = crate::gridsel::Pos {
                                row: t.rows - 1,
                                col: t.heads.len() - 1,
                            };
                            self.sel = Selection::Cells {
                                book_row: book,
                                book: t.book_id,
                                sheet: t.sheet,
                                grid: g,
                            };
                        }
                        return done;
                    }
                    self.sel = if t.rows == 0 {
                        Selection::None
                    } else {
                        Selection::Rows {
                            book: t.book_id,
                            sheet: t.sheet,
                            rows: (0..t.rows).collect(),
                        }
                    };
                    self.anchor = Some(0);
                    self.follow_selection();
                }
            }
            Action::ToggleInspector => self.toggle_inspector(),
            Action::ExportGraph => self.open_export(),
            Action::CopyGraph => done.copied_data = self.copy_graph(),
            Action::FitPage => self.fit_focused(),
            Action::ZoomIn | Action::ZoomOut => {
                let views = self.pane_views();
                if let Some(v) = views.iter().find(|v| v.focused) {
                    let b = v.parts.body;
                    let mid = exodus_scene::Point {
                        x: b.x + b.width / 2.0,
                        y: b.y + b.height / 2.0,
                    };
                    let f = if action == Action::ZoomIn { 1.25 } else { 0.8 };
                    self.zoom_at(mid, f);
                }
            }
            Action::CloseTab => {
                if self.ws.focused().current().is_some() {
                    self.close_focused_tab();
                } else {
                    done.close_window = true;
                }
            }
            Action::Plot => self.begin_plot(),
            Action::AddText => self.begin_add_text(),
            Action::DrawLine => self.draw_tool(crate::shapes::Tool::Line),
            Action::DrawArrow => self.draw_tool(crate::shapes::Tool::Arrow),
            Action::DrawRectangle => self.draw_tool(crate::shapes::Tool::Rectangle),
            Action::DrawEllipse => self.draw_tool(crate::shapes::Tool::Ellipse),
            Action::LayerAndPage => self.select_layer(),
            Action::Find => self.search_open(),
            Action::ExportCsv => self.begin_export_sheet(crate::sheetexport::Sep::Comma),
            Action::ExportTsv => self.begin_export_sheet(crate::sheetexport::Sep::Tab),
            Action::CopyWithLabels => done.copied = self.copy_with_labels(),
            Action::FindInSheet => self.open_find(crate::sheetfind::Mode::Find),
            Action::GoToRow => self.open_find(crate::sheetfind::Mode::Row),
            Action::Mask => self.mask_selection(true),
            Action::FillDown => self.fill(crate::sheetfill::Fill::Down),
            Action::FillSeries => self.fill(crate::sheetfill::Fill::Series),
            Action::RemoveDuplicates => self.remove_duplicate_rows(),
            Action::Transpose => self.transpose_sheet(),
            Action::InsertSheet => {
                if let Some((book, _)) = self.focused_sheet() {
                    self.insert_sheet(book);
                }
            }
            Action::Unmask => self.mask_selection(false),
            Action::SortAscending => self.sort_selection(false),
            Action::SortDescending => self.sort_selection(true),
            Action::Describe => self.open_analysis(crate::analysisview::Tab::Describe),
            Action::Compare => self.open_analysis(crate::analysisview::Tab::Compare),
            Action::Quality => self.open_analysis(crate::analysisview::Tab::Quality),
            Action::Process => self.open_curves(false),
            Action::Peaks => self.open_curves(true),
            Action::NewWorkbook => self.tree_command(TreeCmd::NewBook(self.new_in())),
            Action::NewFolder => self.tree_command(TreeCmd::NewFolder(self.new_in())),
            Action::NewNote => self.tree_command(TreeCmd::NewNote(self.new_in())),
            Action::Rename | Action::Duplicate | Action::DeleteItem => {
                if let Some(row) = self.tree_subject() {
                    self.tree_command(match action {
                        Action::Rename => TreeCmd::Rename(row),
                        Action::Duplicate => TreeCmd::Duplicate(row),
                        _ => TreeCmd::Delete(row),
                    });
                }
            }
            Action::Save => self.save_document(false),
            Action::SaveAs => self.save_as(false),
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::one_line;

    #[test]
    fn a_paste_into_a_field_takes_one_line() {
        assert_eq!(one_line("1.5\n2.5\n"), "1.5");
        assert_eq!(one_line("\n  Time (s)\r\n"), "Time (s)");
        assert_eq!(one_line(""), "");
    }
}
