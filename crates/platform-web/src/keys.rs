//! Keyboard shortcuts on a page. The menu's key equivalents are matched here, before the app
//! sees a key, and the page calls `preventDefault` only for a shortcut the app took: the
//! browser keeps every key the app does not use, and always keeps the ones that open, close
//! and move between its own tabs and windows.

use exodus_shell::menu::{Item, cmd, menu_bar};
use exodus_shell::{Action, Modifiers};

/// What a key equivalent asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accel {
    Action(Action),
    /// File > Open...: the page's file picker.
    Open,
}

/// Keys the browser owns (close tab, new tab, new window, reload, address bar, quit): never
/// taken, whatever the menu says.
const BROWSERS: [&str; 6] = ["w", "t", "n", "r", "l", "q"];

/// The command a key equivalent stands for: `ch` is the key's character without shift
/// (`"s"`, `"="`, `"0"`), `mods` what is held (Control and Command both arrive as `cmd`).
/// Copy, Cut and Paste are left to the page's clipboard events, which are the only way to
/// reach the system clipboard without asking the person for permission.
pub fn accelerator(ch: &str, mods: Modifiers) -> Option<Accel> {
    if !mods.cmd || mods.ctrl || BROWSERS.contains(&ch) {
        return None;
    }
    for menu in menu_bar("Exodus") {
        for item in &menu.items {
            let (key, accel) = match item {
                Item::App {
                    action,
                    key: Some(k),
                    ..
                } if !matches!(action, Action::Copy | Action::Cut | Action::Paste) => {
                    (*k, Accel::Action(*action))
                }
                Item::Open => match cmd("o") {
                    Some(k) => (k, Accel::Open),
                    None => continue,
                },
                _ => continue,
            };
            if key.key == ch && key.cmd && key.shift == mods.shift && key.alt == mods.alt {
                return Some(accel);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(shift: bool, alt: bool) -> Modifiers {
        Modifiers {
            shift,
            alt,
            ctrl: false,
            cmd: true,
        }
    }

    #[test]
    fn the_menus_key_equivalents_are_found() {
        assert_eq!(
            accelerator("s", mods(false, false)),
            Some(Accel::Action(Action::Save))
        );
        assert_eq!(
            accelerator("s", mods(true, false)),
            Some(Accel::Action(Action::SaveAs))
        );
        assert_eq!(
            accelerator("i", mods(false, true)),
            Some(Accel::Action(Action::ToggleInspector))
        );
        assert_eq!(
            accelerator("0", mods(false, false)),
            Some(Accel::Action(Action::FitPage))
        );
        assert_eq!(accelerator("o", mods(false, false)), Some(Accel::Open));
    }

    #[test]
    fn the_browsers_keys_and_the_clipboard_are_never_taken() {
        for k in ["w", "t", "n", "r", "l", "q"] {
            assert_eq!(accelerator(k, mods(false, false)), None, "{k}");
            assert_eq!(accelerator(k, mods(true, false)), None, "shift {k}");
        }
        for k in ["c", "x", "v"] {
            assert_eq!(accelerator(k, mods(false, false)), None, "{k}");
        }
        // A bare letter is no shortcut, and neither is an unknown chord.
        let bare = Modifiers::default();
        assert_eq!(accelerator("s", bare), None);
        assert_eq!(accelerator("j", mods(false, false)), None);
    }
}
