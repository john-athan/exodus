//! The menu bar as data: each platform layer builds its native menus from it, and
//! [`menu_outline`] prints it with each item's state, so the menus can be checked where no menu
//! bar can be drawn. The outline is written in one vocabulary on every OS (Cmd is the primary
//! modifier: Control on Windows), so the same script gives the same log everywhere.

use crate::{Action, App};

/// A key equivalent: the key and the modifiers held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub key: &'static str,
    pub cmd: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A key equivalent with the primary modifier (Command on the Mac, Control on Windows).
pub const fn cmd(key: &'static str) -> Option<Key> {
    Some(Key {
        key,
        cmd: true,
        shift: false,
        alt: false,
    })
}

pub const fn cmd_shift(key: &'static str) -> Option<Key> {
    Some(Key {
        key,
        cmd: true,
        shift: true,
        alt: false,
    })
}

pub const fn cmd_alt(key: &'static str) -> Option<Key> {
    Some(Key {
        key,
        cmd: true,
        shift: false,
        alt: true,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Acts on the key window's application through [`App::perform`].
    App {
        title: &'static str,
        action: Action,
        key: Option<Key>,
    },
    /// A standard system action. `selector` names it in AppKit terms (it ends in a nul); the
    /// Windows layer maps the few it keeps (quit, close, minimize, zoom, about) by it.
    System {
        title: String,
        selector: &'static str,
        key: Option<Key>,
    },
    /// File > Open..., which shows the open panel.
    Open,
    /// File > Import..., which shows the open panel for data files; the key window gets them
    /// as [`crate::Event::Files`].
    Import,
    /// The Open Recent submenu, filled from the system's recent documents when it opens.
    Recent,
    Separator,
}

/// What AppKit does with a whole menu beyond its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Plain,
    /// AppKit lists the open windows at its end.
    Windows,
    /// AppKit adds its search field.
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub title: String,
    pub items: Vec<Item>,
    pub role: Role,
}

fn system(title: &str, selector: &'static str, key: Option<Key>) -> Item {
    Item::System {
        title: title.to_string(),
        selector,
        key,
    }
}

/// The whole menu bar of an application called `name`.
pub fn menu_bar(name: &str) -> Vec<Menu> {
    vec![
        Menu {
            title: name.to_string(),
            role: Role::Plain,
            items: vec![
                system(
                    &format!("About {name}"),
                    "orderFrontStandardAboutPanel:\0",
                    None,
                ),
                Item::Separator,
                system(&format!("Hide {name}"), "hide:\0", cmd("h")),
                system("Hide Others", "hideOtherApplications:\0", cmd_alt("h")),
                system("Show All", "unhideAllApplications:\0", None),
                Item::Separator,
                system(&format!("Quit {name}"), "terminate:\0", cmd("q")),
            ],
        },
        Menu {
            title: "File".into(),
            role: Role::Plain,
            items: vec![
                Item::Open,
                Item::Recent,
                Item::Import,
                Item::Separator,
                Item::App {
                    title: "New Workbook",
                    action: Action::NewWorkbook,
                    key: cmd("n"),
                },
                Item::App {
                    title: "New Folder",
                    action: Action::NewFolder,
                    key: cmd_shift("n"),
                },
                Item::App {
                    title: "New Note",
                    action: Action::NewNote,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Save",
                    action: Action::Save,
                    key: cmd("s"),
                },
                Item::App {
                    title: "Save As...",
                    action: Action::SaveAs,
                    key: cmd_shift("s"),
                },
                Item::App {
                    title: "Export Graph...",
                    action: Action::ExportGraph,
                    key: cmd("e"),
                },
                Item::App {
                    title: "Export Sheet as CSV...",
                    action: Action::ExportCsv,
                    key: None,
                },
                Item::App {
                    title: "Export Sheet as TSV...",
                    action: Action::ExportTsv,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Close Tab",
                    action: Action::CloseTab,
                    key: cmd("w"),
                },
                system("Close Window", "performClose:\0", cmd_shift("w")),
            ],
        },
        Menu {
            title: "Edit".into(),
            role: Role::Plain,
            items: vec![
                Item::App {
                    title: "Undo",
                    action: Action::Undo,
                    key: cmd("z"),
                },
                Item::App {
                    title: "Redo",
                    action: Action::Redo,
                    key: cmd_shift("z"),
                },
                Item::Separator,
                Item::App {
                    title: "Cut",
                    action: Action::Cut,
                    key: cmd("x"),
                },
                Item::App {
                    title: "Copy",
                    action: Action::Copy,
                    key: cmd("c"),
                },
                Item::App {
                    title: "Copy With Labels",
                    action: Action::CopyWithLabels,
                    key: None,
                },
                Item::App {
                    title: "Paste",
                    action: Action::Paste,
                    key: cmd("v"),
                },
                Item::App {
                    title: "Select All",
                    action: Action::SelectAll,
                    key: cmd("a"),
                },
                Item::Separator,
                Item::App {
                    title: "Rename",
                    action: Action::Rename,
                    key: None,
                },
                Item::App {
                    title: "Duplicate",
                    action: Action::Duplicate,
                    key: cmd("d"),
                },
                Item::App {
                    title: "Delete",
                    action: Action::DeleteItem,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Find in Project",
                    action: Action::Find,
                    key: cmd("f"),
                },
                Item::App {
                    title: "Find and Replace in Sheet...",
                    action: Action::FindInSheet,
                    key: cmd_alt("f"),
                },
                Item::App {
                    title: "Go to Row...",
                    action: Action::GoToRow,
                    key: cmd("l"),
                },
                Item::Separator,
                Item::App {
                    title: "Copy Graph",
                    action: Action::CopyGraph,
                    key: cmd_shift("c"),
                },
            ],
        },
        Menu {
            title: "View".into(),
            role: Role::Plain,
            items: vec![
                Item::App {
                    title: "Show Inspector",
                    action: Action::ToggleInspector,
                    key: cmd_alt("i"),
                },
                Item::Separator,
                Item::App {
                    title: "Fit Page",
                    action: Action::FitPage,
                    key: cmd("0"),
                },
                Item::App {
                    title: "Zoom In",
                    action: Action::ZoomIn,
                    key: cmd("="),
                },
                Item::App {
                    title: "Zoom Out",
                    action: Action::ZoomOut,
                    key: cmd("-"),
                },
            ],
        },
        Menu {
            title: "Data".into(),
            role: Role::Plain,
            items: vec![
                Item::App {
                    title: "Sort Ascending",
                    action: Action::SortAscending,
                    key: None,
                },
                Item::App {
                    title: "Sort Descending",
                    action: Action::SortDescending,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Mask",
                    action: Action::Mask,
                    key: None,
                },
                Item::App {
                    title: "Unmask",
                    action: Action::Unmask,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Fill Down",
                    action: Action::FillDown,
                    key: None,
                },
                Item::App {
                    title: "Fill Series",
                    action: Action::FillSeries,
                    key: None,
                },
                Item::App {
                    title: "Remove Duplicate Rows",
                    action: Action::RemoveDuplicates,
                    key: None,
                },
                Item::App {
                    title: "Transpose into New Book",
                    action: Action::Transpose,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Insert Sheet",
                    action: Action::InsertSheet,
                    key: None,
                },
            ],
        },
        Menu {
            title: "Plot".into(),
            role: Role::Plain,
            items: vec![Item::App {
                title: "Plot Selected Columns...",
                action: Action::Plot,
                key: cmd("p"),
            }],
        },
        Menu {
            title: "Analysis".into(),
            role: Role::Plain,
            items: vec![
                Item::App {
                    title: "Describe Columns",
                    action: Action::Describe,
                    key: None,
                },
                Item::App {
                    title: "Compare Columns",
                    action: Action::Compare,
                    key: None,
                },
                Item::App {
                    title: "Quality Control",
                    action: Action::Quality,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Process...",
                    action: Action::Process,
                    key: None,
                },
                Item::App {
                    title: "Peaks...",
                    action: Action::Peaks,
                    key: None,
                },
            ],
        },
        Menu {
            title: "Graph".into(),
            role: Role::Plain,
            items: vec![
                Item::App {
                    title: "Add Text",
                    action: Action::AddText,
                    key: None,
                },
                Item::App {
                    title: "Draw Line",
                    action: Action::DrawLine,
                    key: None,
                },
                Item::App {
                    title: "Draw Arrow",
                    action: Action::DrawArrow,
                    key: None,
                },
                Item::App {
                    title: "Draw Rectangle",
                    action: Action::DrawRectangle,
                    key: None,
                },
                Item::App {
                    title: "Draw Ellipse",
                    action: Action::DrawEllipse,
                    key: None,
                },
                Item::Separator,
                Item::App {
                    title: "Layer and Page",
                    action: Action::LayerAndPage,
                    key: None,
                },
            ],
        },
        Menu {
            title: "Window".into(),
            role: Role::Windows,
            items: vec![
                system("Minimize", "performMiniaturize:\0", cmd("m")),
                system("Zoom", "performZoom:\0", None),
                Item::Separator,
                system("Bring All to Front", "arrangeInFront:\0", None),
            ],
        },
        Menu {
            title: "Help".into(),
            role: Role::Help,
            items: Vec::new(),
        },
    ]
}

fn key_text(k: Option<Key>) -> String {
    let Some(k) = k else {
        return String::new();
    };
    let mut s = String::new();
    if k.cmd {
        s.push_str("Cmd-");
    }
    if k.alt {
        s.push_str("Opt-");
    }
    if k.shift {
        s.push_str("Shift-");
    }
    s.push_str(&k.key.to_uppercase());
    s
}

/// The menu bar of `name` as text, one item per line with its key and state: `on`/`off` as
/// `app` answers for its actions, `system` where AppKit decides. Without `app` (no window is
/// open) every application item is off, as AppKit shows it then.
pub fn menu_outline(name: &str, mut app: Option<&mut dyn App>) -> String {
    let mut out = String::new();
    for m in menu_bar(name) {
        out.push_str(&m.title);
        match m.role {
            Role::Windows => out.push_str("   (+ the open windows)"),
            Role::Help => out.push_str("   (+ the system's search field)"),
            Role::Plain => {}
        }
        out.push('\n');
        for item in &m.items {
            let (title, key, state) = match item {
                Item::Separator => {
                    out.push_str("  ----\n");
                    continue;
                }
                Item::Open => ("Open...".to_string(), cmd("o"), "on".to_string()),
                Item::Import => ("Import...".to_string(), cmd("i"), "on".to_string()),
                Item::Recent => ("Open Recent  >".to_string(), None, "system".to_string()),
                Item::System { title, key, .. } => (title.clone(), *key, "system".to_string()),
                Item::App { title, action, key } => {
                    let st = app.as_deref_mut().map(|a| a.menu_state(*action));
                    let st = st.unwrap_or_default();
                    let mut s = if st.enabled { "on" } else { "off" }.to_string();
                    if st.checked {
                        s.push_str(", checked");
                    }
                    (st.title.unwrap_or_else(|| title.to_string()), *key, s)
                }
            };
            out.push_str(&format!("  {title:<40} {:<14} {state}\n", key_text(key)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_exactly_one_item() {
        let bar = menu_bar("x");
        for a in Action::ALL {
            let n = bar
                .iter()
                .flat_map(|m| &m.items)
                .filter(|i| matches!(i, Item::App { action, .. } if *action == a))
                .count();
            assert_eq!(n, 1, "{a:?}");
        }
    }

    #[test]
    fn no_two_items_share_a_key() {
        let mut keys: Vec<String> = menu_bar("x")
            .iter()
            .flat_map(|m| m.items.clone())
            .filter_map(|i| match i {
                Item::App { key, .. } | Item::System { key, .. } => key.map(|k| key_text(Some(k))),
                Item::Open => Some("Cmd-O".into()),
                Item::Import => Some("Cmd-I".into()),
                _ => None,
            })
            .collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n);
    }
}
