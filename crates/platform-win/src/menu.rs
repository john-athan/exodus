//! The Windows menu bar, the pure part: the shell's menu outline turned into the menus a
//! Windows application has (no application menu: About goes to Help, Quit becomes File >
//! Exit, there is no Window menu), with Control as the primary key and the accelerator text
//! Windows shows. `window` builds the native menu from this and matches key presses against it.

use crate::keys::key_char;
use exodus_shell::menu::{self, Item, Key, Role, cmd};
use exodus_shell::{Action, Modifiers};

/// What a menu item asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// An action of the application.
    App(Action),
    /// File > Open...
    Open,
    /// File > Import...
    Import,
    /// An entry of Open Recent (its index).
    Recent(usize),
    /// Close the window.
    CloseWindow,
    /// Quit the application.
    Exit,
    About,
}

/// Most entries Open Recent shows.
pub const MAX_RECENT: usize = 10;

const APP_BASE: u16 = 0x1000;
const OPEN: u16 = 0x1100;
const IMPORT: u16 = 0x1101;
const CLOSE_WINDOW: u16 = 0x1102;
const EXIT: u16 = 0x1103;
const ABOUT: u16 = 0x1104;
const RECENT_BASE: u16 = 0x1200;

/// The command identifier of `c`, as WM_COMMAND carries it.
pub fn command_id(c: Command) -> u16 {
    match c {
        Command::App(a) => {
            APP_BASE
                + Action::ALL
                    .iter()
                    .position(|&x| x == a)
                    .expect("every action is in Action::ALL") as u16
        }
        Command::Open => OPEN,
        Command::Import => IMPORT,
        Command::CloseWindow => CLOSE_WINDOW,
        Command::Exit => EXIT,
        Command::About => ABOUT,
        Command::Recent(i) => RECENT_BASE + i as u16,
    }
}

