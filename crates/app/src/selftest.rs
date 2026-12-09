//! `exodus --selftest-window <file.opj|synth:RxC> <outdir>` (Windows): the real window, checked
//! from inside.
//!
//! The window opens as it does for a person. The platform layer then sends it real messages
//! from a timer, one step at a time (see `exodus_platform_win::selftest`), takes a picture of
//! what the window shows after each, and asks the step's check whether the application is in
//! the state the input should have left it in. The offscreen script harness cannot show any of
//! that: a real top-level window, the real window procedure, Direct2D presenting to it, the
//! clipboard, DPI. Exits 0 when every step had its effect, 1 with the failing steps named.
//!
//! Each check says what was seen, so a failure in CI reads without a Windows machine. The
//! steps use the same targets and state text as `--script` (`script::Run`).

use crate::platform::{
    Action, App, Cursor, Documents, Event, Frame, MenuState, Performed, Redraw, Request, Size,
    run_documents,
};
use crate::script::{Run, synth};
use crate::selection::Selection;
use crate::view::Viewer;
use exodus_platform_win::selftest::{self, Input, Probe, SelfTest, Step, Verdict};
use exodus_scene::{Point, Rect};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// The key codes the steps send.
const VK_Z: u16 = 0x5A;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;
const VK_ESCAPE: u16 = 0x1B;

/// The window opens at a size that fits a small screen, as a runner's.
const START: Size = Size {
    width: 900.0,
    height: 600.0,
};
const SMALL: Size = Size {
    width: 600.0,
    height: 400.0,
};
const RESIZED: Size = Size {
    width: 960.0,
    height: 640.0,
};

/// What the window's application is, shared with the test that looks at it between steps.
#[derive(Clone)]
struct Shared {
    run: Rc<RefCell<Run>>,
    /// Events the platform layer delivered to the application.
    events: Rc<Cell<u64>>,
}

impl App for Shared {
    fn frame(&mut self, size: Size) -> Frame {
        App::frame(&mut self.run.borrow_mut().v, size)
    }
    fn event(&mut self, event: Event) -> Redraw {
        self.events.set(self.events.get() + 1);
        App::event(&mut self.run.borrow_mut().v, event)
    }
    fn cursor(&self) -> Cursor {
        App::cursor(&self.run.borrow().v)
    }
    fn tooltip(&mut self, at: Point) -> Option<String> {
        App::tooltip(&mut self.run.borrow_mut().v, at)
    }
    fn title(&self) -> String {
        App::title(&self.run.borrow().v)
    }
    fn initial_size(&self) -> Size {
        START
    }
    fn menu_state(&mut self, action: Action) -> MenuState {
        App::menu_state(&mut self.run.borrow_mut().v, action)
    }
    fn perform(&mut self, action: Action, pasted: Option<&str>) -> Performed {
        App::perform(&mut self.run.borrow_mut().v, action, pasted)
    }
    fn animating(&self) -> bool {
        App::animating(&self.run.borrow().v)
    }
    fn advance(&mut self, now: f64) -> Redraw {
        App::advance(&mut self.run.borrow_mut().v, now)
    }
    fn text_field(&mut self) -> Option<Rect> {
        App::text_field(&mut self.run.borrow_mut().v)
    }
    fn edited(&self) -> bool {
        App::edited(&self.run.borrow().v)
    }
    fn needs_asking(&self) -> bool {
        App::needs_asking(&self.run.borrow().v)
    }
    fn should_close(&mut self) -> bool {
        App::should_close(&mut self.run.borrow_mut().v)
    }
    fn requests(&mut self) -> Vec<Request> {
        App::requests(&mut self.run.borrow_mut().v)
    }
    fn save_panel_done(&mut self, path: Option<PathBuf>, open: &[PathBuf]) -> Redraw {
        App::save_panel_done(&mut self.run.borrow_mut().v, path, open)
    }
}

/// What one step remembers for a later one.
#[derive(Default)]
struct Memo {
    /// The text of the cell a paste lands in, before it.
    before_paste: String,
    /// The application's size in points before the title strip maximized the window.
    before_maximize: (f64, f64),
    /// Whether the window was maximized when step 11 ended (else step 12 restores nothing).
    maximized: bool,
    /// The vertical scroll of every grid before the wheel turned.
    before_scroll: f64,
}

