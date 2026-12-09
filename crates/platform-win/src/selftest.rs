//! The live-window self test: the real Win32 path, run by the application on itself.
//!
//! The application opens its window as always (a real top-level window, the real window
//! procedure, Direct2D presenting to the window). A timer inside it then runs a list of steps.
//! Each step sends real messages to the window (mouse, key, character, wheel, size, DPI), makes
//! the window paint, takes a picture of the client area as the system shows it, and asks the
//! step's own check whether the application ended up as it should. Pictures and a log go to a
//! folder; the outcome says which step failed and what was seen.
//!
//! The steps come from the application (`Step`), since only it knows where its cells are and
//! what its state means. This module knows the messages, the capture and the counting.

use crate::ffi::{self, Hwnd};
use crate::keys::{self, Held};
use crate::{input, png, window};
use exodus_scene::Point;
use exodus_shell::Size;
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// One thing a person does, as the messages Windows would send for it. Points are in the
/// application's points, measured in the client area.
#[derive(Clone, Debug)]
pub enum Input {
    /// The client area becomes this size (a drag of the window's edge).
    Resize(Size),
    /// The pointer moves there.
    Move(Point),
    /// A left click.
    Click(Point),
    /// Two left clicks in a row, close in time and place.
    DoubleClick(Point),
    /// A right click.
    RightClick(Point),
    /// Keys that type: digits, letters, space, `.`, `-`, `,`; `\n` is Enter. Each is a key
    /// down and the character message Windows queues for it.
    Type(String),
    /// A key by its virtual key code, with Control held or not.
    Key { vk: u16, ctrl: bool },
    /// The wheel turns by `delta` (120 is one notch, negative is towards the person) over `at`.
    Wheel { at: Point, delta: i32 },
    /// The window is told it moved to a display of `dpi`, with the client area keeping its
    /// size in points.
    DpiChanged(u32),
}

/// What the check of a step can look at besides the application.
pub struct Probe {
    hwnd: Hwnd,
}

impl Probe {
    /// The client area in pixels.
    pub fn client_px(&self) -> (i32, i32) {
        ffi::client_size(self.hwnd)
    }

    /// The client area in points, at the density the window works at.
    pub fn client_points(&self) -> (f64, f64) {
        let (w, h) = self.client_px();
        let dpi = self.dpi();
        (
            input::to_points(f64::from(w), dpi),
            input::to_points(f64::from(h), dpi),
        )
    }

    /// The density the window works at.
    pub fn dpi(&self) -> u32 {
        window::window_dpi(self.hwnd).unwrap_or(96)
    }

    /// Pixels per point of the Direct2D target.
    pub fn target_scale(&self) -> Option<f64> {
        window::target_scale(self.hwnd)
    }

    pub fn maximized(&self) -> bool {
        ffi::is_maximized(self.hwnd)
    }

    /// The text on the clipboard (CF_UNICODETEXT).
    pub fn clipboard_text(&self) -> Option<String> {
        window::clipboard_text(self.hwnd)
    }
}

/// What a step's check says: what was seen, or what was wrong.
pub type Verdict = Result<String, String>;

/// A step: what is sent, and how the result is judged.
pub struct Step {
    /// Names the step in the log, the picture's file name and the failure.
    pub name: String,
    pub inputs: Vec<Input>,
    /// `Ok` says what was seen; `Err` says what was wrong and what was seen instead.
    pub check: Box<dyn FnOnce(&Probe) -> Verdict>,
}

/// The whole test.
pub struct SelfTest {
    /// Where the pictures and `log.txt` go.
    pub out_dir: PathBuf,
    /// Step `i`, made when it is its turn (so it can use the layout as it is then), or `None`
    /// after the last.
    pub plan: Box<dyn FnMut(usize) -> Option<Step>>,
    /// The application's state as text, for the log after each step.
    pub state: Box<dyn FnMut() -> String>,
}

thread_local! {
    static TEST: RefCell<Option<SelfTest>> = const { RefCell::new(None) };
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
    static OUTCOME: RefCell<Option<Result<(), String>>> = const { RefCell::new(None) };
    static ATTACHED: Cell<bool> = const { Cell::new(false) };
}

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static CURRENT: Mutex<String> = Mutex::new(String::new());
static NOTES: Mutex<String> = Mutex::new(String::new());

