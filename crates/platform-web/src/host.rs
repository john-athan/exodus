//! The page as a window: one application at a time, driven by calls from `exodus.js`, which
//! forwards pointer, wheel, key, text, resize and frame events and draws nothing itself.
//!
//! Every call ends the same way: what the application asked of its window is done
//! (downloads, the clipboard, the file picker, the title), and the caller gets a word of
//! flags back, so the page knows whether to ask for a frame, which key to keep from the
//! browser, which cursor to show and whether the document has unsaved changes.

use crate::draw::{self, Layers};
use crate::keys::{self, Accel};
use crate::{Error, Raster, ffi};
use exodus_scene::{Point, Rect, Scene};
use exodus_shell::{
    Action, App, Appearance, Cursor, Event, Frame, Modifiers, MouseButton, Redraw, Request,
    ScrollPhase, Size,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// A frame is wanted: something changed or something is still moving.
pub const FRAME: u32 = 1;
/// The call took the key; the page keeps it from the browser.
pub const HANDLED: u32 = 2;
/// A text field has the keyboard.
pub const TEXT: u32 = 4;
/// The document has changes its file does not hold.
pub const EDITED: u32 = 8;

type Opener = Box<dyn FnMut(exodus_shell::Open<'_>) -> Result<Box<dyn App>, String>>;

struct State {
    app: Box<dyn App>,
    size: Size,
    dpr: f64,
    dark: bool,
    reduce_motion: bool,
    display: exodus_shell::DisplayOptions,
    dirty: bool,
    layers: Layers,
    title: String,
    described: String,
    edited: bool,
    /// Drawing failed with this, said once.
    drawn_error: Option<String>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static OPENER: RefCell<Option<Opener>> = const { RefCell::new(None) };
    /// The bytes of the file being opened, for the opener to take.
    static FILE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// The bytes of the file that is being opened, once.
pub fn take_file() -> Option<Vec<u8>> {
    FILE.with(|f| f.borrow_mut().take())
}

fn mods_of(bits: u32) -> Modifiers {
    Modifiers {
        shift: bits & 1 != 0,
        alt: bits & 2 != 0,
        cmd: bits & 4 != 0,
        ctrl: bits & 8 != 0,
    }
}

fn cursor_code(c: Cursor) -> u32 {
    match c {
        Cursor::Arrow => 0,
        Cursor::PointingHand => 1,
        Cursor::OpenHand => 2,
        Cursor::ClosedHand => 3,
        Cursor::IBeam => 4,
        Cursor::ResizeLeftRight => 5,
        Cursor::ResizeUpDown => 6,
        Cursor::Crosshair => 7,
    }
}

/// Starts the application: `open` makes one from a file the page hands over (the file's
/// name is the path, its bytes [`take_file`]), and from Open::Welcome the application with
/// no file. Returns at once: the page drives the rest.
pub fn start(
    first: Box<dyn App>,
    open: impl FnMut(exodus_shell::Open<'_>) -> Result<Box<dyn App>, String> + 'static,
) {
    exodus_model::host::set_clock(ffi::media_time);
    exodus_model::host::set_wall_clock(ffi::wall_time);
    std::panic::set_hook(Box::new(|info| ffi::log(&info.to_string())));
    OPENER.with(|o| *o.borrow_mut() = Some(Box::new(open)));
    let size = first.initial_size();
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            app: first,
            size,
            dpr: 1.0,
            dark: false,
            reduce_motion: false,
            display: exodus_shell::DisplayOptions::default(),
            dirty: true,
            layers: Layers::default(),
            title: String::new(),
            described: String::new(),
            edited: false,
            drawn_error: None,
        });
    });
}

fn flags() -> u32 {
    with(|s| {
        let mut f = 0;
        if s.dirty || s.app.animating() {
            f |= FRAME;
        }
        if s.app.text_field().is_some() {
            f |= TEXT;
        }
        if s.edited || s.app.needs_asking() {
            f |= EDITED;
        }
        f | cursor_code(s.app.cursor()) << 8
    })
    .unwrap_or(0)
}

