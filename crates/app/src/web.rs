//! The web page: the application with no file (its own empty window), and how a file the page
//! hands over becomes a window. `docs/web.md`.

// Off the web only the tests use these.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem, tidy};
use crate::paint::Painter;
use crate::platform::{App, Appearance, Cursor, Event, Frame, MouseButton, Redraw, Size};
use crate::theme::Theme;
use crate::view::Viewer;
use exodus_scene::{
    HAlign, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Stroke, TextMetrics,
};
use exodus_shell::menu::{Item, Key, cmd, menu_bar};

/// What the empty window says.
pub const DROP: &str = "Drop an Origin file here";
pub const PICK: &str = "or click to choose one (.opj or .opju)";
pub const PRIVATE: &str = "The file stays in your browser. Nothing is uploaded.";

/// The application before a file: a drop zone that says what to do.
pub struct Home {
    size: Size,
    dark: bool,
    hover: bool,
    metrics: Box<dyn TextMetrics>,
}

impl Home {
    pub fn new(metrics: Box<dyn TextMetrics>) -> Home {
        Home {
            size: Size {
                width: 900.0,
                height: 600.0,
            },
            dark: false,
            hover: false,
            metrics,
        }
    }

    fn zone(&self) -> Rect {
        let w = (self.size.width - 48.0).clamp(0.0, 560.0);
        let h = (self.size.height - 48.0).clamp(0.0, 300.0);
        Rect {
            x: (self.size.width - w) / 2.0,
            y: (self.size.height - h) / 2.0,
            width: w,
            height: h,
        }
    }
}

impl App for Home {
    fn frame(&mut self, size: Size) -> Frame {
        self.size = size;
        let th = Theme::new(self.dark);
        let mut p = Painter::new(th, self.metrics.as_ref());
        let z = self.zone();
        p.round(
            z,
            14.0,
            Some(if self.hover { th.soft } else { th.field }),
            None,
        );
        // The dashed edge of a place to drop on.
        p.path(
            crate::paint::round_path(z, 14.0),
            None,
            Some(Stroke {
                color: if self.hover { th.accent } else { th.line },
                width: 1.5,
                dash: vec![6.0, 5.0],
                cap: LineCap::Butt,
                join: LineJoin::Round,
            }),
        );
        let cx = z.x + z.width / 2.0;
        let cy = z.y + z.height / 2.0;
        // A page with a corner turned down.
        let (px, py) = (cx - 14.0, cy - 78.0);
        p.path(
            vec![
                PathCommand::MoveTo(Point { x: px, y: py }),
                PathCommand::LineTo(Point {
                    x: px + 19.0,
                    y: py,
                }),
                PathCommand::LineTo(Point {
                    x: px + 28.0,
                    y: py + 9.0,
                }),
                PathCommand::LineTo(Point {
                    x: px + 28.0,
                    y: py + 36.0,
                }),
                PathCommand::LineTo(Point {
                    x: px,
                    y: py + 36.0,
                }),
                PathCommand::Close,
            ],
            None,
            Some(Stroke {
                color: th.accent,
                width: 1.6,
                dash: vec![],
                cap: LineCap::Round,
                join: LineJoin::Round,
            }),
        );
        p.text(cx, cy - 20.0, DROP, 20.0, true, th.text, HAlign::Center);
        p.text(cx, cy + 10.0, PICK, 14.0, false, th.muted, HAlign::Center);
        p.text(
            cx,
            cy + 46.0,
            PRIVATE,
            13.0,
            false,
            th.muted,
            HAlign::Center,
        );
        p.text(
            cx,
            cy + 68.0,
            "Exodus reads Origin projects without Origin.",
            12.0,
            false,
            th.muted,
            HAlign::Center,
        );
        Frame {
            scene: Scene {
                width: size.width,
                height: size.height,
                background: Some(th.win),
                items: p.items,
            },
            document: Vec::new(),
        }
    }

    fn event(&mut self, event: Event) -> Redraw {
        match event {
            Event::Resize(s) => {
                self.size = s;
                Redraw::Yes
            }
            Event::AppearanceChanged(a) => {
                self.dark = a == Appearance::Dark;
                Redraw::Yes
            }
            Event::MouseMove { pos, .. } | Event::MouseDrag { pos, .. } => {
                let on = crate::layout::contains(self.zone(), pos);
                let changed = on != self.hover;
                self.hover = on;
                if changed { Redraw::Yes } else { Redraw::No }
            }
            Event::MouseDown {
                button: MouseButton::Left,
                ..
            } => {
                choose_file();
                Redraw::No
            }
            Event::KeyDown { key, .. } if key == 36 || key == 49 => {
                choose_file();
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn cursor(&self) -> Cursor {
        if self.hover {
            Cursor::PointingHand
        } else {
            Cursor::Arrow
        }
    }

    fn title(&self) -> String {
        "Exodus".into()
    }
}

#[cfg(target_arch = "wasm32")]
fn choose_file() {
    crate::platform::pick_file();
}

#[cfg(not(target_arch = "wasm32"))]
fn choose_file() {}

/// The menu button at the left of the title strip of a window whose strip is `title`.
pub fn menu_button(title: Rect) -> Rect {
    Rect {
        x: title.x + 8.0,
        y: title.y + (title.height - 1.0) / 2.0 - 12.0,
        width: 28.0,
        height: 24.0,
    }
}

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
fn open(path: &std::path::Path) -> Result<Box<dyn App>, String> {
    use crate::platform::CoreTextMetrics;
    let name = path.to_string_lossy().into_owned();
    if name.is_empty() {
        return Ok(Box::new(Home::new(Box::new(CoreTextMetrics::interface()))));
    }
    let lower = name.to_lowercase();
    if !crate::view::EXTENSIONS
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
    {
        return Err(format!(
            "{name} is not an Origin project. Exodus opens .opj and .opju files."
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
        panel_if_empty: false,
    };
    if let Err(e) = run_documents(docs, open) {
        crate::platform::report(&format!("exodus: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::{ApproxMetrics, Item};

    fn texts(f: &Frame) -> Vec<String> {
        f.scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_empty_window_says_to_drop_or_click_and_that_the_file_stays_here() {
        let mut h = Home::new(Box::new(ApproxMetrics));
        let f = h.frame(Size {
            width: 800.0,
            height: 500.0,
        });
        let t = texts(&f);
        assert!(t.iter().any(|s| s == DROP));
        assert!(t.iter().any(|s| s == PICK));
        assert!(t.iter().any(|s| s.contains("stays in your browser")));
        // A tiny window still draws without a negative zone.
        let f = h.frame(Size {
            width: 30.0,
            height: 20.0,
        });
        assert!(!f.scene.items.is_empty());
    }

    #[test]
    fn hovering_the_zone_lights_it_and_shows_the_hand() {
        let mut h = Home::new(Box::new(ApproxMetrics));
        h.frame(Size {
            width: 800.0,
            height: 500.0,
        });
        let c = Point { x: 400.0, y: 250.0 };
        assert_eq!(
            h.event(Event::MouseMove {
                pos: c,
                mods: Default::default()
            }),
            Redraw::Yes
        );
        assert_eq!(h.cursor(), Cursor::PointingHand);
    }
}