/// A line from the window code for the log of the step being run (what the application
/// answered to a press, what the system said to a request). Free when no test runs.
pub(crate) fn note(text: &str) {
    if !ATTACHED.with(Cell::get) {
        return;
    }
    if let Ok(mut n) = NOTES.lock() {
        n.push_str("  note: ");
        n.push_str(text);
        n.push('\n');
    }
}

/// Hands the test over; it starts when the first window opens.
pub fn install(test: SelfTest) {
    TEST.with(|t| *t.borrow_mut() = Some(test));
}

/// How the test ended: `None` while it has not, or was never installed.
pub fn outcome() -> Option<Result<(), String>> {
    OUTCOME.with(|o| o.borrow().clone())
}

const TICK_MS: u32 = 120;
/// Ticks to wait for the first frame before giving up (20 seconds).
const FIRST_FRAME_TICKS: u32 = 170;
/// A picture with fewer colours than this shows nothing of the interface.
const MIN_COLORS: usize = 8;

struct Driver {
    test: SelfTest,
    log: PathBuf,
    ticks: u32,
    step: usize,
    started: bool,
    failures: Vec<String>,
    presents_seen: u64,
}

/// Called when a window opens: the first one starts the test, if there is one.
pub(crate) fn attach(hwnd: Hwnd) {
    if ATTACHED.with(Cell::get) {
        return;
    }
    let Some(test) = TEST.with(|t| t.borrow_mut().take()) else {
        return;
    };
    ATTACHED.with(|a| a.set(true));
    let _ = std::fs::create_dir_all(&test.out_dir);
    let log = test.out_dir.join("log.txt");
    let _ = std::fs::write(&log, "");
    let _ = LOG_PATH.set(log.clone());
    // A panic inside the window procedure aborts the process: say where first.
    std::panic::set_hook(Box::new(|info| {
        let step = CURRENT.lock().map(|c| c.clone()).unwrap_or_default();
        let text = format!("PANIC during {step}: {info}\n");
        eprint!("{text}");
        if let Some(p) = LOG_PATH.get() {
            append(p, &text);
        }
    }));
    // Whatever keys the machine holds, the test decides which modifiers the window sees.
    window::override_held(Some(Held::default()));
    DRIVER.with(|d| {
        *d.borrow_mut() = Some(Driver {
            test,
            log,
            ticks: 0,
            step: 0,
            started: false,
            failures: Vec::new(),
            presents_seen: 0,
        });
    });
    ffi::set_timer(hwnd, window::TIMER_SELFTEST, TICK_MS);
}

fn append(path: &Path, text: &str) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(text.as_bytes());
    }
}

/// One tick of the test's clock, from the window procedure.
pub(crate) fn tick(hwnd: Hwnd) {
    // Taken out while it runs: the messages it sends must not find it borrowed.
    let Some(mut d) = DRIVER.with(|d| d.borrow_mut().take()) else {
        return;
    };
    d.ticks += 1;
    let mut finished = None;
    if !d.started {
        let (presented, _, _) = window::present_counts();
        if presented >= 1 {
            d.started = true;
            d.presents_seen = presented;
        } else if d.ticks > FIRST_FRAME_TICKS {
            finished = Some(Err(
                "the window never presented a frame in 20 seconds (no WM_PAINT reached Direct2D, or the target could not be made)"
                    .to_string(),
            ));
        }
    } else {
        finished = run_step(&mut d, hwnd);
    }
    match finished {
        Some(result) => finish(&d, hwnd, result),
        None => DRIVER.with(|slot| *slot.borrow_mut() = Some(d)),
    }
}

fn finish(d: &Driver, hwnd: Hwnd, result: Result<(), String>) {
    ffi::kill_timer(hwnd, window::TIMER_SELFTEST);
    let line = match &result {
        Ok(()) => format!("RESULT ok: {} steps\n", d.step),
        Err(e) => format!("RESULT FAILED: {e}\n"),
    };
    append(&d.log, &line);
    eprint!("{line}");
    OUTCOME.with(|o| *o.borrow_mut() = Some(result));
    ffi::post_quit(0);
}

