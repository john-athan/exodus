//! Windows, menus, documents and text input: the Win32 side of the application, in safe code
//! over `ffi`. One window per document; every callback arrives on the main thread, so the
//! state is thread-local.

use crate::Error;
use crate::ffi::{self, Hwnd, Target, Tooltip};
use crate::input::{self, ClickCounter};
use crate::keys::{self, Held};
use crate::menu::{self, Command, Entry};
use crate::paths;
use crate::selftest;
use exodus_scene::{Color, Point, Rect};
use exodus_shell::{
    Action, Appearance, Cursor, Event, MenuState, Modifiers, MouseButton, Performed, Redraw,
    Request, ScrollPhase, Size,
};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

/// What a window needs from the application; implemented in `lib.rs` on top of `App`.
pub trait Host {
    fn title(&self) -> String;
    fn initial_size(&self) -> Size;
    fn draw(&mut self, target: &Target, size: Size);
    /// The target was lost and made again: whatever was kept for the old one is gone.
    fn device_lost(&mut self);
    /// Returns whether the window should redraw.
    fn event(&mut self, event: Event) -> bool;
    fn cursor(&self) -> Cursor;
    fn menu_state(&mut self, action: Action) -> MenuState;
    fn perform(&mut self, action: Action, pasted: Option<&str>) -> Performed;
    fn text_field(&mut self) -> Option<Rect>;
    fn tooltip(&mut self, at: Point) -> Option<String>;
    fn animating(&self) -> bool;
    fn advance(&mut self, now: f64) -> bool;
    fn edited(&self) -> bool;
    fn needs_asking(&self) -> bool;
    fn should_close(&mut self) -> bool;
    fn requests(&mut self) -> Vec<Request>;
    fn save_panel_done(&mut self, path: Option<PathBuf>, open: &[PathBuf]) -> bool;
}

/// Makes the window for a document, or says why it cannot.
pub type Opener = Box<dyn FnMut(exodus_shell::Open<'_>) -> Result<Box<dyn Host>, String>>;

/// How the application starts.
pub struct Launch {
    /// The application's name in its menus and dialogs.
    pub name: String,
    /// File name extensions it opens, lower case without the dot.
    pub extensions: Vec<String>,
    /// Data file extensions the importer takes.
    pub import_extensions: Vec<String>,
    /// Shows the welcome window when the launch opened no window.
    pub welcome_if_empty: bool,
}

const CLASS: &str = "ExodusWindow";
const TIMER_FRAME: usize = 1;
const TIMER_TIP: usize = 2;
const TIMER_QUIT: usize = 3;
/// The self test's clock (`selftest.rs`).
pub(crate) const TIMER_SELFTEST: usize = 4;
const FRAME_MS: u32 = 16;
const TIP_MS: u32 = 500;
/// Posted to close a window after the callback that asked for it has returned.
const WM_CLOSE_LATER: u32 = ffi::WM_USER + 1;

struct Marked;

struct Win {
    welcome: bool,
    hwnd: Hwnd,
    path: Option<PathBuf>,
    host: Box<dyn Host>,
    target: Option<Target>,
    dpi: u32,
    marked: Option<Marked>,
    clock: bool,
    edited: bool,
    title: String,
    clicks: ClickCounter,
    last_button: Option<MouseButton>,
    down: [bool; 3],
    tracking: bool,
    last_pos: Point,
    tooltip: Option<Tooltip>,
    high_surrogate: Option<u16>,
    /// The key just handled typed a character through its key down: the WM_CHAR that
    /// TranslateMessage queued for it is the same character, not a second one.
    char_taken: bool,
    dark: bool,
    reduce_motion: bool,
    popups: Vec<ffi::Menu>,
    recent: ffi::Menu,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
    static OPENER: RefCell<Option<Opener>> = const { RefCell::new(None) };
    static LAUNCH: RefCell<Option<Launch>> = const { RefCell::new(None) };
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    static QUIT_AFTER: Cell<Option<f64>> = const { Cell::new(None) };
    static RECENT: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static BAR: RefCell<Vec<menu::Menu>> = const { RefCell::new(Vec::new()) };
    /// Frames handed to the screen, and the frames Direct2D refused or asked to be made again
    /// for: what the live-window self test counts.
    static PRESENTS: Cell<(u64, u64, u64)> = const { Cell::new((0, 0, 0)) };
    /// The modifier keys the self test says are held, instead of the keyboard's.
    static HELD_OVERRIDE: Cell<Option<Held>> = const { Cell::new(None) };
}

/// Frames presented, frames that failed, and times the target was lost, since the start.
pub(crate) fn present_counts() -> (u64, u64, u64) {
    PRESENTS.with(Cell::get)
}

/// Makes the window procedure see `held` as the modifier keys, or the keyboard again (`None`).
pub(crate) fn override_held(held: Option<Held>) {
    HELD_OVERRIDE.with(|h| h.set(held));
}

/// The density the window works at, which is the system's until a WM_DPICHANGED says another.
pub(crate) fn window_dpi(hwnd: Hwnd) -> Option<u32> {
    with_win(hwnd, |w| w.dpi)
}

/// Pixels per point of the window's Direct2D target, if it has one.
pub(crate) fn target_scale(hwnd: Hwnd) -> Option<f64> {
    with_win(hwnd, |w| w.target.as_ref().map(Target::device_scale)).flatten()
}

/// The clipboard's text, as the window's own Paste reads it.
pub(crate) fn clipboard_text(hwnd: Hwnd) -> Option<String> {
    ffi::clipboard_text(hwnd)
}

/// Runs `f` on the window `hwnd`. A callback that arrives while another one runs gets `None`
/// instead of aliasing the host.
fn with_win<R>(hwnd: Hwnd, f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    WINDOWS.with(|w| {
        let mut guard = w.try_borrow_mut().ok()?;
        let win = guard.iter_mut().find(|x| x.hwnd == hwnd)?;
        Some(f(win))
    })
}

fn extensions() -> Vec<String> {
    LAUNCH.with(|l| {
        l.borrow()
            .as_ref()
            .map(|l| l.extensions.clone())
            .unwrap_or_default()
    })
}

fn has_extension(path: &Path, list: &[String]) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    list.contains(&ext)
}