/// After the application had an event, an action or an answer: its requests are carried
/// out (each can bring more), the title follows the document, and the flags come back.
fn settle() -> u32 {
    for _ in 0..16 {
        let Some((requests, title, edited)) =
            with(|s| (s.app.requests(), s.app.title(), s.app.edited()))
        else {
            return 0;
        };
        let changed = with(|s| {
            let changed = s.title != title || s.edited != edited;
            s.title.clone_from(&title);
            s.edited = edited;
            changed
        })
        .unwrap_or(false);
        if changed {
            ffi::title(&title, edited);
        }
        if requests.is_empty() {
            break;
        }
        for r in requests {
            request(r);
        }
    }
    flags()
}

fn request(r: Request) {
    match r {
        // The page is the window: closing it shows the empty one again.
        Request::Close => home(),
        Request::OpenPanel => ffi::open_picker(),
        Request::OpenExample => ffi::open_example(),
        Request::KeepOpen | Request::Moved(_) | Request::TitleDoubleClick | Request::WindowDrag => {
        }
        // Build and verify the bytes before opening a picker. The actual destination
        // and outcome arrive later through delivery(), even for an in-place save.
        Request::SavePanel { name, .. } => {
            let redraw = with(|s| s.app.save_panel_done(Some(PathBuf::from(name)), &[]));
            mark(redraw);
        }
        Request::Perform(action) => run_action(action),
        Request::CopyText(text) => ffi::write_clipboard(&text),
    }
}

fn mark(redraw: Option<Redraw>) {
    if redraw == Some(Redraw::Yes) {
        with(|s| s.dirty = true);
    }
}

/// Carries out a menu action: what a menu item, a shortcut or a context menu item asks for.
fn run_action(action: Action) {
    if action == Action::Paste {
        // The clipboard's text comes back later, through `paste`.
        ffi::read_clipboard();
        return;
    }
    let Some(done) = with(|s| s.app.perform(action, None)) else {
        return;
    };
    if let Some(t) = &done.copied {
        ffi::write_clipboard(t);
    }
    for (uti, bytes) in &done.copied_data {
        if *uti == "public.png" {
            ffi::write_clipboard_data("image/png", bytes);
        }
    }
    mark(Some(done.redraw));
    if done.close_window {
        home();
    }
}

/// Shows the application with no file.
fn home() {
    let made = take_opener(|open| open(exodus_shell::Open::Welcome));
    match made {
        Some(Ok(app)) => install(app),
        Some(Err(e)) => ffi::error(&e),
        None => {}
    }
}

fn take_opener<R>(f: impl FnOnce(&mut Opener) -> R) -> Option<R> {
    let mut open = OPENER.with(|o| o.borrow_mut().take())?;
    let r = f(&mut open);
    OPENER.with(|o| *o.borrow_mut() = Some(open));
    Some(r)
}

/// Puts `app` in the window, told what the window is like.
fn install(app: Box<dyn App>) {
    with(|s| {
        s.app = app;
        s.layers = Layers::default();
        s.dirty = true;
        s.drawn_error = None;
        s.title.clear();
        s.edited = false;
        let (size, dark, reduce) = (s.size, s.dark, s.reduce_motion);
        s.app.event(Event::Resize(size));
        s.app.event(Event::AppearanceChanged(if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        }));
        s.app.event(Event::ReduceMotionChanged(reduce));
        s.app.event(Event::DisplayOptionsChanged(s.display));
    });
    // Whatever the old window kept is not this one's.
    use crate::draw::Sink as _;
    ffi::Canvas.layers_retain(&[]);
    settle();
}

fn dispatch(event: Event) -> u32 {
    let redraw = with(|s| s.app.event(event));
    mark(redraw);
    settle()
}

// -- what the page calls --------------------------------------------------------------------------

pub fn resize(width: f64, height: f64, dpr: f64) -> u32 {
    with(|s| {
        s.size = Size { width, height };
        s.dpr = dpr;
    });
    dispatch(Event::Resize(Size { width, height }))
}

pub fn scheme(dark: bool, reduce_motion: bool, display: exodus_shell::DisplayOptions) -> u32 {
    with(|s| {
        s.dark = dark;
        s.reduce_motion = reduce_motion;
        s.display = display;
    });
    dispatch(Event::AppearanceChanged(if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    }));
    dispatch(Event::DisplayOptionsChanged(display));
    dispatch(Event::ReduceMotionChanged(reduce_motion))
}

