//! Browser document opening and the application's menu. The accessible entry
//! controls live in index.html so the first paint can precede WebAssembly.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem, tidy};
use crate::platform::App;
use crate::view::Viewer;
use exodus_scene::Point;
use exodus_shell::menu::{Item, Key, cmd, menu_bar};

/// A key equivalent as the web menu shows it. The browser keeps close, new tab, new window,
/// reload and the address bar, so those show no shortcut.
fn key_label(k: Option<Key>) -> &'static str {
    let Some(k) = k else { return "" };
    if matches!(k.key, "w" | "t" | "n" | "r" | "l" | "q") {
        return "";
    }
    let mut s = String::new();
    s.push_str("Ctrl+");
    if k.alt {
        s.push_str("Alt+");
    }
    if k.shift {
        s.push_str("Shift+");
    }
    s.push_str(&k.key.to_uppercase());
    intern(s)
}

/// Menu items keep their shortcut as a `&'static str`: each distinct one is made once.
fn intern(s: String) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static KEPT: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let Ok(mut kept) = KEPT.get_or_init(Default::default).lock() else {
        return "";
    };
    kept.entry(s.clone())
        .or_insert_with(|| Box::leak(s.into_boxed_str()))
}

impl Viewer {
    /// Opens the application's own menu under the menu button: the menu bar's items, each
    /// menu a submenu, with what has no meaning in a page left out (Quit, Open Recent,
    /// Import, the system's Window and Help menus).
    pub fn open_web_menu(&mut self, at: Point) {
        let mut top: Vec<Option<MenuItem>> = Vec::new();
        for m in menu_bar("Exodus").into_iter().skip(1) {
            if matches!(m.title.as_str(), "Window" | "Help") {
                continue;
            }
            let mut sub: Vec<Option<MenuItem>> = Vec::new();
            for item in &m.items {
                match item {
                    Item::Separator => sub.push(None),
                    Item::App { title, action, key } => {
                        let st = self.menu_state(*action);
                        sub.push(Some(
                            MenuItem::new(
                                st.title.unwrap_or_else(|| title.to_string()),
                                MenuCmd::Act(*action),
                            )
                            .when(st.enabled)
                            .checked(st.checked)
                            .key(key_label(*key)),
                        ));
                    }
                    Item::Open => sub.push(Some(
                        MenuItem::new("Open...", MenuCmd::WebOpen).key(key_label(cmd("o"))),
                    )),
                    Item::System { .. } | Item::Import | Item::Recent => {}
                }
            }
            let sub = tidy(sub);
            if !sub.is_empty() {
                top.push(Some(MenuItem::submenu(m.title.clone(), sub)));
            }
        }
        self.context_menu = Some(ContextMenu::new(at, top));
    }
}

/// Makes the window of a file the page handed over: its name is the path, its bytes wait in
/// the platform. The empty name is the window with no file.
#[cfg(target_arch = "wasm32")]
fn open(target: exodus_shell::Open<'_>) -> Result<Box<dyn App>, String> {
    use exodus_shell::Open;
    let name = match target {
        Open::Welcome => return Ok(Box::new(crate::welcome::Home::new())),
        Open::Example => {
            let bytes = crate::platform::take_file().ok_or("the page sent no example")?;
            return Ok(Box::new(Viewer::example("Urbach.opju", bytes)?));
        }
        Open::File(path) => path.to_string_lossy().into_owned(),
    };
    let lower = name.to_lowercase();
    if !crate::view::EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
    {
        return Err(format!(
            "{name} is not an Origin file. Exodus opens .opj and .opju projects and single-window files."
        ));
    }
    let bytes = crate::platform::take_file().ok_or("the page sent no data")?;
    crate::view::Viewer::from_bytes(&name, bytes).map(|v| Box::new(v) as Box<dyn App>)
}

/// Runs the page's application: returns at once, the page drives it from here.
#[cfg(target_arch = "wasm32")]
pub fn start() {
    use crate::platform::{Documents, run_documents};
    let docs = Documents {
        name: "Exodus".into(),
        extensions: crate::view::EXTENSIONS
            .iter()
            .map(|e| e.to_string())
            .collect(),
        import_extensions: Vec::new(),
        initial: Vec::new(),
        welcome_if_empty: true,
    };
    if let Err(e) = run_documents(docs, open) {
        crate::platform::report(&format!("exodus: {e}"));
    }
}
