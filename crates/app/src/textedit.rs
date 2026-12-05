//! One line of editable text, drawn by the app: the characters, a caret and a selection.
//! Pure; keys arrive as the platform's key codes and characters.

pub const KEY_A: u16 = 0;
pub const KEY_RETURN: u16 = 36;
pub const KEY_TAB: u16 = 48;
pub const KEY_BACKSPACE: u16 = 51;
pub const KEY_ESC: u16 = 53;
pub const KEY_ENTER: u16 = 76;
pub const KEY_HOME: u16 = 115;
pub const KEY_DELETE: u16 = 117;
pub const KEY_END: u16 = 119;
pub const KEY_LEFT: u16 = 123;
pub const KEY_RIGHT: u16 = 124;

/// What a key did to the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The text or caret changed (or nothing happened).
    Edited,
    /// Return or Enter: apply the text.
    Commit,
    /// Tab (forward) or Shift-Tab: apply and move to the next field.
    Next {
        back: bool,
    },
    Cancel,
    /// Not a key the field handles.
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub text: String,
    /// Caret position in characters.
    pub caret: usize,
    /// The other end of the selection, when there is one.
    pub anchor: Option<usize>,
    /// The text the field started with, for Cmd-Z inside the field.
    pub original: String,
}

impl TextEdit {
    /// Starts editing `text` with all of it selected, as a field entered with a click or Tab.
    pub fn new(text: &str) -> TextEdit {
        let n = text.chars().count();
        TextEdit {
            text: text.to_string(),
            caret: n,
            anchor: (n > 0).then_some(0),
            original: text.to_string(),
        }
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// The selected character range, if any.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.caret).then(|| (a.min(self.caret), a.max(self.caret)))
    }

    fn byte(&self, ch: usize) -> usize {
        self.text
            .char_indices()
            .nth(ch)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        self.caret = a;
        self.anchor = None;
        true
    }

    pub fn insert(&mut self, s: &str) {
        self.delete_selection();
        // One line: a pasted newline or a control character never enters the field.
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        let b = self.byte(self.caret);
        self.text.insert_str(b, &clean);
        self.caret += clean.chars().count();
    }

    /// Moves the caret, extending the selection with `shift`.
    fn go(&mut self, to: usize, shift: bool) {
        if shift {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
        self.caret = to.min(self.len());
    }

    /// Caret position for a click `x` points into the text, given each prefix's width.
    pub fn place(&mut self, x: f64, width_of: &dyn Fn(&str) -> f64) {
        let mut best = (0usize, f64::MAX);
        for i in 0..=self.len() {
            let prefix: String = self.text.chars().take(i).collect();
            let d = (width_of(&prefix) - x).abs();
            if d < best.1 {
                best = (i, d);
            }
        }
        self.caret = best.0;
        self.anchor = None;
    }

    /// Handles a key: `text` is what it typed, `key` the hardware code.
    pub fn key(&mut self, text: &str, key: u16, shift: bool, cmd: bool) -> Outcome {
        match key {
            KEY_RETURN | KEY_ENTER => return Outcome::Commit,
            KEY_TAB => return Outcome::Next { back: shift },
            KEY_ESC => return Outcome::Cancel,
            KEY_BACKSPACE => {
                if !self.delete_selection() && self.caret > 0 {
                    let from = if cmd { 0 } else { self.caret - 1 };
                    let (a, b) = (self.byte(from), self.byte(self.caret));
                    self.text.replace_range(a..b, "");
                    self.caret = from;
                }
            }
            KEY_DELETE => {
                if !self.delete_selection() && self.caret < self.len() {
                    let (a, b) = (self.byte(self.caret), self.byte(self.caret + 1));
                    self.text.replace_range(a..b, "");
                }
            }
            KEY_LEFT => {
                let to = match (cmd, self.selection()) {
                    (true, _) => 0,
                    (false, Some((a, _))) if !shift => a,
                    _ => self.caret.saturating_sub(1),
                };
                self.go(to, shift);
            }
            KEY_RIGHT => {
                let to = match (cmd, self.selection()) {
                    (true, _) => self.len(),
                    (false, Some((_, b))) if !shift => b,
                    _ => self.caret + 1,
                };
                self.go(to, shift);
            }
            KEY_HOME => self.go(0, shift),
            KEY_END => self.go(self.len(), shift),
            KEY_A if cmd => {
                self.anchor = Some(0);
                self.caret = self.len();
            }
            _ if cmd => return Outcome::Ignored,
            _ if !text.is_empty() && !text.chars().all(char::is_control) => self.insert(text),
            _ => return Outcome::Ignored,
        }
        Outcome::Edited
    }

    /// Back to the text the field started with (Cmd-Z inside a field).
    pub fn revert(&mut self) {
        *self = TextEdit::new(&self.original.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_initial_selection() {
        let mut t = TextEdit::new("600");
        assert_eq!(t.selection(), Some((0, 3)));
        t.key("1", 18, false, false);
        t.key("2", 19, false, false);
        assert_eq!(t.text, "12");
        assert_eq!(t.key("", KEY_RETURN, false, false), Outcome::Commit);
    }

    #[test]
    fn caret_moves_and_deletes_by_character() {
        let mut t = TextEdit::new("\u{3bc}m (s)");
        t.key("", KEY_LEFT, false, false);
        assert_eq!(t.caret, 0);
        t.key("", KEY_RIGHT, false, false);
        t.key("", KEY_DELETE, false, false);
        assert_eq!(t.text, "\u{3bc} (s)");
        t.key("", KEY_BACKSPACE, false, false);
        assert_eq!(t.text, " (s)");
        t.key("", KEY_END, false, false);
        t.key("", KEY_LEFT, true, false);
        t.key("", KEY_LEFT, true, false);
        assert_eq!(t.selection(), Some((2, 4)));
        t.insert("ms)");
        assert_eq!(t.text, " (ms)");
        t.insert("\nx");
        assert_eq!(t.text, " (ms)x");
        t.key("", KEY_LEFT, false, false);
        t.key("", KEY_BACKSPACE, false, true);
        assert_eq!(t.text, "x");
        t.revert();
        assert_eq!(t.text, "\u{3bc}m (s)");
        assert_eq!(t.key("z", 6, false, true), Outcome::Ignored);
        assert_eq!(
            t.key("", KEY_TAB, true, false),
            Outcome::Next { back: true }
        );
    }

    #[test]
    fn a_click_puts_the_caret_between_characters() {
        let mut t = TextEdit::new("abcd");
        t.place(21.0, &|s| s.chars().count() as f64 * 10.0);
        assert_eq!((t.caret, t.anchor), (2, None));
    }
}