fn takes(path: &Path) -> bool {
    has_extension(path, &extensions())
}

fn app_name() -> String {
    LAUNCH.with(|l| {
        l.borrow()
            .as_ref()
            .map_or_else(|| "Exodus".to_string(), |l| l.name.clone())
    })
}

// -- geometry ------------------------------------------------------------------------------------

fn size_points(hwnd: Hwnd, dpi: u32) -> Size {
    let (w, h) = ffi::client_size(hwnd);
    Size {
        width: input::to_points(f64::from(w), dpi),
        height: input::to_points(f64::from(h), dpi),
    }
}

fn point_of(x: i32, y: i32, dpi: u32) -> Point {
    Point {
        x: input::to_points(f64::from(x), dpi),
        y: input::to_points(f64::from(y), dpi),
    }
}

/// The signed client coordinates a mouse message carries in its lParam.
fn xy(l: isize) -> (i32, i32) {
    (
        i32::from((l & 0xFFFF) as u16 as i16),
        i32::from(((l >> 16) & 0xFFFF) as u16 as i16),
    )
}

fn held() -> Held {
    if let Some(h) = HELD_OVERRIDE.with(Cell::get) {
        return h;
    }
    Held {
        shift: ffi::key_down(i32::from(keys::VK_SHIFT)),
        ctrl: ffi::key_down(i32::from(keys::VK_CONTROL)),
        alt: ffi::key_down(i32::from(keys::VK_MENU)),
        right_alt: ffi::key_down(i32::from(keys::VK_RMENU)),
    }
}

fn mods() -> Modifiers {
    keys::modifiers(held(), 0)
}

// -- dispatching -----------------------------------------------------------------------------------

fn redraw(hwnd: Hwnd) {
    ffi::invalidate(hwnd);
}

fn dispatch(hwnd: Hwnd, event: Event) {
    if with_win(hwnd, |w| w.host.event(event)) == Some(true) {
        redraw(hwnd);
    }
    sync_clock(hwnd);
    after_input(hwnd);
}

/// Starts or stops the frame clock to match what the host wants.
fn sync_clock(hwnd: Hwnd) {
    let Some((want, running)) = with_win(hwnd, |w| (w.host.animating(), w.clock)) else {
        return;
    };
    if want == running {
        return;
    }
    if want {
        ffi::set_timer(hwnd, TIMER_FRAME, FRAME_MS);
    } else {
        ffi::kill_timer(hwnd, TIMER_FRAME);
    }
    with_win(hwnd, |w| w.clock = want);
}

fn window_title(name: &str, edited: bool) -> String {
    if edited {
        format!("*{name}")
    } else {
        name.to_string()
    }
}

/// After the application had an event, an action or an answer: the title shows whether the
/// document is edited, and what the application asked of the window is done.
fn after_input(hwnd: Hwnd) {
    let Some((edited, requests)) = with_win(hwnd, |w| (w.host.edited(), w.host.requests())) else {
        return;
    };
    let retitle = with_win(hwnd, |w| {
        let title = window_title(&w.host.title(), edited);
        let changed = title != w.title || edited != w.edited;
        w.edited = edited;
        w.title.clone_from(&title);
        changed.then_some(title)
    })
    .flatten();
    if let Some(t) = retitle {
        ffi::set_title(hwnd, &t);
    }
    for r in requests {
        selftest::note(&format!("request {r:?}"));
        match r {
            Request::Close => {
                // After this callback: closing drops the application, which is still on the
                // stack here.
                ffi::post_message(hwnd, WM_CLOSE_LATER, 0, 0);
            }
            Request::OpenPanel => run_open_dialog(hwnd),
            Request::OpenExample => open_builtin(false),
            Request::KeepOpen => QUITTING.with(|q| q.set(false)),
            Request::SavePanel {
                directory,
                name,
                extension,
            } => {
                let chosen = ffi::save_dialog(hwnd, directory.as_deref(), &name, &extension);
                if chosen.is_none() {
                    QUITTING.with(|q| q.set(false));
                }
                let open: Vec<PathBuf> = WINDOWS.with(|w| {
                    w.try_borrow()
                        .map(|g| {
                            g.iter()
                                .filter(|x| x.hwnd != hwnd)
                                .filter_map(|x| x.path.clone())
                                .collect()
                        })
                        .unwrap_or_default()
                });
                if with_win(hwnd, |w| w.host.save_panel_done(chosen, &open)) == Some(true) {
                    redraw(hwnd);
                }
                sync_clock(hwnd);
                after_input(hwnd);
            }
            Request::TitleDoubleClick => {
                let (style, before) = (ffi::window_style(hwnd), ffi::is_maximized(hwnd));
                let (sent, fell_back) = ffi::maximize_toggle(hwnd);
                selftest::note(&format!(
                    "maximize_toggle: style {style:#010x} zoomed {before} -> SendMessage returned {sent}, ShowWindow fallback needed {fell_back}, style {:#010x} zoomed {}",
                    ffi::window_style(hwnd),
                    ffi::is_maximized(hwnd)
                ));
            }
            Request::WindowDrag => ffi::begin_window_drag(hwnd),
            Request::Perform(action) => run_action(hwnd, action),
            Request::CopyText(text) => {
                ffi::clipboard_set(hwnd, &[ffi::ClipItem::Text(text)]);
            }
            Request::Moved(path) => {
                let path = paths::normalize(&path);
                let title = with_win(hwnd, |w| {
                    w.path = Some(path.clone());
                    window_title(&w.host.title(), w.edited)
                });
                if let Some(t) = title {
                    with_win(hwnd, |w| w.title.clone_from(&t));
                    ffi::set_title(hwnd, &t);
                }
                note_recent(&path);
            }
        }
    }
}

