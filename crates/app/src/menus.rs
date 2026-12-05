//! What the native menu bar does in a window: the Edit, View and File items the platform asks
//! about (enabled, title, check mark) and carries out, and where typed text goes. A text field
//! being typed into takes Undo, Cut, Copy, Paste and Select All; otherwise they act on the
//! worksheet selection and the undo history.

use crate::rows::Kind;
use crate::selection::Selection;
use crate::table;
use crate::textedit::TextEdit;
use crate::view::Viewer;
use ordinate_model::Window;
use ordinate_platform_mac::{Action, MenuState, Performed};
use ordinate_scene::{Color, Rect, TextMetrics};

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
    /// The field being typed into: a start value of a fit, or an axis field.
    pub fn field(&self) -> Option<&TextEdit> {
        match (&self.param_edit, &self.editing) {
            (Some(p), _) => Some(&p.edit),
            (None, Some(e)) => Some(&e.edit),
            (None, None) => None,
        }
    }

    pub fn field_mut(&mut self) -> Option<&mut TextEdit> {
        match (&mut self.param_edit, &mut self.editing) {
            (Some(p), _) => Some(&mut p.edit),
            (None, Some(e)) => Some(&mut e.edit),
            (None, None) => None,
        }
    }

    /// Where the caret of the open field is on screen (where a composition starts), for the
    /// input methods' candidate window. `None` when no field has the keyboard.
    pub fn caret_box(&mut self) -> Option<Rect> {
        let (b, e) = if let Some(p) = self.param_edit.clone() {
            (self.param_field()?, p.edit)
        } else {
            let e = self.editing.clone()?;
            (self.editing_box()?, e.edit)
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
    fn focused_sheet(&mut self) -> Option<(usize, usize)> {
        let views = self.pane_views();
        let v = views.into_iter().find(|v| v.focused)?;
        let (key, sheet, _) = v.grid?;
        Some((key.book, sheet))
    }

    /// The tree row of the workbook or matrix called `name`.
    fn book_row(&self, name: &str) -> Option<usize> {
        (0..self.rows.len()).find(|&r| {
            matches!(self.rows[r].kind, Kind::Workbook | Kind::Matrix)
                && match self.window(r) {
                    Some(Window::Workbook(b)) => b.name == name,
                    Some(Window::Matrix(m)) => m.name == name,
                    _ => false,
                }
        })
    }

    /// The selected worksheet rows as tab-separated values, and how many rows.
    pub fn selected_rows_text(&self) -> Option<(String, usize)> {
        let Selection::Rows { book, sheet, rows } = &self.sel else {
            return None;
        };
        let w = self.window(self.book_row(book)?)?;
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
            Action::Cut => on(typed_selection),
            Action::Copy => on(match field {
                Some(_) => typed_selection,
                None => matches!(self.sel, Selection::Rows { .. }),
            }),
            Action::Paste => on(field.is_some()),
            Action::SelectAll => on(field.is_some() || self.focused_sheet().is_some()),
            Action::ToggleInspector => titled(
                true,
                if self.inspector {
                    "Hide Inspector"
                } else {
                    "Show Inspector"
                },
            ),
            Action::FitPage | Action::ZoomIn | Action::ZoomOut => on(self.graph_in_focus()),
            Action::CloseTab => {
                if self.ws.focused().current().is_some() {
                    titled(true, "Close Tab")
                } else {
                    titled(true, "Close Window")
                }
            }
        }
    }

    /// Carries out a menu item's `action`.
    pub fn act(&mut self, action: Action, pasted: Option<&str>) -> Performed {
        let mut done = Performed::redraw();
        match action {
            Action::Undo => match self.field_mut() {
                Some(e) => e.revert(),
                None => self.undo(false),
            },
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
                } else if let Some((text, n)) = self.selected_rows_text() {
                    done.copied = Some(text);
                    self.flash = Some(format!(
                        "Copied {n} row{} as tab-separated values",
                        if n == 1 { "" } else { "s" }
                    ));
                }
            }
            Action::Paste => {
                let text = one_line(pasted.unwrap_or_default()).to_string();
                match self.field_mut() {
                    Some(e) => e.insert(&text),
                    None => return Performed::NOTHING,
                }
            }
            Action::SelectAll => {
                if let Some(e) = self.field_mut() {
                    e.key("", crate::textedit::KEY_A, false, true);
                } else if let Some((book, sheet)) = self.focused_sheet()
                    && let Some(t) = self.window(book).and_then(|w| table::of_window(w, sheet))
                {
                    self.sel = if t.rows == 0 {
                        Selection::None
                    } else {
                        Selection::Rows {
                            book: t.book,
                            sheet: t.sheet,
                            rows: (0..t.rows).collect(),
                        }
                    };
                    self.anchor = Some(0);
                    self.follow_selection();
                }
            }
            Action::ToggleInspector => self.inspector = !self.inspector,
            Action::FitPage => self.fit_focused(),
            Action::ZoomIn | Action::ZoomOut => {
                let views = self.pane_views();
                if let Some(v) = views.iter().find(|v| v.focused) {
                    let b = v.parts.body;
                    let mid = ordinate_scene::Point {
                        x: b.x + b.width / 2.0,
                        y: b.y + b.height / 2.0,
                    };
                    let f = if action == Action::ZoomIn { 1.25 } else { 0.8 };
                    self.zoom_at(mid, f);
                }
            }
            Action::CloseTab => {
                if self.ws.focused().current().is_some() {
                    let f = self.ws.focus;
                    let a = self.ws.focused().active;
                    self.ws.close_tab(f, a);
                } else {
                    done.close_window = true;
                }
            }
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