/// Runs the next step. `Some` ends the test with that result.
fn run_step(d: &mut Driver, hwnd: Hwnd) -> Option<Result<(), String>> {
    let index = d.step;
    let Some(step) = (d.test.plan)(index) else {
        return Some(if d.failures.is_empty() {
            Ok(())
        } else {
            Err(d.failures.join("; "))
        });
    };
    d.step += 1;
    let label = format!("step {index:02} {}", step.name);
    if let Ok(mut c) = CURRENT.lock() {
        c.clone_from(&label);
    }
    let mut log = format!("== {label}\n");
    let mut problems: Vec<String> = Vec::new();
    let probe = Probe { hwnd };

    for i in &step.inputs {
        let _ = writeln!(log, "  send {i:?}");
        if let Err(e) = send(hwnd, i) {
            problems.push(format!("could not send {i:?}: {e}"));
        }
    }

    if let Ok(mut n) = NOTES.lock() {
        log.push_str(&std::mem::take(&mut *n));
    }

    // Make the window paint now, as WM_PAINT would at the next idle moment, and see that a
    // frame reached the window.
    let (before, failed_before, lost_before) = window::present_counts();
    ffi::invalidate(hwnd);
    ffi::update_window(hwnd);
    let (after, failed_after, lost_after) = window::present_counts();
    let _ = writeln!(
        log,
        "  frames presented {after} (+{}), failed {failed_after}, target lost {lost_after}",
        after - before
    );
    if failed_after > failed_before {
        problems.push("Direct2D failed to present the frame".to_string());
    } else if after == before {
        problems.push(if lost_after > lost_before {
            "Direct2D lost its target while painting and no frame was presented".to_string()
        } else {
            "the window painted no frame (WM_PAINT did not reach Direct2D)".to_string()
        });
    }
    d.presents_seen = after;

    // What the window shows: the system's own picture of it, and the screen's when that one
    // shows nothing.
    let (cw, ch) = ffi::client_size(hwnd);
    let _ = writeln!(
        log,
        "  window client {cw}x{ch} px, dpi {}, maximized {}",
        probe.dpi(),
        probe.maximized()
    );
    let base = format!("{index:02}-{}", step.name);
    let mut shown = false;
    for (from_screen, suffix) in [(false, ""), (true, "-screen")] {
        let how = if from_screen {
            "screen copy"
        } else {
            "PrintWindow"
        };
        match ffi::capture_client(hwnd, from_screen) {
            None => {
                let _ = writeln!(log, "  {how}: no picture");
            }
            Some(c) => {
                let colors = png::distinct_colors(&c.bgra, MIN_COLORS);
                let file = format!("{base}{suffix}.png");
                let bytes = png::encode_rgb(c.width, c.height, &c.bgra);
                if let Err(e) = std::fs::write(d.test.out_dir.join(&file), bytes) {
                    problems.push(format!("cannot write {file}: {e}"));
                }
                let _ = writeln!(
                    log,
                    "  {how}: {}x{} px, {} colours (counted up to {MIN_COLORS}), {file}",
                    c.width, c.height, colors
                );
                if colors >= MIN_COLORS {
                    shown = true;
                    break;
                }
            }
        }
    }
    if !shown {
        problems.push(
            "the window's picture is blank (PrintWindow and the screen copy show one colour)"
                .to_string(),
        );
    }

    match (step.check)(&probe) {
        Ok(seen) => {
            let _ = writeln!(log, "  check ok: {seen}");
        }
        Err(e) => {
            let _ = writeln!(log, "  check FAILED: {e}");
            problems.push(e);
        }
    }
    let state = (d.test.state)();
    let _ = writeln!(log, "  state:\n{}", state.trim_end());
    if problems.is_empty() {
        let _ = writeln!(log, "  -> ok");
    } else {
        let _ = writeln!(log, "  -> FAILED: {}", problems.join(" | "));
        d.failures
            .push(format!("{label}: {}", problems.join(" | ")));
    }
    append(&d.log, &log);
    eprint!("{log}");
    None
}

// -- sending ------------------------------------------------------------------------------------