/// The clipboard format a figure's type identifier goes under.
fn clipboard_format(uti: &str) -> Option<&'static str> {
    match uti {
        "public.png" => Some("PNG"),
        "com.adobe.pdf" => Some("application/pdf"),
        _ => None,
    }
}

/// Carries out `action` on the window `hwnd`: what a menu item does, and what a context menu
/// item asks for through [`Request::Perform`].
fn run_action(hwnd: Hwnd, action: Action) {
    let pasted = if action == Action::Paste {
        ffi::clipboard_text(hwnd)
    } else {
        None
    };
    let Some(done) = with_win(hwnd, |w| w.host.perform(action, pasted.as_deref())) else {
        return;
    };
    if let Some(t) = &done.copied {
        ffi::clipboard_set(hwnd, &[ffi::ClipItem::Text(t.clone())]);
    }
    if !done.copied_data.is_empty() {
        let items: Vec<ffi::ClipItem> = done
            .copied_data
            .iter()
            .filter_map(|(uti, bytes)| {
                clipboard_format(uti).map(|n| ffi::ClipItem::Named(n, bytes.clone()))
            })
            .collect();
        ffi::clipboard_set(hwnd, &items);
    }
    if done.redraw == Redraw::Yes {
        redraw(hwnd);
    }
    sync_clock(hwnd);
    after_input(hwnd);
    if done.close_window {
        ffi::post_message(hwnd, ffi::WM_CLOSE, 0, 0);
    }
}

// -- menus ---------------------------------------------------------------------------------------------

fn build_menus() -> (ffi::Menu, Vec<ffi::Menu>, ffi::Menu) {
    let bar = ffi::create_menu_bar();
    let mut popups = Vec::new();
    let mut recent = 0;
    BAR.with(|b| {
        for m in b.borrow().iter() {
            let popup = ffi::create_popup();
            for e in &m.entries {
                match e {
                    Entry::Separator => ffi::menu_separator(popup),
                    Entry::Recent => {
                        recent = ffi::create_popup();
                        ffi::menu_submenu(popup, recent, "Open &Recent");
                    }
                    Entry::Command {
                        command,
                        title,
                        key,
                    } => ffi::menu_item(
                        popup,
                        menu::command_id(*command),
                        &menu::item_text(title, *key),
                    ),
                }
            }
            ffi::menu_submenu(bar, popup, &m.title);
            popups.push(popup);
        }
    });
    (bar, popups, recent)
}

/// Brings every item of the window's menus to what the application says now.
fn refresh_menus(hwnd: Hwnd) {
    let Some((popups, recent)) = with_win(hwnd, |w| (w.popups.clone(), w.recent)) else {
        return;
    };
    let entries: Vec<Vec<Entry>> =
        BAR.with(|b| b.borrow().iter().map(|m| m.entries.clone()).collect());
    for (popup, entries) in popups.iter().zip(&entries) {
        for e in entries {
            let Entry::Command {
                command: Command::App(action),
                title,
                key,
            } = e
            else {
                continue;
            };
            let st = with_win(hwnd, |w| w.host.menu_state(*action)).unwrap_or_default();
            let text = st.title.unwrap_or_else(|| (*title).to_string());
            ffi::menu_update(
                *popup,
                menu::command_id(Command::App(*action)),
                st.enabled,
                st.checked,
                &menu::item_text(&text, *key),
            );
        }
    }
    if recent != 0 {
        ffi::menu_clear(recent);
        let list = RECENT.with(|r| r.borrow().clone());
        if list.is_empty() {
            ffi::menu_item(recent, 0, "(None)");
            ffi::menu_update(recent, 0, false, false, "(None)");
        }
        for (i, p) in list.iter().enumerate().take(menu::MAX_RECENT) {
            let name = p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            ffi::menu_item(
                recent,
                menu::command_id(Command::Recent(i)),
                &format!("&{} {name}", (i + 1) % 10),
            );
        }
    }
}

fn run_command(hwnd: Hwnd, command: Command) {
    match command {
        Command::App(a) => {
            // As on the Mac, a disabled item does nothing.
            let enabled = with_win(hwnd, |w| w.host.menu_state(a).enabled).unwrap_or(false);
            if enabled {
                run_action(hwnd, a);
            }
        }
        Command::Open => run_open_dialog(hwnd),
        Command::Import => run_import_dialog(hwnd),
        Command::Recent(i) => {
            if let Some(p) = RECENT.with(|r| r.borrow().get(i).cloned()) {
                open_path(&p);
            }
        }
        Command::CloseWindow => ffi::post_message(hwnd, ffi::WM_CLOSE, 0, 0),
        Command::Exit => quit(),
        Command::About => ffi::message_box(
            hwnd,
            &format!("About {}", app_name()),
            &format!(
                "{} {}\nA native replacement for Origin Pro.",
                app_name(),
                env!("CARGO_PKG_VERSION")
            ),
        ),
    }
}