/// The opened project's sheet: the tree row of its book and the sheet's number.
fn sheet(run: &mut Run) -> Result<(usize, usize), String> {
    run.focused_grid()
        .ok_or_else(|| "no sheet is open in the focused pane".to_string())
}

fn cell_point(run: &mut Run, row: usize, col: usize) -> Result<Point, String> {
    run.named("cell", &format!("{row},{col}"))
        .ok_or_else(|| format!("cell {row},{col} has no place on screen"))
}

/// A point inside the focused sheet's body, `dx` and `dy` from its top left corner.
fn body_point(run: &mut Run, dx: f64, dy: f64) -> Result<Point, String> {
    let (b, s) = sheet(run)?;
    let (_, g, _) = run
        .v
        .grid_of(b, s)
        .ok_or_else(|| "the sheet has no grid".to_string())?;
    Ok(Point {
        x: g.body.x + dx,
        y: g.body.y + dy,
    })
}

fn cell_text(run: &mut Run, row: usize, col: usize) -> Result<String, String> {
    let (b, s) = sheet(run)?;
    Ok(run.cell_text(b, s, row, col))
}

fn cursor_cell(run: &Run) -> Option<(usize, usize)> {
    match &run.v.sel {
        Selection::Cells { grid, .. } => Some((grid.cursor.row, grid.cursor.col)),
        _ => None,
    }
}