pub fn pointer(kind: u32, x: f64, y: f64, button: u32, mods: u32, clicks: u32) -> u32 {
    let pos = Point { x, y };
    if kind == 4 {
        let takes = with(|s| s.app.drag_on_touch(pos)).unwrap_or(false);
        return flags() | if takes { HANDLED } else { 0 };
    }
    let button = match button {
        0 => MouseButton::Left,
        1 => MouseButton::Right,
        _ => MouseButton::Other,
    };
    let mods = mods_of(mods);
    dispatch(match kind {
        0 => Event::MouseDown {
            pos,
            button,
            mods,
            clicks,
        },
        1 => Event::MouseUp { pos, button, mods },
        3 => Event::MouseDrag { pos, button, mods },
        5 => Event::PointerCancelled,
        _ => Event::MouseMove { pos, mods },
    })
}

pub fn wheel(x: f64, y: f64, dx: f64, dy: f64, precise: bool, mods: u32) -> u32 {
    dispatch(Event::Scroll {
        pos: Point { x, y },
        dx,
        dy,
        precise,
        mods: mods_of(mods),
        phase: ScrollPhase::None,
    })
}

pub fn magnify(x: f64, y: f64, delta: f64, mods: u32) -> u32 {
    dispatch(Event::Magnify {
        pos: Point { x, y },
        delta,
        mods: mods_of(mods),
    })
}

pub fn key(text: String, key: u16, ch: &str, mods: u32, repeat: bool) -> u32 {
    let mods = mods_of(mods);
    if mods.cmd {
        // The browser's own keys, and the clipboard (the page's copy, cut and paste events
        // carry those), are not ours to take.
        if matches!(ch, "w" | "t" | "n" | "r" | "l" | "q" | "c" | "x" | "v") {
            return flags();
        }
        match keys::accelerator(ch, mods) {
            Some(Accel::Open) => {
                ffi::open_picker();
                return settle() | HANDLED;
            }
            Some(Accel::Action(action)) => {
                let on = with(|s| s.app.menu_state(action).enabled).unwrap_or(false);
                if on {
                    run_action(action);
                    return settle() | HANDLED;
                }
            }
            None => {}
        }
    }
    let redraw = with(|s| {
        s.app.event(Event::KeyDown {
            text,
            key,
            mods,
            repeat,
        })
    });
    mark(redraw);
    // A plain key is the app's; a command key only when the app did something with it.
    let taken = !mods.cmd || redraw == Some(Redraw::Yes);
    settle() | if taken { HANDLED } else { 0 }
}

pub fn text(text: String) -> u32 {
    dispatch(Event::Text(text))
}

pub fn compose(text: String, from: usize, to: usize) -> u32 {
    let n = text.chars().count();
    dispatch(Event::Compose {
        text,
        selected: from.min(n)..to.min(n),
    })
}

/// A copy or cut event of the page (`kind` 0 or 1).
pub fn clipboard(kind: u32) -> u32 {
    run_action(if kind == 0 { Action::Copy } else { Action::Cut });
    settle()
}

/// The clipboard's text, from a paste event of the page or the answer to a read.
pub fn paste(text: String) -> u32 {
    let done = with(|s| s.app.perform(Action::Paste, Some(&text)));
    mark(done.map(|d| d.redraw));
    settle()
}

/// A file the person chose or dropped.
pub fn open(name: &str, bytes: Vec<u8>, example: bool) -> u32 {
    FILE.with(|f| *f.borrow_mut() = Some(bytes));
    let made = take_opener(|open| {
        open(if example {
            exodus_shell::Open::Example
        } else {
            exodus_shell::Open::File(Path::new(name))
        })
    });
    FILE.with(|f| *f.borrow_mut() = None);
    match made {
        Some(Ok(app)) => install(app),
        Some(Err(e)) => ffi::error(&e),
        None => {}
    }
    flags()
}

pub fn delivery(operation: u32, result: exodus_shell::Delivery) -> u32 {
    mark(with(|s| s.app.project_delivered(operation, result)));
    settle()
}

pub fn frame(now: f64) -> u32 {
    let advanced = with(|s| {
        if s.app.animating() {
            s.app.advance(now)
        } else {
            Redraw::No
        }
    });
    mark(advanced);
    if with(|s| s.dirty).unwrap_or(false) {
        draw_now();
    }
    settle()
}