// -- recent documents, opening ---------------------------------------------------------------------------

fn recent_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Exodus").join("recent.txt"))
}

fn load_recent() {
    let list = recent_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| paths::parse_recent(&s))
        .unwrap_or_default();
    RECENT.with(|r| *r.borrow_mut() = list);
}

fn note_recent(path: &Path) {
    RECENT.with(|r| {
        let mut r = r.borrow_mut();
        paths::push_recent(&mut r, path.to_path_buf(), menu::MAX_RECENT);
        if let Some(f) = recent_file() {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(f, paths::format_recent(&r));
        }
    });
    ffi::add_recent_document(path);
}

fn types_filter() -> Vec<(String, String)> {
    let exts = extensions();
    let pattern = exts
        .iter()
        .map(|e| format!("*.{e}"))
        .collect::<Vec<_>>()
        .join(";");
    vec![
        (format!("{} projects", app_name()), pattern),
        ("All files".to_string(), "*.*".to_string()),
    ]
}

fn run_open_dialog(owner: Hwnd) {
    let types = types_filter();
    for p in ffi::open_dialog(owner, "Open", &types, true) {
        open_path(&p);
    }
}

fn run_import_dialog(hwnd: Hwnd) {
    let exts = LAUNCH.with(|l| {
        l.borrow()
            .as_ref()
            .map(|l| l.import_extensions.clone())
            .unwrap_or_default()
    });
    let pattern = exts
        .iter()
        .map(|e| format!("*.{e}"))
        .collect::<Vec<_>>()
        .join(";");
    let types = vec![
        ("Data files".to_string(), pattern),
        ("All files".to_string(), "*.*".to_string()),
    ];
    let files = ffi::open_dialog(hwnd, "Import", &types, true);
    if !files.is_empty() {
        dispatch(hwnd, Event::Files(files));
    }
}

/// Built-in windows have no on-disk identity. Neither enters Open Recent.
fn open_builtin(welcome: bool) {
    use exodus_shell::Open;
    let target = if welcome {
        Open::Welcome
    } else {
        Open::Example
    };
    let made = OPENER.with(|o| o.borrow_mut().as_mut().map(|f| f(target)));
    match made {
        Some(Ok(host)) => {
            let _ = open_window(host, None, welcome);
        }
        Some(Err(e)) => ffi::message_box(0, &app_name(), &e),
        None => {}
    }
}

/// Opens `path` in a window of its own, or brings its window forward when it is open already.
pub fn open_path(path: &Path) {
    let path = paths::normalize(path);
    let open = WINDOWS.with(|w| {
        w.borrow()
            .iter()
            .find(|x| x.path.as_deref() == Some(path.as_path()))
            .map(|x| x.hwnd)
    });
    if let Some(hwnd) = open {
        ffi::show_window(hwnd);
        return;
    }
    let made = OPENER.with(|o| {
        o.borrow_mut()
            .as_mut()
            .map(|f| f(exodus_shell::Open::File(&path)))
    });
    match made {
        None => {}
        Some(Ok(host)) => {
            if open_window(host, Some(path.clone()), false).is_ok() {
                note_recent(&path);
            }
        }
        Some(Err(e)) => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            );
            ffi::message_box(
                0,
                &app_name(),
                &format!("\u{201c}{name}\u{201d} cannot be opened.\n\n{e}"),
            );
        }
    }
}

// -- quitting ----------------------------------------------------------------------------------------------

/// Quitting with unsaved changes: the first window that holds some comes forward and asks;
/// quitting goes on once it closes, and stops if the person cancels.
fn quit() {
    let first = WINDOWS.with(|w| {
        w.try_borrow()
            .ok()
            .map(|g| g.iter().find(|x| x.host.needs_asking()).map(|x| x.hwnd))
    });
    // The windows cannot be asked now (a callback inside another): do not quit unasked.
    let Some(first) = first else {
        QUITTING.with(|q| q.set(false));
        return;
    };
    let Some(hwnd) = first else {
        QUITTING.with(|q| q.set(false));
        ffi::post_quit(0);
        return;
    };
    QUITTING.with(|q| q.set(true));
    ffi::show_window(hwnd);
    if with_win(hwnd, |w| w.host.should_close()) == Some(true) {
        ffi::post_message(hwnd, WM_CLOSE_LATER, 0, 0);
    } else {
        redraw(hwnd);
        sync_clock(hwnd);
        after_input(hwnd);
    }
}

// -- drawing -----------------------------------------------------------------------------------------------

fn paint(hwnd: Hwnd) {
    ffi::paint(hwnd, || {
        with_win(hwnd, |w| {
            let (pw, ph) = ffi::client_size(hwnd);
            if pw <= 0 || ph <= 0 {
                return;
            }
            let size = size_points(hwnd, w.dpi);
            let Win {
                target,
                host,
                dpi,
                hwnd,
                ..
            } = w;
            if target.is_none() {
                *target = Target::for_window(*hwnd, pw as u32, ph as u32, *dpi).ok();
                host.device_lost();
            }
            let Some(t) = target.as_ref() else {
                return;
            };
            t.begin();
            t.clear(Color::WHITE);
            host.draw(t, size);
            match t.end() {
                ffi::End::Done => PRESENTS.with(|p| {
                    let (a, b, c) = p.get();
                    p.set((a + 1, b, c));
                }),
                ffi::End::RecreateTarget => {
                    PRESENTS.with(|p| {
                        let (a, b, c) = p.get();
                        p.set((a, b, c + 1));
                    });
                    *target = None;
                    ffi::invalidate(*hwnd);
                }
                ffi::End::Failed => {
                    PRESENTS.with(|p| {
                        let (a, b, c) = p.get();
                        p.set((a, b + 1, c));
                    });
                    eprintln!("exodus: Direct2D could not present the frame");
                }
            }
        });
    });
    sync_clock(hwnd);
}