/// The command a WM_COMMAND identifier stands for.
pub fn command_of(id: u16) -> Option<Command> {
    match id {
        OPEN => Some(Command::Open),
        IMPORT => Some(Command::Import),
        CLOSE_WINDOW => Some(Command::CloseWindow),
        EXIT => Some(Command::Exit),
        ABOUT => Some(Command::About),
        i if (RECENT_BASE..RECENT_BASE + MAX_RECENT as u16).contains(&i) => {
            Some(Command::Recent(usize::from(i - RECENT_BASE)))
        }
        i if (APP_BASE..APP_BASE + Action::ALL.len() as u16).contains(&i) => {
            Some(Command::App(Action::ALL[usize::from(i - APP_BASE)]))
        }
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Command {
        command: Command,
        title: String,
        key: Option<Key>,
    },
    Separator,
    /// The Open Recent submenu.
    Recent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// With a mnemonic (`&File`).
    pub title: String,
    pub entries: Vec<Entry>,
}

fn system_command(selector: &str) -> Option<Command> {
    match selector {
        "performClose:\0" => Some(Command::CloseWindow),
        "terminate:\0" => Some(Command::Exit),
        "orderFrontStandardAboutPanel:\0" => Some(Command::About),
        // Hide, Minimize, Zoom, Bring All to Front: the system's own on Windows.
        _ => None,
    }
}

fn entry_of(item: &Item) -> Option<Entry> {
    Some(match item {
        Item::Separator => Entry::Separator,
        Item::Recent => Entry::Recent,
        Item::Open => Entry::Command {
            command: Command::Open,
            title: "Open...".into(),
            key: cmd("o"),
        },
        Item::Import => Entry::Command {
            command: Command::Import,
            title: "Import...".into(),
            key: cmd("i"),
        },
        Item::App { title, action, key } => Entry::Command {
            command: Command::App(*action),
            title: (*title).into(),
            key: *key,
        },
        Item::System {
            title,
            selector,
            key,
        } => {
            let command = system_command(selector)?;
            let (title, key) = match command {
                Command::About => (title.clone(), None),
                Command::Exit => ("Exit".to_string(), None),
                _ => (title.clone(), *key),
            };
            Entry::Command {
                command,
                title,
                key,
            }
        }
    })
}

/// Drops separators at either end and repeated ones.
fn tidy(entries: &mut Vec<Entry>) {
    let mut out: Vec<Entry> = Vec::with_capacity(entries.len());
    for e in entries.drain(..) {
        if e == Entry::Separator && matches!(out.last(), None | Some(Entry::Separator)) {
            continue;
        }
        out.push(e);
    }
    while out.last() == Some(&Entry::Separator) {
        out.pop();
    }
    *entries = out;
}

fn mnemonic(title: &str) -> String {
    format!("&{title}")
}

/// The menu bar of an application called `name`.
pub fn menu_bar(name: &str) -> Vec<Menu> {
    let shell = menu::menu_bar(name);
    let mut menus: Vec<Menu> = Vec::new();
    let mut about = Vec::new();
    let mut exit = Vec::new();
    for (i, m) in shell.iter().enumerate() {
        let mut entries: Vec<Entry> = m.items.iter().filter_map(entry_of).collect();
        if i == 0 {
            // The application menu: About and Quit move, the rest has no Windows meaning.
            for e in entries.drain(..) {
                match &e {
                    Entry::Command {
                        command: Command::About,
                        ..
                    } => about.push(e),
                    Entry::Command {
                        command: Command::Exit,
                        ..
                    } => exit.push(e),
                    _ => {}
                }
            }
            continue;
        }
        if m.role == Role::Help {
            entries.append(&mut about);
        }
        tidy(&mut entries);
        if entries.is_empty() {
            continue;
        }
        menus.push(Menu {
            title: mnemonic(&m.title),
            entries,
        });
    }
    if let Some(file) = menus.iter_mut().find(|m| m.title == "&File") {
        file.entries.push(Entry::Separator);
        file.entries.append(&mut exit);
    }
    if !about.is_empty() {
        menus.push(Menu {
            title: mnemonic("Help"),
            entries: std::mem::take(&mut about),
        });
    }
    menus
}

/// The accelerator text of a key as a Windows menu shows it (`Ctrl+Shift+S`).
pub fn accel_text(k: Key) -> String {
    let mut s = String::new();
    if k.cmd {
        s.push_str("Ctrl+");
    }
    if k.alt {
        s.push_str("Alt+");
    }
    if k.shift {
        s.push_str("Shift+");
    }
    s.push_str(&k.key.to_uppercase());
    s
}

/// The title a menu item shows: its text, a tab and its accelerator.
pub fn item_text(title: &str, key: Option<Key>) -> String {
    match key {
        Some(k) => format!("{title}\t{}", accel_text(k)),
        None => title.to_string(),
    }
}

/// The command whose accelerator is the key `vk` pressed with `mods` (as `keys::modifiers`
/// reports them: Control is `cmd`).
pub fn find_accelerator(menus: &[Menu], vk: u16, mods: Modifiers) -> Option<Command> {
    let ch = key_char(vk)?;
    menus.iter().flat_map(|m| &m.entries).find_map(|e| match e {
        Entry::Command {
            command,
            key: Some(k),
            ..
        } if k.key == ch
                && k.cmd == mods.cmd
                && k.alt == mods.alt
                // Zoom In is Ctrl-= and, on a keyboard where = needs shift, Ctrl-Shift-=.
                && (k.shift == mods.shift || ch == "=") =>
        {
            Some(*command)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(bar: &[Menu]) -> Vec<&str> {
        bar.iter().map(|m| m.title.as_str()).collect()
    }

    #[test]
    fn the_bar_has_no_application_or_window_menu() {
        let bar = menu_bar("Exodus");
        assert_eq!(
            titles(&bar),
            [
                "&File",
                "&Edit",
                "&View",
                "&Data",
                "&Plot",
                "&Analysis",
                "&Graph",
                "&Help"
            ]
        );
    }

    #[test]
    fn quit_is_file_exit_and_about_is_in_help() {
        let bar = menu_bar("Exodus");
        let file = &bar[0];
        assert!(matches!(
            file.entries.last(),
            Some(Entry::Command {
                command: Command::Exit,
                key: None,
                ..
            })
        ));
        let help = bar.last().unwrap();
        assert_eq!(help.entries.len(), 1);
        assert!(matches!(
            &help.entries[0],
            Entry::Command { command: Command::About, title, .. } if title == "About Exodus"
        ));
    }

    #[test]
    fn every_action_is_in_the_bar_once_with_its_own_id() {
        let bar = menu_bar("Exodus");
        for a in Action::ALL {
            let n = bar
                .iter()
                .flat_map(|m| &m.entries)
                .filter(|e| matches!(e, Entry::Command { command: Command::App(x), .. } if *x == a))
                .count();
            assert_eq!(n, 1, "{a:?}");
            let id = command_id(Command::App(a));
            assert_eq!(command_of(id), Some(Command::App(a)));
        }
        let mut ids: Vec<u16> = Action::ALL
            .iter()
            .map(|&a| command_id(Command::App(a)))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), Action::ALL.len());
    }

    #[test]
    fn command_ids_round_trip() {
        for c in [
            Command::Open,
            Command::Import,
            Command::CloseWindow,
            Command::Exit,
            Command::About,
            Command::Recent(0),
            Command::Recent(MAX_RECENT - 1),
        ] {
            assert_eq!(command_of(command_id(c)), Some(c));
        }
        assert_eq!(command_of(0), None);
        assert_eq!(command_of(RECENT_BASE + MAX_RECENT as u16), None);
    }

    #[test]
    fn no_separator_leads_trails_or_doubles() {
        for m in menu_bar("Exodus") {
            assert_ne!(m.entries.first(), Some(&Entry::Separator), "{}", m.title);
            assert_ne!(m.entries.last(), Some(&Entry::Separator), "{}", m.title);
            assert!(
                !m.entries
                    .windows(2)
                    .any(|w| w[0] == Entry::Separator && w[1] == Entry::Separator),
                "{}",
                m.title
            );
        }
    }

    #[test]
    fn accelerators_read_ctrl_where_the_mac_has_cmd() {
        let save = menu_bar("Exodus")[0]
            .entries
            .iter()
            .find_map(|e| match e {
                Entry::Command {
                    command: Command::App(Action::Save),
                    key,
                    title,
                } => Some(item_text(title, *key)),
                _ => None,
            })
            .unwrap();
        assert_eq!(save, "Save\tCtrl+S");
        let k = Key {
            key: "z",
            cmd: true,
            shift: true,
            alt: false,
        };
        assert_eq!(accel_text(k), "Ctrl+Shift+Z");
        let k = Key {
            key: "i",
            cmd: true,
            shift: false,
            alt: true,
        };
        assert_eq!(accel_text(k), "Ctrl+Alt+I");
    }

    #[test]
    fn a_key_press_finds_its_command() {
        let bar = menu_bar("Exodus");
        let ctrl = Modifiers {
            cmd: true,
            ..Modifiers::default()
        };
        assert_eq!(
            find_accelerator(&bar, 0x53, ctrl),
            Some(Command::App(Action::Save))
        );
        let shifted = Modifiers {
            shift: true,
            ..ctrl
        };
        assert_eq!(
            find_accelerator(&bar, 0x53, shifted),
            Some(Command::App(Action::SaveAs))
        );
        assert_eq!(find_accelerator(&bar, 0x4F, ctrl), Some(Command::Open));
        assert_eq!(find_accelerator(&bar, 0x49, ctrl), Some(Command::Import));
        // Without Control nothing is a shortcut; an unbound letter finds nothing.
        assert_eq!(find_accelerator(&bar, 0x53, Modifiers::default()), None);
        assert_eq!(find_accelerator(&bar, 0x51, ctrl), None);
        // Zoom In works with and without shift.
        for shift in [false, true] {
            let m = Modifiers { shift, ..ctrl };
            assert_eq!(
                find_accelerator(&bar, 0xBB, m),
                Some(Command::App(Action::ZoomIn))
            );
        }
    }

    #[test]
    fn no_two_commands_share_an_accelerator() {
        let bar = menu_bar("Exodus");
        let mut seen: Vec<(String, Command)> = Vec::new();
        for e in bar.iter().flat_map(|m| &m.entries) {
            if let Entry::Command {
                command,
                key: Some(k),
                ..
            } = e
            {
                let t = accel_text(*k);
                assert!(!seen.iter().any(|(s, _)| *s == t), "{t} is bound twice");
                seen.push((t, *command));
            }
        }
        assert!(seen.len() > 15);
    }
}