fn lparam_xy(x: i32, y: i32) -> isize {
    (((y as u16 as u32) << 16) | (x as u16 as u32)) as isize
}

fn px(p: Point, dpi: u32) -> (i32, i32) {
    let s = input::scale_for(dpi);
    ((p.x * s).round() as i32, (p.y * s).round() as i32)
}

/// The lParam of a key down: repeat count 1, scan code 0, no extended bit.
const KEY_DOWN_LPARAM: isize = 1;

/// The virtual key a typed character is on a US layout, and the character message's unit.
fn typed(c: char) -> Option<(u16, u16)> {
    let vk = match c {
        '0'..='9' => c as u16,
        'a'..='z' => c.to_ascii_uppercase() as u16,
        ' ' => keys::VK_SPACE,
        '.' => 0xBE,
        '-' => 0xBD,
        ',' => 0xBC,
        '\n' => keys::VK_RETURN,
        _ => return None,
    };
    let unit = if c == '\n' { 0x0D } else { c as u16 };
    Some((vk, unit))
}

fn key(hwnd: Hwnd, vk: u16) {
    let _ = ffi::send_message(hwnd, ffi::WM_KEYDOWN, usize::from(vk), KEY_DOWN_LPARAM);
}

fn send(hwnd: Hwnd, i: &Input) -> Result<(), String> {
    let dpi = window::window_dpi(hwnd).ok_or("the window is gone")?;
    let mouse = |msg: u32, w: usize, p: Point| {
        let (x, y) = px(p, dpi);
        ffi::send_message(hwnd, msg, w, lparam_xy(x, y));
    };
    match i {
        Input::Resize(size) => {
            ffi::set_client_size(
                hwnd,
                input::to_pixels(size.width, dpi),
                input::to_pixels(size.height, dpi),
            );
        }
        Input::Move(p) => mouse(ffi::WM_MOUSEMOVE, 0, *p),
        Input::Click(p) => {
            mouse(ffi::WM_MOUSEMOVE, 0, *p);
            mouse(ffi::WM_LBUTTONDOWN, 0x1, *p);
            mouse(ffi::WM_LBUTTONUP, 0, *p);
        }
        Input::DoubleClick(p) => {
            mouse(ffi::WM_MOUSEMOVE, 0, *p);
            for _ in 0..2 {
                mouse(ffi::WM_LBUTTONDOWN, 0x1, *p);
                mouse(ffi::WM_LBUTTONUP, 0, *p);
            }
        }
        Input::RightClick(p) => {
            mouse(ffi::WM_MOUSEMOVE, 0, *p);
            mouse(ffi::WM_RBUTTONDOWN, 0x2, *p);
            mouse(ffi::WM_RBUTTONUP, 0, *p);
        }
        Input::Type(text) => {
            for c in text.chars() {
                let (vk, unit) = typed(c).ok_or_else(|| format!("cannot type {c:?}"))?;
                key(hwnd, vk);
                // TranslateMessage's WM_CHAR for the key.
                ffi::send_message(hwnd, ffi::WM_CHAR, usize::from(unit), KEY_DOWN_LPARAM);
            }
        }
        Input::Key { vk, ctrl } => {
            window::override_held(Some(Held {
                ctrl: *ctrl,
                ..Held::default()
            }));
            key(hwnd, *vk);
            window::override_held(Some(Held::default()));
        }
        Input::Wheel { at, delta } => {
            let (x, y) = px(*at, dpi);
            let (sx, sy) = ffi::client_to_screen(hwnd, x, y);
            let w = usize::from(*delta as i16 as u16) << 16;
            ffi::send_message(hwnd, ffi::WM_MOUSEWHEEL, w, lparam_xy(sx, sy));
        }
        Input::DpiChanged(new) => {
            let (w, h) = ffi::client_size(hwnd);
            // The client area keeps its size in points: its pixels scale with the density.
            let k = f64::from(*new) / f64::from(dpi);
            ffi::send_dpi_changed(
                hwnd,
                *new,
                (f64::from(w) * k).round() as i32,
                (f64::from(h) * k).round() as i32,
            );
        }
    }
    Ok(())
}