// -- mouse -----------------------------------------------------------------------------------------------------

fn button_index(b: MouseButton) -> usize {
    match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Other => 2,
    }
}

fn mouse_down(hwnd: Hwnd, l: isize, button: MouseButton) {
    let (x, y) = xy(l);
    let (time, half) = ffi::double_click();
    let Some((pos, clicks)) = with_win(hwnd, |w| {
        w.down[button_index(button)] = true;
        if w.last_button != Some(button) {
            w.clicks.reset();
        }
        w.last_button = Some(button);
        let clicks = w.clicks.press(
            ffi::tick_ms(),
            Point {
                x: f64::from(x),
                y: f64::from(y),
            },
            time,
            half,
        );
        if let Some(t) = &w.tooltip {
            t.hide();
        }
        (point_of(x, y, w.dpi), clicks)
    }) else {
        return;
    };
    ffi::capture(hwnd, true);
    ffi::set_focus(hwnd);
    selftest::note(&format!(
        "mouse down {button:?} at client px ({x}, {y}) = {pos:?}, click count {clicks}"
    ));
    dispatch(
        hwnd,
        Event::MouseDown {
            pos,
            button,
            mods: mods(),
            clicks,
        },
    );
}

fn mouse_up(hwnd: Hwnd, l: isize, button: MouseButton) {
    let (x, y) = xy(l);
    let Some((pos, any_down)) = with_win(hwnd, |w| {
        w.down[button_index(button)] = false;
        (point_of(x, y, w.dpi), w.down.iter().any(|d| *d))
    }) else {
        return;
    };
    if !any_down {
        ffi::capture(hwnd, false);
    }
    dispatch(
        hwnd,
        Event::MouseUp {
            pos,
            button,
            mods: mods(),
        },
    );
}

fn mouse_move(hwnd: Hwnd, l: isize) {
    let (x, y) = xy(l);
    let Some((pos, down, need_track)) = with_win(hwnd, |w| {
        let pos = point_of(x, y, w.dpi);
        w.last_pos = pos;
        let need = !w.tracking;
        w.tracking = true;
        if let Some(t) = &w.tooltip {
            t.hide();
        }
        let button = [MouseButton::Left, MouseButton::Right, MouseButton::Other]
            .into_iter()
            .find(|b| w.down[button_index(*b)]);
        (pos, button, need)
    }) else {
        return;
    };
    if need_track {
        ffi::track_mouse_leave(hwnd);
    }
    ffi::set_timer(hwnd, TIMER_TIP, TIP_MS);
    let mods = mods();
    let event = match down {
        Some(button) => Event::MouseDrag { pos, button, mods },
        None => Event::MouseMove { pos, mods },
    };
    dispatch(hwnd, event);
}

fn mouse_wheel(hwnd: Hwnd, w: usize, l: isize, horizontal: bool) {
    let delta = i32::from(((w >> 16) & 0xFFFF) as u16 as i16);
    let flags = w & 0xFFFF;
    // The lParam of a wheel message is the pointer in screen pixels, where it was when the
    // wheel turned; the cursor's position now may be elsewhere already.
    let (sx, sy) = xy(l);
    let (cx, cy) = ffi::screen_to_client(hwnd, sx, sy);
    let Some(pos) = with_win(hwnd, |win| point_of(cx, cy, win.dpi)) else {
        return;
    };
    let mods = mods();
    // MK_CONTROL: the pinch of a precision touchpad, or Control with the wheel.
    if flags & 0x8 != 0 && !horizontal {
        dispatch(
            hwnd,
            Event::Magnify {
                pos,
                delta: input::zoom_of_wheel(delta),
                mods,
            },
        );
        return;
    }
    let (d, precise) = input::wheel(delta, ffi::wheel_scroll_lines());
    // Shift with the wheel scrolls sideways, as AppKit makes it. A horizontal wheel tilts the
    // other way round: its positive is right, the scene's positive dx is content to the right.
    let (dx, dy) = if horizontal {
        (-d, 0.0)
    } else if flags & 0x4 != 0 {
        (d, 0.0)
    } else {
        (0.0, d)
    };
    dispatch(
        hwnd,
        Event::Scroll {
            pos,
            dx,
            dy,
            precise,
            mods,
            phase: ScrollPhase::None,
        },
    );
}

// -- keyboard ----------------------------------------------------------------------------------------------------

/// Whether the virtual key types a character (as opposed to moving, editing or commanding).
fn types_text(vk: u16) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
        || vk == keys::VK_SPACE
}