fn scroll_total(run: &Run) -> f64 {
    run.v.scroll.values().map(|s| s.1).sum()
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn undo_label(run: &Run) -> String {
    format!(
        "undo {:?}, redo {:?}",
        run.v.history.undo_label(),
        run.v.history.redo_label()
    )
}

/// A step whose input could not be made: it fails with `why`.
fn broken(name: &str, why: String) -> Step {
    Step {
        name: name.to_string(),
        inputs: Vec::new(),
        check: Box::new(move |_| Err(why)),
    }
}

fn step(
    name: &str,
    inputs: Vec<Input>,
    check: impl FnOnce(&Probe) -> Verdict + 'static,
) -> Option<Step> {
    Some(Step {
        name: name.to_string(),
        inputs,
        check: Box::new(check),
    })
}

/// Step `i` of the test, made from the window as it is now.
fn plan(i: usize, app: &Shared, memo: &Rc<RefCell<Memo>>) -> Option<Step> {
    let run = app.run.clone();
    let events = app.events.clone();
    let memo = memo.clone();
    // The events delivered so far: a step that must reach the application sees more after it.
    let seen = events.get();
    let delivered = move |n: u64| -> Result<String, String> {
        let got = events.get() - seen;
        if got >= n {
            Ok(format!("{got} events reached the application"))
        } else {
            Err(format!(
                "only {got} events reached the application, expected at least {n}"
            ))
        }
    };
    let mut r = run.borrow_mut();
    match i {
        0 => {
            drop(r);
            step("open", Vec::new(), move |p| {
                let mut r = run.borrow_mut();
                let (w, h) = p.client_points();
                let s = r.v.size;
                if !near(s.width, w, 1.0) || !near(s.height, h, 1.0) {
                    return Err(format!(
                        "the window's client area is {w:.1} x {h:.1} points but the application was drawn for {:.1} x {:.1}: the first Resize never arrived",
                        s.width, s.height
                    ));
                }
                let (b, sh) = sheet(&mut r)?;
                Ok(format!(
                    "client {w:.0} x {h:.0} pt, the application agrees, sheet {sh} of the book at tree row {b} is focused, dpi {}",
                    p.dpi()
                ))
            })
        }
        1 => {
            drop(r);
            step("resize", vec![Input::Resize(RESIZED)], move |p| {
                let (w, h) = p.client_points();
                let s = run.borrow().v.size;
                // The menu bar may take two lines on a narrow screen: the height may be short.
                if !near(w, RESIZED.width, 1.5)
                    || h > RESIZED.height + 1.5
                    || h < RESIZED.height - 60.0
                {
                    return Err(format!(
                        "asked for a client area of {} x {} points, the window has {w:.1} x {h:.1}",
                        RESIZED.width, RESIZED.height
                    ));
                }
                if !near(s.width, w, 1.0) || !near(s.height, h, 1.0) {
                    return Err(format!(
                        "the window's client area is {w:.1} x {h:.1} points, the application was drawn for {:.1} x {:.1}",
                        s.width, s.height
                    ));
                }
                Ok(format!(
                    "client {w:.0} x {h:.0} pt, the application drew for the same"
                ))
            })
        }
        2 => {
            let at = cell_point(&mut r, 2, 1);
            drop(r);
            match at {
                Err(e) => Some(broken("mouse-move", e)),
                Ok(at) => step("mouse-move", vec![Input::Move(at)], move |_| delivered(1)),
            }
        }
        3 => {
            let at = cell_point(&mut r, 1, 1);
            drop(r);
            match at {
                Err(e) => Some(broken("click-cell", e)),
                Ok(at) => step("click-cell", vec![Input::Click(at)], move |_| {
                    let r = run.borrow();
                    match cursor_cell(&r) {
                        Some((1, 1)) => Ok(format!("cell B2 selected ({:?})", r.v.sel)),
                        other => Err(format!(
                            "a click on cell (1,1) left the cursor at {other:?}, selection {:?}",
                            r.v.sel
                        )),
                    }
                }),
            }
        }
        4 => {
            drop(r);
            step(
                "type-and-enter",
                vec![Input::Type("42\n".into())],
                move |_| {
                    let mut r = run.borrow_mut();
                    let text = cell_text(&mut r, 1, 1)?;
                    // 42 stored as a number: `4.2e1`. A first character typed twice reads 442.
                    if text.contains("(4.2e1 ") {
                        Ok(format!("cell (1,1) now {text}; {}", undo_label(&r)))
                    } else {
                        Err(format!(
                            "typed 42 and Enter into cell (1,1), the cell reads: {text}; field open: {:?}",
                            r.v.caret_box()
                        ))
                    }
                },
            )
        }
        5 => {
            let at = cell_point(&mut r, 1, 1);
            drop(r);
            match at {
                Err(e) => Some(broken("copy-to-clipboard", e)),
                Ok(at) => step(
                    "copy-to-clipboard",
                    vec![
                        Input::Click(at),
                        Input::Key {
                            vk: VK_C,
                            ctrl: true,
                        },
                    ],
                    move |p| match p.clipboard_text() {
                        Some(t) if t.trim().parse::<f64>().is_ok_and(|x| x == 42.0) => {
                            Ok(format!("CF_UNICODETEXT reads {t:?}"))
                        }
                        other => Err(format!(
                            "Ctrl+C on cell (1,1) (42) left this on the clipboard: {other:?}"
                        )),
                    },
                ),
            }
        }
        6 => {
            let at = cell_point(&mut r, 4, 2);
            let before = cell_text(&mut r, 4, 2);
            drop(r);
            match (at, before) {
                (Ok(at), Ok(before)) => {
                    memo.borrow_mut().before_paste = before.clone();
                    step(
                        "paste-from-clipboard",
                        vec![
                            Input::Click(at),
                            Input::Key {
                                vk: VK_V,
                                ctrl: true,
                            },
                        ],
                        move |_| {
                            let mut r = run.borrow_mut();
                            let text = cell_text(&mut r, 4, 2)?;
                            if text.contains("(4.2e1 ") {
                                Ok(format!(
                                    "cell (4,2) was {before}, now {text}; {}",
                                    undo_label(&r)
                                ))
                            } else {
                                Err(format!(
                                    "Ctrl+V on cell (4,2) should paste 42, the cell was {before} and reads: {text}"
                                ))
                            }
                        },
                    )
                }
                (Err(e), _) | (_, Err(e)) => Some(broken("paste-from-clipboard", e)),
            }
        }
        7 => {
            drop(r);
            step(
                "undo-ctrl-z",
                vec![Input::Key {
                    vk: VK_Z,
                    ctrl: true,
                }],
                move |_| {
                    let mut r = run.borrow_mut();
                    let text = cell_text(&mut r, 4, 2)?;
                    let want = memo.borrow().before_paste.clone();
                    if text == want && r.v.history.redo_label().is_some() {
                        Ok(format!("cell (4,2) is {text} again; {}", undo_label(&r)))
                    } else {
                        Err(format!(
                            "Ctrl+Z should take the paste back: cell (4,2) was {want}, reads {text}; {}",
                            undo_label(&r)
                        ))
                    }
                },
            )
        }
        8 => {
            let at = body_point(&mut r, 90.0, 40.0);
            drop(r);
            match at {
                Err(e) => Some(broken("right-click-menu", e)),
                Ok(at) => step("right-click-menu", vec![Input::RightClick(at)], move |_| {
                    let r = run.borrow();
                    match &r.v.context_menu {
                        Some(m) => Ok(format!("context menu open: {}", m.describe())),
                        None => Err(format!(
                            "a right click at {:.0},{:.0} opened no context menu",
                            at.x, at.y
                        )),
                    }
                }),
            }
        }
        9 => {
            drop(r);
            step(
                "escape-closes-menu",
                vec![Input::Key {
                    vk: VK_ESCAPE,
                    ctrl: false,
                }],
                move |_| {
                    let r = run.borrow();
                    if r.v.context_menu.is_none() {
                        Ok("context menu closed".to_string())
                    } else {
                        Err("Escape left the context menu open".to_string())
                    }
                },
            )
        }
        10 => {
            let at = r.named("tree", "Synth");
            let hit = at.is_some_and(|p| {
                let ch = r.v.chrome();
                crate::layout::tree_hit(ch.tree, p, r.v.tree_scroll, r.v.visible_rows().len())
                    .is_some()
            });
            drop(r);
            match at {
                Some(at) if hit => step("click-tree", vec![Input::Click(at)], move |_| {
                    let mut r = run.borrow_mut();
                    let shown = r.focused().and_then(|p| p.tab);
                    let row = r.v.rows.iter().position(|x| x.text.starts_with("Synth"));
                    if shown.is_some() && shown == row && r.v.context_menu.is_none() {
                        delivered(2).map(|d| {
                            format!("the book's tree row is shown in the focused pane; {d}")
                        })
                    } else {
                        Err(format!(
                            "a click on the tree row of the book should show it: focused pane shows {shown:?}, the book is row {row:?}"
                        ))
                    }
                }),
                _ => Some(broken(
                    "click-tree",
                    "the tree has no row for the book under the pointer".to_string(),
                )),
            }
        }
        11 => {
            let at = r.named("title", "");
            memo.borrow_mut().before_maximize = (r.v.size.width, r.v.size.height);
            drop(r);
            match at {
                None => Some(broken("title-double-click", "no title strip".into())),
                Some(at) => step(
                    "title-double-click",
                    vec![Input::DoubleClick(at)],
                    move |p| {
                        let (w, h) = p.client_points();
                        let s = run.borrow().v.size;
                        memo.borrow_mut().maximized = p.maximized();
                        if !p.maximized() {
                            return Err(format!(
                                "a double click on the title strip should maximize the window; client {w:.0} x {h:.0} pt"
                            ));
                        }
                        if !near(s.width, w, 1.0) || !near(s.height, h, 1.0) {
                            return Err(format!(
                                "maximized, client {w:.1} x {h:.1} pt, but the application was drawn for {:.1} x {:.1}",
                                s.width, s.height
                            ));
                        }
                        Ok(format!(
                            "maximized, client {w:.0} x {h:.0} pt, the application agrees"
                        ))
                    },
                ),
            }
        }
        12 => {
            // Far from the first double click, so the system does not count it as a third and
            // fourth click.
            let at = r.named("title", "").map(|p| Point { x: p.x + 80.0, ..p });
            drop(r);
            match at {
                None => Some(broken(
                    "title-double-click-restores",
                    "no title strip".into(),
                )),
                Some(at) => step(
                    "title-double-click-restores",
                    vec![Input::DoubleClick(at)],
                    move |p| {
                        let (w, h) = p.client_points();
                        let before = memo.borrow().before_maximize;
                        if !memo.borrow().maximized {
                            return Err("the window was not maximized before this step, so there was nothing to restore".to_string());
                        }
                        if p.maximized() {
                            return Err("a second double click on the title strip should restore the window, it is still maximized".to_string());
                        }
                        if !near(w, before.0, 3.0) || !near(h, before.1, 3.0) {
                            return Err(format!(
                                "restored, client {w:.1} x {h:.1} pt, it was {:.1} x {:.1} before maximizing",
                                before.0, before.1
                            ));
                        }
                        Ok(format!("restored to {w:.0} x {h:.0} pt"))
                    },
                ),
            }
        }
        13 => {
            let at = body_point(&mut r, 120.0, 200.0);
            memo.borrow_mut().before_scroll = scroll_total(&r);
            drop(r);
            match at {
                Err(e) => Some(broken("wheel-scroll", e)),
                Ok(at) => step(
                    "wheel-scroll",
                    vec![Input::Wheel { at, delta: -360 }],
                    move |_| {
                        let r = run.borrow();
                        let (was, now) = (memo.borrow().before_scroll, scroll_total(&r));
                        if now > was + 1.0 {
                            Ok(format!("the sheet scrolled from {was:.0} to {now:.0} pt"))
                        } else {
                            Err(format!(
                                "three wheel notches down over the sheet left its scroll at {now:.1} (was {was:.1})"
                            ))
                        }
                    },
                ),
            }
        }
        14 => {
            drop(r);
            // A client area of 600 x 400 points is 900 x 600 pixels at 144 dpi: it fits a small
            // screen, which a window cannot be larger than.
            step(
                "dpi-changed",
                vec![Input::Resize(SMALL), Input::DpiChanged(144)],
                move |p| {
                    let (w, h) = p.client_points();
                    let s = run.borrow().v.size;
                    if p.dpi() != 144 {
                        return Err(format!("the window works at {} dpi, expected 144", p.dpi()));
                    }
                    match p.target_scale() {
                        Some(k) if near(k, 1.5, 0.01) => {}
                        other => {
                            return Err(format!(
                                "the Direct2D target's scale is {other:?}, expected 1.5"
                            ));
                        }
                    }
                    let (px, py) = p.client_px();
                    if !near(s.width, SMALL.width, 2.0) || !near(s.height, SMALL.height, 25.0) {
                        return Err(format!(
                            "after the change to 144 dpi the application is {:.1} x {:.1} pt, expected about {} x {} (client {px} x {py} px = {w:.1} x {h:.1} pt)",
                            s.width, s.height, SMALL.width, SMALL.height
                        ));
                    }
                    Ok(format!(
                        "144 dpi, target scale 1.5, client {px} x {py} px = {w:.0} x {h:.0} pt, the application keeps {:.0} x {:.0} pt",
                        s.width, s.height
                    ))
                },
            )
        }
        _ => None,
    }
}

fn open(file: &str, out: &str) -> Result<(Shared, PathBuf), String> {
    let dir = PathBuf::from(out);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{out}: {e}"))?;
    let (viewer, name) = match file.strip_prefix("synth:") {
        Some(spec) => {
            let p = synth(spec).ok_or("synth:ROWSxCOLS")?;
            (
                Viewer::from_project(p, "synth.opj"),
                "synth.opj".to_string(),
            )
        }
        None => (Viewer::load(file)?, file.to_string()),
    };
    let mut run = Run::new(viewer, dir.clone(), file);
    // The steps look at the state right after an input: nothing moves on a timer.
    run.v.motion.off = true;
    let shared = Shared {
        run: Rc::new(RefCell::new(run)),
        events: Rc::new(Cell::new(0)),
    };
    Ok((shared, PathBuf::from(name)))
}

pub fn run(file: &str, out: &str) -> i32 {
    let (shared, name) = match open(file, out) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("exodus: {e}");
            return 1;
        }
    };
    let memo = Rc::new(RefCell::new(Memo::default()));
    let (for_plan, for_state) = (shared.clone(), shared.clone());
    selftest::install(SelfTest {
        out_dir: PathBuf::from(out),
        plan: Box::new(move |i| plan(i, &for_plan, &memo)),
        state: Box::new(move || for_state.run.borrow_mut().state_text()),
    });
    let docs = Documents {
        name: "Exodus".into(),
        extensions: crate::view::EXTENSIONS
            .iter()
            .map(|e| e.to_string())
            .collect(),
        import_extensions: Vec::new(),
        initial: vec![(name, Box::new(shared) as Box<dyn App>)],
        panel_if_empty: false,
    };
    let opened = |_: &std::path::Path| -> Result<Box<dyn App>, String> {
        Err("the self test opens no other file".into())
    };
    if let Err(e) = run_documents(docs, opened) {
        eprintln!("exodus: {e}");
        return 1;
    }
    match selftest::outcome() {
        Some(Ok(())) => {
            eprintln!("exodus: live window test passed");
            0
        }
        Some(Err(e)) => {
            eprintln!("exodus: live window test FAILED: {e}");
            1
        }
        None => {
            eprintln!("exodus: the window closed before the live window test finished");
            1
        }
    }
}