fn draw_now() {
    let result = with(|s| {
        s.dirty = false;
        let (frame, layers) = s.app.window_frame(s.size, s.dpr, &|k| s.layers.contains(k));
        let description = s.app.accessibility_value();
        if description != s.described {
            ffi::describe(&description);
            s.described = description;
        }
        let size = s.size;
        let (w, h) = ((size.width * s.dpr).round(), (size.height * s.dpr).round());
        ffi::begin_target(0, w as u32, h as u32, s.dpr, s.dpr);
        let r = draw::draw_frame(
            &frame,
            &layers,
            &mut s.layers,
            s.dpr,
            size,
            &mut ffi::Canvas,
        );
        ffi::end_target();
        if r.is_err() {
            s.layers = Layers::default();
        }
        r
    });
    if let Some(Err(e)) = result {
        let text = format!("cannot draw: {e}");
        let new = with(|s| s.drawn_error.replace(text.clone()) != Some(text.clone()));
        if new == Some(true) {
            ffi::log(&text);
        }
    }
}

pub fn tooltip_at(x: f64, y: f64) {
    let tip = with(|s| s.app.tooltip(Point { x, y })).flatten();
    ffi::tooltip(tip.as_deref().unwrap_or(""));
}

pub fn caret() -> Option<Rect> {
    with(|s| s.app.text_field()).flatten()
}

// -- off screen ----------------------------------------------------------------------------------------

/// A scene's pixels at `sx`, `sy` device pixels to a point.
fn pixels(
    scene: &Scene,
    width: usize,
    height: usize,
    sx: f64,
    sy: f64,
    sink_frame: Option<&Frame>,
) -> Result<Vec<u8>, Error> {
    if !(width >= 1 && height >= 1 && width <= 16384 && height <= 16384) {
        return Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale: sx,
        });
    }
    ffi::begin_target(1, width as u32, height as u32, sx, sy);
    let drawn = match sink_frame {
        Some(f) => draw::draw_frame(
            f,
            &[],
            &mut Layers::default(),
            sx,
            Size {
                width: scene.width,
                height: scene.height,
            },
            &mut ffi::Canvas,
        ),
        None => draw::draw_scene(scene, sx, &mut ffi::Canvas),
    };
    let read = ffi::read_target(width, height);
    ffi::end_target();
    drawn?;
    read.ok_or(Error::Platform("reading the bitmap"))
}

fn valid(scene: &Scene, scale: f64) -> Result<(usize, usize), Error> {
    let ok = scene.width > 0.0
        && scene.height > 0.0
        && scene.width.is_finite()
        && scene.height.is_finite()
        && scale.is_finite()
        && scale > 0.0;
    let (w, h) = ((scene.width * scale).ceil(), (scene.height * scale).ceil());
    if !ok || w < 1.0 || h < 1.0 || w > 16384.0 || h > 16384.0 {
        return Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale,
        });
    }
    Ok((w as usize, h as usize))
}

pub fn render_rgba(scene: &Scene, scale: f64) -> Result<crate::Image, Error> {
    let (w, h) = valid(scene, scale)?;
    let rgba = pixels(scene, w, h, scale, scale, None)?;
    Ok(crate::Image {
        width: w,
        height: h,
        rgba,
    })
}

pub fn render_frame_png(frame: &Frame, scale: f64) -> Result<Vec<u8>, Error> {
    let (w, h) = valid(&frame.scene, scale)?;
    let rgba = pixels(&frame.scene, w, h, scale, scale, Some(frame))?;
    Ok(crate::png::encode(&rgba, w, h, None))
}

pub fn render_raster(
    scene: &Scene,
    width: usize,
    height: usize,
    dpi: f64,
    format: Raster,
) -> Result<Vec<u8>, Error> {
    if format == Raster::Tiff {
        return Err(Error::Unsupported(
            "TIFF export is not available in the browser",
        ));
    }
    valid(scene, 1.0)?;
    if !(dpi.is_finite() && dpi > 0.0) {
        return Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale: dpi,
        });
    }
    let rgba = pixels(
        scene,
        width,
        height,
        width as f64 / scene.width,
        height as f64 / scene.height,
        None,
    )?;
    Ok(crate::png::encode(&rgba, width, height, Some(dpi)))
}