fn key_down(hwnd: Hwnd, w: usize, l: isize, system: bool) -> Option<isize> {
    let vk = w as u16;
    with_win(hwnd, |win| win.char_taken = false);
    let scan = ((l >> 16) & 0xFF) as u32;
    let extended = (l >> 24) & 1 != 0;
    let repeat = (l >> 30) & 1 != 0;
    let m = keys::modifiers(held(), vk);
    // A key equivalent of the menu bar fires first, if its item is on.
    if m.cmd || m.alt {
        let bar = BAR.with(|b| b.borrow().clone());
        if let Some(command) = menu::find_accelerator(&bar, vk, m) {
            run_command(hwnd, command);
            return Some(0);
        }
    }
    // Alt combinations the application does not use are the system's: menu mnemonics, Alt+F4.
    if system
        && !matches!(
            vk,
            keys::VK_PRIOR
                | keys::VK_NEXT
                | keys::VK_LEFT
                | keys::VK_RIGHT
                | keys::VK_UP
                | keys::VK_DOWN
                | keys::VK_HOME
                | keys::VK_END
        )
    {
        return None;
    }
    let key = keys::mac_key_code(vk, extended)?;
    let text_mode = !m.cmd
        && !m.ctrl
        && with_win(hwnd, |win| {
            win.marked.is_some() || win.host.text_field().is_some()
        })
        .unwrap_or(false);
    // Characters go to WM_CHAR and the input method while a text field has the keyboard.
    if text_mode && types_text(vk) {
        return Some(0);
    }
    let text = if m.cmd || !text_mode {
        ffi::key_text(u32::from(vk), scan)
    } else {
        String::new()
    };
    // TranslateMessage queued this key's character before the key down arrived here. When the
    // key down carries it as text, and the application may start a text field with it, the
    // WM_CHAR that follows would type it a second time.
    let taken = !text_mode && !m.cmd && !m.ctrl && types_text(vk) && !text.is_empty();
    with_win(hwnd, |win| win.char_taken = taken);
    dispatch(
        hwnd,
        Event::KeyDown {
            text,
            key,
            mods: m,
            repeat,
        },
    );
    Some(0)
}

fn on_char(hwnd: Hwnd, w: usize) {
    if with_win(hwnd, |win| std::mem::take(&mut win.char_taken)) == Some(true) {
        return;
    }
    let unit = w as u16;
    let in_field = with_win(hwnd, |win| {
        win.marked.is_some() || win.host.text_field().is_some()
    })
    .unwrap_or(false);
    if !in_field {
        return;
    }
    let ch = match unit {
        0xD800..=0xDBFF => {
            with_win(hwnd, |win| win.high_surrogate = Some(unit));
            return;
        }
        0xDC00..=0xDFFF => {
            let high = with_win(hwnd, |win| win.high_surrogate.take()).flatten();
            let Some(high) = high else { return };
            char::decode_utf16([high, unit]).next().and_then(Result::ok)
        }
        u => char::from_u32(u32::from(u)),
    };
    let Some(c) = ch else { return };
    if c.is_control() {
        return;
    }
    dispatch(hwnd, Event::Text(c.to_string()));
}

fn utf16_to_char_index(s: &str, units: usize) -> usize {
    let mut seen = 0;
    for (i, c) in s.chars().enumerate() {
        if seen >= units {
            return i;
        }
        seen += c.len_utf16();
    }
    s.chars().count()
}

fn place_ime(hwnd: Hwnd) {
    let rect = with_win(hwnd, |w| w.host.text_field().map(|r| (r, w.dpi))).flatten();
    if let Some((r, dpi)) = rect {
        let s = input::scale_for(dpi);
        ffi::ime_place(hwnd, (r.x * s) as i32, ((r.y + r.height) * s) as i32);
    }
}

fn on_ime_composition(hwnd: Hwnd, flags: u32) {
    let (comp, result) = ffi::ime_strings(hwnd, flags);
    if let Some(text) = result {
        with_win(hwnd, |w| w.marked = None);
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if !clean.is_empty() {
            dispatch(hwnd, Event::Text(clean));
        }
    }
    if let Some((text, cursor, _)) = comp {
        with_win(hwnd, |w| {
            w.marked = (!text.is_empty()).then_some(Marked);
        });
        let at = utf16_to_char_index(&text, cursor);
        dispatch(
            hwnd,
            Event::Compose {
                selected: at..at,
                text,
            },
        );
    }
    place_ime(hwnd);
}

// -- the window procedure ---------------------------------------------------------------------------------------------

fn cursor_id(c: Cursor) -> usize {
    match c {
        Cursor::Arrow => 32512,
        Cursor::PointingHand => 32649,
        // Windows has no grabbing hand; the four arrows are its move cursor.
        Cursor::OpenHand | Cursor::ClosedHand => 32646,
        Cursor::IBeam => 32513,
        Cursor::ResizeLeftRight => 32644,
        Cursor::ResizeUpDown => 32645,
        Cursor::Crosshair => 32515,
    }
}

extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        ffi::WM_ERASEBKGND => 1,
        ffi::WM_PAINT => {
            paint(hwnd);
            0
        }
        ffi::WM_SIZE => {
            // SIZE_MINIMIZED.
            if w != 1 {
                let (pw, ph) = ffi::client_size(hwnd);
                let size = with_win(hwnd, |win| {
                    if let Some(t) = &win.target {
                        t.resize(pw.max(1) as u32, ph.max(1) as u32);
                    }
                    size_points(hwnd, win.dpi)
                });
                if let Some(size) = size {
                    dispatch(hwnd, Event::Resize(size));
                    redraw(hwnd);
                }
            }
            0
        }
        ffi::WM_DPICHANGED => {
            let dpi = ((w >> 16) & 0xFFFF) as u32;
            with_win(hwnd, |win| {
                win.dpi = dpi;
                if let Some(t) = &win.target {
                    t.set_dpi(dpi);
                }
            });
            ffi::set_window_rect(hwnd, ffi::rect_from_lparam(l));
            if let Some(size) = with_win(hwnd, |win| size_points(hwnd, win.dpi)) {
                dispatch(hwnd, Event::Resize(size));
            }
            redraw(hwnd);
            0
        }
        ffi::WM_SETTINGCHANGE => {
            let (dark, options) = ffi::display_settings();
            let reduce = ffi::reduce_motion();
            let (dark_changed, reduce_changed) = with_win(hwnd, |win| {
                let r = (win.dark != dark, win.reduce_motion != reduce);
                win.dark = dark;
                win.reduce_motion = reduce;
                r
            })
            .unwrap_or((false, false));
            if dark_changed {
                ffi::set_dark_title_bar(hwnd, dark);
                dispatch(
                    hwnd,
                    Event::AppearanceChanged(if dark {
                        Appearance::Dark
                    } else {
                        Appearance::Light
                    }),
                );
            }
            if reduce_changed {
                dispatch(hwnd, Event::ReduceMotionChanged(reduce));
            }
            dispatch(hwnd, Event::DisplayOptionsChanged(options));
            ffi::def_window_proc(hwnd, msg, w, l)
        }
        ffi::WM_ACTIVATEAPP => {
            // wParam is TRUE when this application becomes the active one.
            if w != 0 {
                dispatch(hwnd, Event::Activated);
            }
            0
        }
        ffi::WM_SETCURSOR => {
            // HTCLIENT.
            if (l & 0xFFFF) == 1 {
                let c = with_win(hwnd, |win| win.host.cursor()).unwrap_or_default();
                ffi::set_system_cursor(cursor_id(c));
                1
            } else {
                ffi::def_window_proc(hwnd, msg, w, l)
            }
        }
        ffi::WM_LBUTTONDOWN => {
            mouse_down(hwnd, l, MouseButton::Left);
            0
        }
        ffi::WM_LBUTTONUP => {
            mouse_up(hwnd, l, MouseButton::Left);
            0
        }
        ffi::WM_RBUTTONDOWN => {
            mouse_down(hwnd, l, MouseButton::Right);
            0
        }
        ffi::WM_RBUTTONUP => {
            mouse_up(hwnd, l, MouseButton::Right);
            0
        }
        ffi::WM_MBUTTONDOWN | ffi::WM_XBUTTONDOWN => {
            mouse_down(hwnd, l, MouseButton::Other);
            if msg == ffi::WM_XBUTTONDOWN { 1 } else { 0 }
        }
        ffi::WM_MBUTTONUP | ffi::WM_XBUTTONUP => {
            mouse_up(hwnd, l, MouseButton::Other);
            if msg == ffi::WM_XBUTTONUP { 1 } else { 0 }
        }
        ffi::WM_CAPTURECHANGED => {
            with_win(hwnd, |win| win.down = [false; 3]);
            0
        }
        ffi::WM_MOUSEMOVE => {
            mouse_move(hwnd, l);
            0
        }
        ffi::WM_MOUSELEAVE => {
            with_win(hwnd, |win| {
                win.tracking = false;
                if let Some(t) = &win.tooltip {
                    t.hide();
                }
            });
            ffi::kill_timer(hwnd, TIMER_TIP);
            0
        }
        ffi::WM_MOUSEWHEEL => {
            mouse_wheel(hwnd, w, l, false);
            0
        }
        ffi::WM_MOUSEHWHEEL => {
            mouse_wheel(hwnd, w, l, true);
            0
        }
        ffi::WM_KEYDOWN => {
            key_down(hwnd, w, l, false).unwrap_or_else(|| ffi::def_window_proc(hwnd, msg, w, l))
        }
        ffi::WM_SYSKEYDOWN => {
            key_down(hwnd, w, l, true).unwrap_or_else(|| ffi::def_window_proc(hwnd, msg, w, l))
        }
        ffi::WM_CHAR => {
            on_char(hwnd, w);
            0
        }
        ffi::WM_IME_STARTCOMPOSITION => {
            // The composition is drawn by the application, at the caret.
            place_ime(hwnd);
            0
        }
        ffi::WM_IME_COMPOSITION => {
            on_ime_composition(hwnd, l as u32);
            0
        }
        ffi::WM_IME_ENDCOMPOSITION => {
            if with_win(hwnd, |win| win.marked.take()).flatten().is_some() {
                dispatch(
                    hwnd,
                    Event::Compose {
                        text: String::new(),
                        selected: 0..0,
                    },
                );
            }
            0
        }
        ffi::WM_TIMER => {
            match w {
                TIMER_FRAME => {
                    let now = ffi::media_time();
                    if with_win(hwnd, |win| win.host.advance(now)) == Some(true) {
                        redraw(hwnd);
                    }
                    sync_clock(hwnd);
                    after_input(hwnd);
                }
                TIMER_TIP => {
                    ffi::kill_timer(hwnd, TIMER_TIP);
                    let tip = with_win(hwnd, |win| {
                        let at = win.last_pos;
                        win.host.tooltip(at).map(|t| (t, at, win.dpi))
                    })
                    .flatten();
                    if let Some((text, at, dpi)) = tip {
                        let s = input::scale_for(dpi);
                        with_win(hwnd, |win| {
                            if let Some(t) = &win.tooltip {
                                t.show(&text, (at.x * s) as i32, (at.y * s) as i32);
                            }
                        });
                    }
                }
                TIMER_SELFTEST => crate::selftest::tick(hwnd),
                TIMER_QUIT => {
                    ffi::kill_timer(hwnd, TIMER_QUIT);
                    QUITTING.with(|q| q.set(true));
                    ffi::post_quit(0);
                }
                _ => {}
            }
            0
        }
        ffi::WM_COMMAND => {
            // Menu items only: accelerators are matched with the keys themselves.
            if (w >> 16) == 0
                && let Some(c) = menu::command_of((w & 0xFFFF) as u16)
            {
                run_command(hwnd, c);
            }
            0
        }
        ffi::WM_INITMENUPOPUP => {
            refresh_menus(hwnd);
            0
        }
        ffi::WM_DROPFILES => {
            let (files, _) = ffi::take_dropped_files(w);
            let (documents, data): (Vec<PathBuf>, Vec<PathBuf>) =
                files.into_iter().partition(|p| takes(p));
            for p in &documents {
                open_path(p);
            }
            if !data.is_empty() {
                dispatch(hwnd, Event::Files(data));
            }
            0
        }
        ffi::WM_CLOSE => {
            // The close button, Close Window and Close Tab with no tab ask the application
            // first: a document with unsaved changes stays open while it asks the person.
            let Some(ok) = with_win(hwnd, |win| win.host.should_close()) else {
                // A callback inside another: stay open rather than close without asking.
                return 0;
            };
            if ok {
                ffi::destroy_window(hwnd);
            } else {
                redraw(hwnd);
                sync_clock(hwnd);
                after_input(hwnd);
            }
            0
        }
        WM_CLOSE_LATER => {
            ffi::destroy_window(hwnd);
            0
        }
        ffi::WM_DESTROY => {
            let (gone, left) = WINDOWS.with(|w| {
                let Ok(mut g) = w.try_borrow_mut() else {
                    return (None, true);
                };
                let gone = g.iter().position(|x| x.hwnd == hwnd).map(|i| g.remove(i));
                (gone, !g.is_empty())
            });
            if let Some(win) = gone {
                ffi::kill_timer(hwnd, TIMER_FRAME);
                ffi::kill_timer(hwnd, TIMER_TIP);
                drop(win);
            }
            if !left {
                ffi::post_quit(0);
            } else if QUITTING.with(Cell::get) {
                quit();
            }
            0
        }
        _ => ffi::def_window_proc(hwnd, msg, w, l),
    }
}

// -- opening windows ------------------------------------------------------------------------------------------------------

fn open_window(host: Box<dyn Host>, path: Option<PathBuf>, welcome: bool) -> Result<Hwnd, Error> {
    let size = host.initial_size();
    let title = window_title(&host.title(), false);
    // The first window opens where the system puts it, every later one a little further, which
    // is what CW_USEDEFAULT does.
    let hwnd = ffi::create_window(CLASS, &title, size.width, size.height, None)?;
    let dpi = ffi::dpi_of(hwnd);
    // The window was sized for 96 DPI: size its client area for the density it opened on.
    ffi::set_client_size(
        hwnd,
        input::to_pixels(size.width, dpi),
        input::to_pixels(size.height, dpi),
    );
    let (dark, options) = ffi::display_settings();
    ffi::set_dark_title_bar(hwnd, dark);
    let (bar, popups, recent) = build_menus();
    ffi::set_menu(hwnd, bar);
    ffi::accept_drops(hwnd);
    let reduce = ffi::reduce_motion();
    let win = Win {
        welcome,
        hwnd,
        path,
        host,
        target: None,
        dpi,
        marked: None,
        clock: false,
        edited: false,
        title,
        clicks: ClickCounter::default(),
        last_button: None,
        down: [false; 3],
        tracking: false,
        last_pos: Point { x: 0.0, y: 0.0 },
        tooltip: Tooltip::new(hwnd),
        high_surrogate: None,
        char_taken: false,
        dark,
        reduce_motion: reduce,
        popups,
        recent,
    };
    WINDOWS.with(|w| w.borrow_mut().push(win));
    ffi::show_window(hwnd);
    if let Some(secs) = QUIT_AFTER.with(Cell::take) {
        ffi::set_timer(hwnd, TIMER_QUIT, (secs * 1000.0) as u32);
    }
    crate::selftest::attach(hwnd);
    dispatch(
        hwnd,
        Event::AppearanceChanged(if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        }),
    );
    dispatch(hwnd, Event::ReduceMotionChanged(reduce));
    dispatch(hwnd, Event::DisplayOptionsChanged(options));
    if let Some(size) = with_win(hwnd, |w| size_points(hwnd, w.dpi)) {
        dispatch(hwnd, Event::Resize(size));
    }
    // Retire the welcome window only once a document opens successfully.
    if !welcome {
        WINDOWS.with(|w| {
            if let Some(home) = w.borrow_mut().iter_mut().find(|win| win.welcome) {
                home.welcome = false;
                ffi::post_message(home.hwnd, WM_CLOSE_LATER, 0, 0);
            }
        });
    }
    Ok(hwnd)
}

/// Makes the process quit `seconds` after the first window opens.
pub fn quit_after(seconds: f64) {
    QUIT_AFTER.with(|q| q.set(Some(seconds)));
}

/// Starts the application: registers the window class, opens `initial`, runs the message loop.
pub fn run(
    launch: Launch,
    opener: Option<Opener>,
    initial: Vec<(Option<PathBuf>, Box<dyn Host>)>,
) -> Result<(), Error> {
    ffi::set_process_dpi_aware();
    ffi::init_com();
    ffi::register_class(CLASS, wnd_proc)?;
    let welcome = launch.welcome_if_empty && initial.is_empty();
    BAR.with(|b| *b.borrow_mut() = menu::menu_bar(&launch.name));
    LAUNCH.with(|l| *l.borrow_mut() = Some(launch));
    OPENER.with(|o| *o.borrow_mut() = opener);
    load_recent();
    for (path, host) in initial {
        let path = path.map(|p| paths::normalize(&p));
        if let Some(p) = &path {
            note_recent(p);
        }
        open_window(host, path, false)?;
    }
    if welcome {
        open_builtin(true);
    }
    if WINDOWS.with(|w| w.borrow().is_empty()) {
        return Ok(());
    }
    ffi::run_message_loop();
    Ok(())
}
