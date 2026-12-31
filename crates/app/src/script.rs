//! Scripted interaction for checking by eye and for regression tests:
//! `exodus --script <file.opj|example:|synth:RxC> <script.txt> <outdir>`.
//!
//! An offscreen window replays a small text script through the same event handler the real
//! window uses and renders PNGs at `shot` lines. Nothing here touches the screen, the
//! pasteboard or another application. Every line is timed into `<outdir>/log.txt`; a handler
//! or frame over 16 ms is marked `SLOW`.
//!
//! Use `example:` to open the bundled project with its real save and source workflow.
//! The file may be `synth:ROWSxCOLS` for a generated sheet of that size. `$DIR` in a line is the
//! output folder.
//!
//! Lines (one command each, `#` outside quotes starts a comment, tokens may be "quoted": a
//! quoted `"Book1 #2"` keeps its `#`):
//!
//! | Command | Does |
//! |---|---|
//! | `size W H` | resizes the window |
//! | `theme dark\|light` | the system appearance |
//! | `contrast on\|off`, `opaque on\|off` | increase contrast or reduce transparency |
//! | `view desktop\|grid` | lays the folders out that way, as the toolbar's switch does |
//! | `motion on\|off` | animations (off: targets at once); with on, `wait MS` moves the clock |
//! | `overlay NAME mid\|slide\|noslide\|rest` | NAME is export, import, save, strip, menu, warnings, results, flash, source or inspector: logs its fade (`overlay export amount=0.43 dy=-6.8 scale=1.000`) and fails unless it is on its way (`mid`: amount strictly between 0 and 1), on its way and sliding (`slide`) or not sliding (`noslide`, Reduce Motion), or at rest |
//! | `animating yes\|no` | fails unless the window asks for frames (yes) or is idle and would be drawn from its targets (no) |
//! | `click T [mods]`, `dclick T`, `rclick T`, `hover T` | a click, double click, right click, move |
//! | `down T [mods]`, `move T`, `up T`, `cancelpointer` | press, drag, release or interrupt a gesture |
//! | `drag T T [mods]`, `dragheld T T [mods]` | a drag in eight steps, released or still held |
//! | `scroll DX DY T [mods] [lines] [begin\|fingers\|momentum]` | a trackpad (or wheel with `lines`) scroll; the phase starts a gesture, continues it, or glides after it (none: a pause of 300 ms on the script clock, `wait MS`, ends a gesture) |
//! | `pinch D T` | a magnify gesture |
//! | `key NAME [mods]` | a key: a letter, digit, return, tab, esc, up, down, left, right, delete, backspace, fdelete, home, end, pageup, pagedown, backslash, equal, minus, f6 |
//! | `type TEXT`, `text TEXT` | key presses per character, or text committed by an input method |
//! | `ctxmenu` | logs the open context menu: its items with shortcuts, `(off)` for those that cannot be chosen, `(on)` for checked ones, `>` for submenus |
//! | `choose PATH` | chooses an item of the open context menu by title (`Plot As > Scatter` for a submenu's); fails when it is missing or off; a menu bar action it asks for (Copy, Paste, Export Graph) runs at once |
//! | `clip TEXT` | the script's pasteboard, which a context menu's Paste reads and its Copy and Cut write (`\t`, `\n` escapes) |
//! | `menu ACTION` | a menu item: Undo Redo Cut Copy Paste SelectAll ToggleInspector FitPage ZoomIn ZoomOut CloseTab Plot Describe Compare AddText (or "Add Text") (Save and Save As are left out: they would write the file opened) |
//! | `paste TEXT`, `pastefile PATH`, `pastegen ROWS COLS` | Paste with that pasteboard (`\t`, `\n` escapes) |
//! | `analysisinfo` | waits for Describe or Compare and logs the result as text |
//! | `settle` | waits for previews computed in the background |
//! | `curvesinfo` | logs the open Process panel or peak workspace: the operation, what the preview would write and warns of, the baseline, the peaks and their fit, and every control's name |
//! | `noteinfo` | logs the focused note's wrapped lines (`note line: TEXT` each), the widest, and the pane's room |
//! | `graphinfo` | logs the focused graph's layer ranges and, per plot, its points drawn or why none |
//! | `axisinfo` | logs every axis of the focused graph: range, number format, decimals, factor, sizes, tick directions and length, the opposite axis, the grids and the number of breaks |
//! | `objects` | logs every text and the legend of the focused graph (`layer 0 text 1: ".." at x,y size S`) and the plot count of each layer |
//! | `objfield` | logs the open text field's rectangle and its pane's; fails when the field sticks out of the pane |
//! | `plotstyle` | logs every plot of the focused graph with its colour, width, line, symbol, size, symbol colour and hollowness, and the style editor's note |
//! | `warnings` | logs each warning and note of the panel: subject, the tree row it opens, message, offset |
//! | `hidden` | logs the hidden plots of the focused graph (`hidden L0: N plots`, then `hidden L0 K0 at P: COLUMN KIND` each) |
//! | `dragcol T T` | drags a column header (`head:C`) in one jump onto a graph pane and logs `dragcol: plots BEFORE -> AFTER` over all graphs, with the note of a refusal |
//! | `tooltip T` | logs `tooltip: TEXT` the pointer at T would show (`(none)` when nothing) |
//! | `cat PATH` | logs a text file's first 30 lines as `file: LINE` |
//! | `mkfile PATH ENC TEXT`, `mkxlsx PATH` | writes a data file for an import: ENC is utf8, utf8bom, utf16, utf16be or latin1 (`\t`, `\n` escapes in TEXT); `mkxlsx` a small two-sheet workbook with a units row, dates and formula cells |
//! | `import PATH...`, `importset KEY VALUE`, `importgo`, `importcancel` | the import sheet: files chosen or dropped, a click on a setting (encoding utf8\|utf16le\|utf16be\|latin1, delimiter comma\|tab\|semicolon\|whitespace, decimal point\|comma, comments, headers plus\|minus, role N, type COLUMNLETTER, dest book\|sheet\|append, multi book\|sheet, file N, sheet N), Import, Cancel; `state` lists the guesses as `import ...` lines and what Save would refuse as `save refuses: ...` |
//! | `sourcecheck` | looks at every file an imported sheet remembers now; the bar over a book whose file changed (`source bar:` in `state`) is what it shows, and `source:reimport` and `source:dismiss` are the bar's buttons as targets |
//! | `catalog` | logs the saved window stack, descriptions, plot sources and fidelity |
//! | `describe` | logs the current focus or selection description used by the desktop and browser |
//! | `shot NAME` | renders `<outdir>/NAME.png` |
//! | `fitcheck` | fails unless every unzoomed graph pane, as drawn now (animated rectangles) and at its target, shows its page whole, centred, with the page touching the pane's drawing area on its width or height 8 pt inside (within 1 pt); logs each page against its pane |
//! | `shown R C` | logs the text the grid draws in that cell, with `(muted)` for a report link the file holds no value for and `(masked)` for a cell in a masked row |
//! | `texts` | logs every text of the focused graph's scene (tick labels, titles, legend) |
//! | `selsheet B K` | selects cell A1 of sheet K of the book at tree row B (as its sheet tab does) |
//! | `sweep [raster [SCALE]]` | opens every window in turn and logs the slowest frame; `raster` also draws each into a bitmap at SCALE |
//! | `folders` | logs every folder of the tree as `folder /A/B: open\|collapsed[, shown], visible\|hidden` |
//! | `state`, `tree`, `cell R C`, `col BOOKROW SHEET COL [N]`, `menus` | writes what is in the window to the log |
//! | `repeat N` ... `end` | the lines between, N times |
//! | `paintbench N` | paints N frames and logs mean and max |
//! | `save PATH` | writes the worksheet edits through `exodus_opj::ProjectEdit` to PATH (never under `~/Downloads`, never the file opened), reads it back and compares |
//! | `open PATH`, `open corpus:NAME`, `reopen` | opens a file in the window (a corpus file as a copy in the output folder), or reads the document again |
//! | `filesave`, `filesaveas`, `panel PATH [OPEN...]`, `button NAME`, `close` | File > Save and Save As on the document (never one under `~/Downloads`), the save panel's answer (with the files open elsewhere), a sheet button, a window close |
//! | `verify [PATH]` | reads the document (or PATH) back and compares every worksheet cell, name, designation and label with the window, column kinds included |
//! | `disk append\|readonly\|writable\|remove [PATH]` | changes the document's file (or PATH) behind the window's back |
//! | `expect TEXT` | fails the line unless TEXT is in what was logged since the last `expect` or in the window's state now (quotes ignored) |
//! | `expectnot TEXT` | fails the line if TEXT is in the window's state now |
//!
//! Targets `T`: `X Y` in points, or one token: `title` (the title strip, left of centre), `tree:NAME` (first tree row whose text starts
//! with NAME), `treerow:K`, `cu:NAME` (a control of the Process panel or peak workspace, as `curvesinfo` lists them), `cell:R,C`, `head:C`, `rownum:R` (focused grid), `frame:FX,FY`
//! (fractions of the focused graph's first layer frame), `axis:x|y`, `treetri:NAME` (the disclosure triangle of a folder row), `treedot:K` (where tree row K's dot sits), `tab:P,I`, `pane:P,FX,FY`, `desk:NAME,PART` (a window of the desk: title, body, min, max, left, right, bottom, corner, or its chip on the shelf),
//! `center:FX,FY`, `menu:TITLE` (context menu item), `field:from|to|step|minor|title`,
//! `colfield:long|units|comments`, `desig:K`, `setvalues`, `form:formula|from|to|apply|cancel`,
//! `an:ID` (a control of Describe or Compare: `column`, `describe`, `compare`, `q-groups`, `welcht`, `add`, `copy`, ..., scrolled into view), `gridbar:thumb|above|below` (the grid of panes' scroll bar: its thumb, the track above or
//! below it), `chip:K`, `fitbtn:K`, `param:K`, `lock:K`, `fitrange`, `fitformula`, `weights:K`, `xfrom`, `xto`, `toggle:K` (bounds, confidence band, prediction band), `min:K`, `max:K`, `share:K`, `scope:K` (fit all plots, global fit),
//! `axfmt:CTL` (a control of the axis format section: `dec\|sci\|eng\|thou\|e`, `dec-`, `dec+`, `factor-`, `factor+`, `label-`, `label+`, `title-`, `title+`, `titlefont-default\|arial\|times`, `labelfont-default\|arial\|times`, `major-in\|out\|both\|none`, `minor-...`, `len-`, `len+`, `width-`, `width+`, `line:K`, `numbers:K`, `titlecolor:K` (palette colour K), `opp-on`, `opp-off`, `grid-major`, `grid-minor`, `gridstyle-major`, `gridcolor-major`, `reverse`, `rescale`, `addbreak`, `breakfrom`, `breakto`, `breakapply`, `rmbreakN`), `style:CTL` (a control of the plot style editor: `tab:style\|fit`, `type:K` (plot type K of Line, Scatter, Line + Symbol, Column, Bar, Area, Step), `swatch:K`, `used:K`, `hex`, `colorof:line\|symbols`, `w-`, `w`, `w+`, `dash:K`, `sym:K`, `s-`, `s`, `s+`, `filled`, `hollow`, `hide`, `match`), `plotrow:L,P`, `hiddenrow:L,K` and `axisrow:L,x\|y` (rows of the graph inspector; `hiddenrow` is the Show toggle of hidden plot K), `legend:K`, `text:K` and `legendbox` (a text or the legend of the first layer), `obj:smaller\|larger\|edit\|delete\|regenerate` (the object inspector), `obj:font:default\|arial\|times\|courier` (the font of the selected texts or legend), `pt:F` (point of the first plot at fraction F), `sheetcaption` (the sheet's name above the grid), `badge:P`, `warning:K` (entry K of the warnings panel), `sheettab:K` (sheet
//! tab K of the focused grid), `inssheet:K` (sheet row K of the book inspector).
//! Modifiers: `cmd`, `shift`, `alt` (or `opt`), `ctrl`.

use crate::platform::{
    Action, App, Event, Modifiers, MouseButton, Request, Size, render_frame_png,
};
use crate::view::Viewer;
use exodus_model::host::Instant;
use exodus_model::{Cell, ColumnData, ColumnRef, Project, Window};
use exodus_scene::{Point, Rect};
use std::fmt::Write as _;
use std::path::Path;

const SLOW_MS: f64 = 16.0;

pub(crate) struct Run {
    pub(crate) v: Viewer,
    dir: std::path::PathBuf,
    log: String,
    file: String,
    clock_ms: f64,
    /// Where the log stood at the last `expect`.
    mark: usize,
    /// The pasteboard's text: what the last Copy or Cut put there, or `clip` set.
    clip: Option<String>,
}

fn mid(r: Rect) -> Point {
    Point {
        x: r.x + r.width / 2.0,
        y: r.y + r.height / 2.0,
    }
}

fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// `line` up to a `#` outside quotes: a quoted `"Book1 #2"` keeps its `#`.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

fn unescape(s: &str) -> String {
    s.replace("\\t", "\t")
        .replace("\\n", "\n")
        .replace("\\r", "\r")
        // Tokens lose their quotes; `\q` types one.
        .replace("\\q", "\"")
}

fn mods_of(toks: &[String]) -> Modifiers {
    let mut m = Modifiers::default();
    for t in toks {
        match t.as_str() {
            "cmd" => m.cmd = true,
            "shift" => m.shift = true,
            "alt" | "opt" => m.alt = true,
            "ctrl" => m.ctrl = true,
            _ => {}
        }
    }
    m
}

fn key_code(name: &str) -> Option<(u16, String)> {
    let letters = [
        ('a', 0),
        ('s', 1),
        ('d', 2),
        ('f', 3),
        ('h', 4),
        ('g', 5),
        ('z', 6),
        ('x', 7),
        ('c', 8),
        ('v', 9),
        ('b', 11),
        ('q', 12),
        ('w', 13),
        ('e', 14),
        ('r', 15),
        ('y', 16),
        ('t', 17),
        ('1', 18),
        ('2', 19),
        ('3', 20),
        ('4', 21),
        ('6', 22),
        ('5', 23),
        ('9', 25),
        ('7', 26),
        ('8', 28),
        ('0', 29),
        ('o', 31),
        ('u', 32),
        ('i', 34),
        ('p', 35),
        ('l', 37),
        ('j', 38),
        ('k', 40),
        ('n', 45),
        ('m', 46),
    ];
    let named = match name {
        "return" => Some((36, "\r")),
        "enter" => Some((76, "\u{3}")),
        "tab" => Some((48, "\t")),
        "esc" => Some((53, "\u{1b}")),
        "backspace" | "delete" => Some((51, "\u{7f}")),
        "fdelete" => Some((117, "")),
        "f6" => Some((97, "")),
        "?" => Some((44, "?")),
        "home" => Some((115, "")),
        "end" => Some((119, "")),
        "pageup" => Some((116, "")),
        "pagedown" => Some((121, "")),
        "left" => Some((123, "")),
        "right" => Some((124, "")),
        "down" => Some((125, "")),
        "up" => Some((126, "")),
        "backslash" => Some((42, "\\")),
        "equal" => Some((24, "=")),
        "minus" => Some((27, "-")),
        "space" => Some((49, " ")),
        _ => None,
    };
    if let Some((k, t)) = named {
        return Some((k, t.to_string()));
    }
    let mut cs = name.chars();
    let c = cs.next()?;
    if cs.next().is_some() {
        return None;
    }
    letters
        .iter()
        .find(|(l, _)| *l == c)
        .map(|&(_, k)| (k, c.to_string()))
}

fn action_of(name: &str) -> Option<Action> {
    Some(match name {
        "Undo" => Action::Undo,
        "Redo" => Action::Redo,
        "Cut" => Action::Cut,
        "Copy" => Action::Copy,
        "Paste" => Action::Paste,
        "SelectAll" => Action::SelectAll,
        "ToggleInspector" => Action::ToggleInspector,
        "ExportGraph" => Action::ExportGraph,
        "CopyGraph" => Action::CopyGraph,
        "FitPage" => Action::FitPage,
        "ZoomIn" => Action::ZoomIn,
        "ZoomOut" => Action::ZoomOut,
        "CloseTab" => Action::CloseTab,
        "Plot" => Action::Plot,
        "AddText" | "Add Text" => Action::AddText,
        "Describe" => Action::Describe,
        "Compare" => Action::Compare,
        "DrawLine" => Action::DrawLine,
        "DrawArrow" => Action::DrawArrow,
        "DrawRectangle" => Action::DrawRectangle,
        "DrawEllipse" => Action::DrawEllipse,
        "LayerAndPage" => Action::LayerAndPage,
        "Quality" => Action::Quality,
        "Find" => Action::Find,
        "Process" => Action::Process,
        "Peaks" => Action::Peaks,
        "ExportCsv" => Action::ExportCsv,
        "ExportTsv" => Action::ExportTsv,
        "CopyWithLabels" => Action::CopyWithLabels,
        "FindInSheet" => Action::FindInSheet,
        "GoToRow" => Action::GoToRow,
        "Mask" => Action::Mask,
        "FillDown" => Action::FillDown,
        "FillSeries" => Action::FillSeries,
        "RemoveDuplicates" => Action::RemoveDuplicates,
        "Transpose" => Action::Transpose,
        "InsertSheet" => Action::InsertSheet,
        "Unmask" => Action::Unmask,
        "SortAscending" => Action::SortAscending,
        "SortDescending" => Action::SortDescending,
        "NewWorkbook" => Action::NewWorkbook,
        "NewFolder" => Action::NewFolder,
        "NewNote" => Action::NewNote,
        "Rename" => Action::Rename,
        "Duplicate" => Action::Duplicate,
        "DeleteItem" => Action::DeleteItem,
        _ => return None,
    })
}

fn pair(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

pub(crate) fn synth(spec: &str) -> Option<Project> {
    use exodus_model::{Column, Designation, Folder, Workbook, Worksheet};
    let (r, c) = spec.split_once('x')?;
    let (rows, cols): (usize, usize) = (r.parse().ok()?, c.parse().ok()?);
    let mut taken = std::collections::BTreeSet::new();
    let columns = (0..cols)
        .map(|c| {
            let name = crate::sheetedit::next_name(&taken);
            taken.insert(name.clone());
            Column {
                name,
                designation: if c == 0 {
                    Designation::X
                } else {
                    Designation::Y
                },
                data: ColumnData::Numeric(
                    (0..rows)
                        .map(|r| {
                            let x = r as f64 * 1e-3;
                            if c == 0 {
                                x
                            } else {
                                (x * c as f64).sin() + 0.1 * c as f64
                            }
                        })
                        .collect(),
                ),
                ..Column::default()
            }
        })
        .collect();
    Some(Project {
        root: Folder {
            windows: vec![Window::Workbook(Workbook {
                id: Default::default(),
                name: "Synth".into(),
                label: String::new(),
                sheets: vec![Worksheet {
                    name: "Sheet1".into(),
                    columns,
                }],
            })],
            ..Folder::default()
        },
        ..Project::default()
    })
}

impl Run {
    /// A run over `v` that writes its pictures to `dir`: the live-window self test uses its
    /// targets and state text. Only that Windows test calls it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn new(v: Viewer, dir: std::path::PathBuf, file: &str) -> Run {
        Run {
            v,
            dir,
            log: String::new(),
            file: file.to_string(),
            clock_ms: 0.0,
            mark: 0,
            clip: None,
        }
    }

    fn note(&mut self, s: &str) {
        let _ = writeln!(self.log, "{s}");
    }

    fn handle(&mut self, e: Event) {
        let t0 = Instant::now();
        let what = format!("{e:?}");
        self.v.handle(e);
        self.wait_step(t0);
        self.perform_requests();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        if ms > SLOW_MS {
            let short: String = what.chars().take(90).collect();
            self.note(&format!("  SLOW handle {ms:.1} ms: {short}"));
        }
    }

    /// A step that runs beside the window: says how long the window was blocked, then waits.
    fn wait_step(&mut self, since: Instant) {
        if self.v.tree_running().is_some() {
            let ms = since.elapsed().as_secs_f64() * 1e3;
            self.note(&format!("  beside the window, blocked {ms:.1} ms"));
            self.v.tree_wait();
        }
    }

    /// What the platform does with a context menu's `Request::Perform` and `CopyText`: the menu
    /// bar action runs with the script's pasteboard, and what it copies goes back into it. Other
    /// requests stay for the `requests` command.
    fn perform_requests(&mut self) {
        while let Some(at) = self
            .v
            .save
            .requests
            .iter()
            .position(|r| matches!(r, Request::Perform(_) | Request::CopyText(_)))
        {
            match self.v.save.requests.remove(at) {
                Request::Perform(a) => {
                    let pasted = (a == Action::Paste).then(|| self.clip.clone()).flatten();
                    let done = self.v.perform(a, pasted.as_deref());
                    let mut what = format!("  perform {a:?}");
                    if let Some(c) = &done.copied {
                        what.push_str(&format!(" copied {} bytes", c.len()));
                        self.clip = Some(c.clone());
                    }
                    if !done.copied_data.is_empty() {
                        what.push_str(&format!(
                            " copied {} pasteboard items",
                            done.copied_data.len()
                        ));
                    }
                    self.note(&what);
                }
                Request::CopyText(t) => {
                    self.note(&format!("  perform CopyText {} bytes", t.len()));
                    self.clip = Some(t);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn focused(&mut self) -> Option<crate::view::PaneView> {
        let views = self.v.pane_views();
        views.into_iter().find(|p| p.focused)
    }

    pub(crate) fn focused_grid(&mut self) -> Option<(usize, usize)> {
        let pv = self.focused()?;
        let (key, sheet, _) = pv.grid?;
        Some((key.book, sheet))
    }

    fn frame_point(&mut self, fx: f64, fy: f64) -> Option<Point> {
        let pv = self.focused()?;
        let t = pv.tab?;
        let pl = self.v.placement(pv.id, t, pv.parts.body)?;
        let Some(Window::Graph(g)) = self.v.window(t) else {
            return None;
        };
        let f = g.layers.first()?.frame;
        Some(pl.to_screen(Point {
            x: f.x + f.width * fx,
            y: f.y + f.height * fy,
        }))
    }

    fn card(&self) -> Option<crate::layout::FitCard> {
        let ins = self.v.detail_inspector()?;
        self.v.fit_card_rects(ins).map(|(_, c)| c)
    }

    /// The screen point of a target, consuming one or two tokens.
    /// Draws until no result of the statistics panel is still being computed.
    fn settle_analysis(&mut self) {
        for _ in 0..4 {
            self.v.paint();
            if !self.v.analysis_pending() {
                break;
            }
            self.v.analysis_wait();
        }
        self.v.paint();
    }

    fn target(&mut self, toks: &[String]) -> Result<(Point, usize), String> {
        let first = toks.first().ok_or("missing target")?;
        if let Ok(x) = first.parse::<f64>() {
            let y: f64 = toks
                .get(1)
                .and_then(|s| s.parse().ok())
                .ok_or("missing y")?;
            return Ok((Point { x, y }, 2));
        }
        let (kind, arg) = first.split_once(':').unwrap_or((first.as_str(), ""));
        let p = self.named(kind, arg);
        p.map(|p| (p, 1))
            .ok_or_else(|| format!("target {first} not found"))
    }

    pub(crate) fn named(&mut self, kind: &str, arg: &str) -> Option<Point> {
        match kind {
            // The window's own title strip, left of centre: the file name and the zoom pill
            // sit elsewhere.
            "an" => {
                // A control of Describe or Compare, scrolled into view first.
                for _ in 0..3 {
                    self.settle_analysis();
                    let ins = self.v.chrome().inspector?;
                    let r = self
                        .v
                        .analysis
                        .hits
                        .iter()
                        .find(|h| h.cmd.id() == arg)?
                        .rect;
                    let over = (r.y + r.height + 8.0 - (ins.y + ins.height)).max(0.0);
                    let under = (ins.y - r.y).max(0.0);
                    if over == 0.0 && under == 0.0 {
                        return Some(mid(r));
                    }
                    self.v.panel_scroll(under - over);
                }
                None
            }
            "search" => self.v.search_target(arg),
            "find" => self.v.find_target(arg),
            // A control of the Process panel or the peak workspace, by its name.
            "cu" => {
                // Scrolled into view first: the Image panel is taller than a small window.
                for _ in 0..3 {
                    self.v.paint();
                    let r = self.v.curves.rect(arg)?;
                    let ins = self.v.chrome().inspector?;
                    let over = (r.y + r.height + 8.0 - (ins.y + ins.height)).max(0.0);
                    let under = (ins.y - r.y).max(0.0);
                    if over == 0.0 && under == 0.0 {
                        break;
                    }
                    self.v.panel_scroll(under - over);
                }
                self.v.paint();
                self.v.curves.rect(arg).map(mid)
            }
            "trace" | "panel" => {
                self.v.paint();
                let ins = self.v.chrome().inspector?;
                if kind == "panel" && arg.eq_ignore_ascii_case("back") {
                    return self.v.panel_back(self.v.detail_contents(ins)).map(mid);
                }
                let panel = self.v.plot_panel(ins)?;
                let cmd = if kind == "trace" {
                    let (l, k) = arg.split_once(',')?;
                    crate::inspector::Control::Trace(crate::trace::Key {
                        layer: l.parse().ok()?,
                        plot: k.parse().ok()?,
                    })
                } else {
                    panel
                        .buttons
                        .iter()
                        .map(|(c, _)| *c)
                        .find(|c| format!("{c:?}").eq_ignore_ascii_case(arg))?
                };
                panel.button(cmd).map(mid)
            }
            "sample" => {
                let pv = self.focused()?;
                let row = pv.tab?;
                let parts: Vec<_> = arg
                    .split(',')
                    .map(str::parse::<usize>)
                    .collect::<Result<_, _>>()
                    .ok()?;
                let [l, k, n] = parts[..] else { return None };
                let pt = self
                    .v
                    .graphs
                    .get(&row)?
                    .geom
                    .points
                    .iter()
                    .find(|q| q.layer == l && q.plot == k && q.row == n)?;
                Some(
                    self.v
                        .placement(pv.id, row, pv.parts.body)?
                        .to_screen(pt.at),
                )
            }
            "dock" => {
                let a = self.v.dock_area()?;
                let d = self.v.dock(a)?;
                Some(match arg {
                    "book" => mid(d.book),
                    "close" => mid(d.close),
                    _ => {
                        let p = Point {
                            x: a.x + 67.,
                            y: d.row_y(arg.parse().ok()?) + 13.,
                        };
                        if !crate::layout::contains(d.body, p) {
                            return None;
                        }
                        p
                    }
                })
            }
            "tool" => {
                let ch = self.v.chrome();
                let mut tools = self.v.toolbar(&ch).tools;
                tools.extend(self.v.sidebar_tools(&ch));
                tools.extend(self.v.compare_tools(&ch));
                if let Some(b) = self.v.toast_box() {
                    tools.push((crate::studio::Tool::Dismiss, b));
                }
                tools
                    .into_iter()
                    .find(|(t, _)| {
                        let name = match t {
                            crate::studio::Tool::Page(p) => format!("{p:?}"),
                            _ => format!("{t:?}"),
                        };
                        name.eq_ignore_ascii_case(arg)
                    })
                    .map(|(_, r)| crate::studio::mid(r))
            }
            "title" => Some(Point {
                x: self.v.chrome().title.x + self.v.chrome().title.width * 0.3,
                y: 4.0,
            }),
            "tree" | "treerow" | "treedot" | "treetri" => {
                let row = if kind == "treerow" || kind == "treedot" {
                    arg.parse().ok()?
                } else {
                    let vis = self.v.visible_rows();
                    let all: Vec<usize> = (0..self.v.rows.len()).collect();
                    // A row inside a fold is found too (and unfolded below), as a person
                    // would open the folder first.
                    *[&vis, &all].iter().find_map(|set| {
                        set.iter()
                            .find(|&&i| self.v.rows[i].text == arg)
                            .or_else(|| set.iter().find(|&&i| self.v.rows[i].text.starts_with(arg)))
                    })?
                };
                if self.v.chrome().sidebar.is_none() {
                    self.v.show_project();
                }
                if kind != "treetri" {
                    self.v.expand_parents(row);
                }
                self.v.reveal_project_row(row);
                let r = self.v.navigator(self.v.chrome().tree).get(row)?;
                if kind == "treedot" {
                    // Where the dot of a window open in another view sits.
                    return Some(Point {
                        x: r.x + r.width - 10.0,
                        y: r.y + r.height / 2.0,
                    });
                }
                if kind == "treetri" {
                    // On a folder's disclosure triangle, which only folds it.
                    let depth = self.v.rows[row].depth.saturating_sub(1);
                    let g = crate::layout::tree_glyph(r, depth);
                    return Some(Point {
                        x: g.x + 8.0,
                        y: r.y + r.height / 2.0,
                    });
                }
                // Right of any disclosure triangle, which only folds a folder.
                Some(Point {
                    x: r.x + r.width * 0.6,
                    y: r.y + r.height / 2.0,
                })
            }
            "cell" => {
                let (r, c) = pair(arg)?;
                let (b, s) = self.focused_grid()?;
                self.v
                    .cell_box(
                        b,
                        s,
                        crate::gridsel::Pos {
                            row: r as usize,
                            col: c as usize,
                        },
                    )
                    .map(mid)
            }
            "head" => {
                let col: usize = arg.parse().ok()?;
                let (b, s) = self.focused_grid()?;
                let (key, g, _) = self.v.grid_of(b, s)?;
                let sx = self.v.scroll.get(&key).map_or(0.0, |s| s.0);
                let c = g.cell_rect(0, col, sx, 0.0);
                Some(Point {
                    x: c.x + c.width / 2.0,
                    y: g.head.y + g.head.height / 2.0,
                })
            }
            // The right edge of a column's header, where it is dragged.
            "edge" => {
                let col: usize = arg.parse().ok()?;
                let (b, s) = self.focused_grid()?;
                let (key, g, _) = self.v.grid_of(b, s)?;
                let sx = self.v.scroll.get(&key).map_or(0.0, |s| s.0);
                let c = g.cell_rect(0, col, sx, 0.0);
                Some(Point {
                    x: c.x + c.width - 1.0,
                    y: g.head.y + g.head.height / 2.0,
                })
            }
            "rownum" => {
                let row: usize = arg.parse().ok()?;
                let (b, s) = self.focused_grid()?;
                let (key, g, _) = self.v.grid_of(b, s)?;
                let sy = self.v.scroll.get(&key).map_or(0.0, |s| s.1);
                let c = g.cell_rect(row, 0, 0.0, sy);
                Some(Point {
                    x: g.body.x + 20.0,
                    y: c.y + c.height / 2.0,
                })
            }
            "sheetcaption" => {
                let (_, _, g) = self.focused()?.grid?;
                Some(mid(g.caption?))
            }
            "sheettab" => {
                let pv = self.focused()?;
                let (key, sheet, g) = pv.grid?;
                let strip = self.v.sheet_tabs(key.book, sheet, g.sheet_bar?);
                let b = match arg {
                    "prev" => strip.pager?[0],
                    "list" => strip.pager?[1],
                    "next" => strip.pager?[2],
                    _ => {
                        let k: usize = arg.parse().ok()?;
                        let (_, r) = strip.tabs.into_iter().find(|(i, _)| *i == k)?;
                        if !crate::layout::contains(strip.clip, mid(r)) {
                            return None;
                        }
                        r
                    }
                };
                Some(mid(b))
            }
            "inssheet" => {
                let k: usize = arg.parse().ok()?;
                let ins = self.v.detail_inspector()?;
                let (_, r) = self
                    .v
                    .inspector_sheet_rows(ins)
                    .into_iter()
                    .find(|(i, _)| *i == k)?;
                Some(mid(r))
            }
            "frame" => {
                let (fx, fy) = pair(arg)?;
                self.frame_point(fx, fy)
            }
            "axis" => {
                let pv = self.focused()?;
                let t = pv.tab?;
                let pl = self.v.placement(pv.id, t, pv.parts.body)?;
                let want = if arg == "y" {
                    crate::figure::AxisKind::Y
                } else {
                    crate::figure::AxisKind::X
                };
                let ax = self
                    .v
                    .graphs
                    .get(&t)?
                    .geom
                    .axes
                    .iter()
                    .find(|a| a.kind == want)?;
                Some(pl.to_screen(Point {
                    x: (ax.a.x + ax.b.x) / 2.0,
                    y: (ax.a.y + ax.b.y) / 2.0,
                }))
            }
            "desk" => {
                let (name, part) = arg.rsplit_once(',')?;
                self.v.desk_target(name, part)
            }
            "tab" => {
                let (p, i) = pair(arg)?;
                let views = self.v.pane_views();
                let r = views.get(p as usize)?.tabs.get(i as usize)?.1;
                Some(Point {
                    x: r.x + 20.0_f64.min(r.width / 2.0),
                    y: r.y + r.height / 2.0,
                })
            }
            "pane" => {
                let mut it = arg.split(',');
                let p: usize = it.next()?.parse().ok()?;
                let fx: f64 = it.next()?.parse().ok()?;
                let fy: f64 = it.next()?.parse().ok()?;
                let views = self.v.pane_views();
                let b = views.get(p)?.parts.body;
                Some(Point {
                    x: b.x + b.width * fx,
                    y: b.y + b.height * fy,
                })
            }
            "gridbar" => {
                let c = self.v.chrome().center;
                let max = self.v.ws.max_scroll(c);
                let b = crate::gridscroll::bar(c, self.v.ws.scroll, max)?;
                let x = b.thumb.x + b.thumb.width / 2.0;
                match arg {
                    "thumb" => Some(mid(b.thumb)),
                    "above" => Some(Point {
                        x,
                        y: b.track.y + 2.0,
                    }),
                    "below" => Some(Point {
                        x,
                        y: b.track.y + b.track.height - 2.0,
                    }),
                    _ => None,
                }
            }
            "center" => {
                let (fx, fy) = pair(arg)?;
                let c = self.v.chrome().center;
                Some(Point {
                    x: c.x + c.width * fx,
                    y: c.y + c.height * fy,
                })
            }
            "menu" => {
                // An item of the open menu, else of its open submenu.
                let m = self.v.context_menu.clone()?;
                let (w, h) = (self.v.size.width, self.v.size.height);
                let (_, boxes) = m.rects(w, h);
                let main = m
                    .items
                    .iter()
                    .zip(boxes)
                    .find_map(|(i, b)| (i.as_ref()?.title == arg).then_some(b?));
                main.or_else(|| {
                    let (items, _, boxes) = m.sub_rects(w, h)?;
                    items
                        .iter()
                        .zip(boxes)
                        .find_map(|(i, b)| (i.as_ref()?.title == arg).then_some(b?))
                })
                .map(mid)
            }
            "exp" => {
                // The export sheet's chips: pdf svg png tiff, w85 w114 w174, custom, d300 d600 d1200.
                use crate::exportview::Chip;
                let want = match arg {
                    "custom" => Chip::Custom,
                    "transparent" => Chip::Transparent,
                    a if a.starts_with('w') => {
                        let mm: f64 = a[1..].parse().ok()?;
                        Chip::Preset(
                            crate::figexport::PRESETS
                                .iter()
                                .position(|(_, w)| (*w - mm).abs() < 1e-9)?,
                        )
                    }
                    a if a.starts_with('d') => Chip::Dpi(a[1..].parse().ok()?),
                    a => Chip::Format(crate::figexport::FigFormat::parse(a)?),
                };
                if matches!(want, Chip::Preset(_) | Chip::Custom) {
                    self.v.export.menu = true
                }
                let g = self.v.export_geom()?;
                g.chips
                    .iter()
                    .find(|(c, _, _)| *c == want)
                    .map(|(_, _, r)| mid(*r))
            }
            "field" => {
                use crate::edit::Field;
                let f = match arg {
                    "from" => Field::From,
                    "to" => Field::To,
                    "step" => Field::MajorStep,
                    "minor" => Field::MinorTicks,
                    _ => Field::Title,
                };
                let ins = self.v.detail_inspector()?;
                let id = self.v.selected_axis()?;
                Some(mid(self.v.axis_panel_rects(ins, id).field(f)))
            }
            "colfield" | "desig" | "setvalues" => {
                let ins = self.v.detail_inspector()?;
                let panel = crate::sheetview::column_panel(ins);
                match kind {
                    "colfield" => {
                        let k = match arg {
                            "long" => 0,
                            "units" => 1,
                            _ => 2,
                        };
                        Some(mid(panel.fields[k]))
                    }
                    "desig" => {
                        let k: f64 = arg.parse().ok()?;
                        let w = panel.designation.width / 7.0;
                        Some(Point {
                            x: panel.designation.x + w * (k + 0.5),
                            y: panel.designation.y + panel.designation.height / 2.0,
                        })
                    }
                    _ => Some(mid(panel.set_values)),
                }
            }
            "form" => {
                let ins = self.v.detail_inspector()?;
                let f = self.v.form_rects(ins)?;
                Some(mid(match arg {
                    "formula" => f.formula,
                    "from" => f.from,
                    "to" => f.to,
                    "apply" => f.apply,
                    _ => f.cancel,
                }))
            }
            "chip" => {
                let k: usize = arg.parse().ok()?;
                self.card().and_then(|c| c.chips.get(k).copied()).map(mid)
            }
            // `alpha:PART:PERCENT` (`alpha:obj:PERCENT`): that place on a transparency slider.
            "alpha" => {
                let (part, percent) = arg.split_once(':')?;
                let percent: f64 = percent.parse().ok()?;
                let row = if part == "obj" {
                    self.v.paint();
                    let b = crate::objects::Btn::named("alpha")?;
                    let buttons = self.v.objs.buttons.borrow();
                    buttons.iter().find(|(_, k)| *k == b)?.0
                } else {
                    self.v.studio.traces.advanced = true;
                    let ctl = crate::plotstyleview::Ctl::named(&format!("alpha:{part}"))?;
                    let ins = self.v.detail_inspector()?;
                    let pn = self.v.style_panel(ins)?;
                    let controls = self.v.style_controls(&pn);
                    controls.into_iter().find(|(c, _)| *c == ctl)?.1
                };
                let rail = crate::transparency::rail(row);
                Some(Point {
                    x: rail.x + rail.width * percent / 100.0,
                    y: rail.y + rail.height / 2.0,
                })
            }
            "style" => {
                self.v.studio.traces.advanced = true;
                let ctl = crate::plotstyleview::Ctl::named(arg)?;
                let ins = self.v.detail_inspector()?;
                let pn = self.v.style_panel(ins)?;
                self.v
                    .style_controls(&pn)
                    .into_iter()
                    .find(|(c, _)| *c == ctl)
                    .map(|(_, b)| mid(b))
            }
            "heat" => {
                self.v.studio.traces.advanced = true;
                let ctl = crate::heatview::HeatCtl::named(arg)?;
                self.v.paint();
                self.v.heat_ctl_box(ctl).map(mid)
            }
            "axfmt" => {
                let ctl = crate::axisformat::Ctl::named(arg)?;
                let ins = self.v.detail_inspector()?;
                self.v.fmt_box(ins, ctl).map(mid)
            }
            "plotrow" | "axisrow" | "hiddenrow" => {
                self.v.studio.traces.details = true;
                self.v.paint();
                // The graph inspector's row of plot P in layer L, or of axis x or y.
                use crate::plotstyleview::InsHit;
                let (a, b) = arg.split_once(',')?;
                let layer: usize = a.parse().ok()?;
                let want = if kind == "hiddenrow" {
                    InsHit::Hidden(layer, b.parse().ok()?)
                } else if kind == "plotrow" {
                    InsHit::Plot(layer, b.parse().ok()?)
                } else if b == "y" {
                    InsHit::Axis(layer, crate::figure::AxisKind::Y)
                } else {
                    InsHit::Axis(layer, crate::figure::AxisKind::X)
                };
                self.v
                    .style
                    .hits
                    .borrow()
                    .iter()
                    .find(|(_, h)| *h == want)
                    .map(|(b, _)| mid(*b))
            }
            "origintoggle" => {
                self.v.studio.traces.details = true;
                self.v.paint();
                // Either half of the Origin comparison toggle: `exodus` or `origin`.
                let b = self.v.origin.toggle.get()?;
                Some(Point {
                    x: b.x + b.width * if arg == "origin" { 0.75 } else { 0.25 },
                    y: b.y + b.height / 2.0,
                })
            }
            "originbadge" => {
                // The "Origin preview" badge of the focused pane.
                let id = self.v.ws.focus;
                self.v.origin.badges.borrow().get(&id).map(|(_, b)| mid(*b))
            }
            "fitbtn" => {
                let k: usize = arg.parse().ok()?;
                self.card().and_then(|c| c.buttons.get(k).copied()).map(mid)
            }
            "param" | "lock" => {
                let k: usize = arg.parse().ok()?;
                let c = self.card()?;
                let row = c.params.get(k)?;
                Some(mid(if kind == "param" { row.value } else { row.lock }))
            }
            "fitrange" => self.card().map(|c| mid(c.range)),
            "fitformula" => self.card().and_then(|c| c.formula).map(mid),
            "weights" => {
                let k: f64 = arg.parse().ok()?;
                let w = self.card()?.weights;
                Some(Point {
                    x: w.x + w.width * (k + 0.5) / 4.0,
                    y: w.y + w.height / 2.0,
                })
            }
            "xfrom" => self.card().map(|c| mid(c.x_range[0])),
            "xto" => self.card().map(|c| mid(c.x_range[1])),
            "toggle" => {
                let k: usize = arg.parse().ok()?;
                self.card().and_then(|c| c.toggles.get(k).copied()).map(mid)
            }
            "min" | "max" | "share" => {
                let k: usize = arg.parse().ok()?;
                let c = self.card()?;
                let b = c.bounds.get(k)?;
                Some(mid(
                    b[["min", "max", "share"].iter().position(|n| *n == kind)?]
                ))
            }
            "scope" => {
                let k: usize = arg.parse().ok()?;
                self.card()?.scope?.get(k).copied().map(mid)
            }
            "text" | "legendbox" => {
                // The middle of a text of the first layer (`text:K`), or of the legend.
                let pv = self.focused()?;
                let t = pv.tab?;
                let pl = self.v.placement(pv.id, t, pv.parts.body)?;
                let which = if kind == "legendbox" {
                    crate::objects::Which::Legend
                } else {
                    crate::objects::Which::Text(arg.parse().ok()?)
                };
                let r = self.v.object_box(t, 0, which)?;
                Some(pl.to_screen(mid(r)))
            }
            "shape" | "handle" => {
                // Drawn object K of the first layer (the middle of a line, else of its top
                // edge), or handle K of the selected object.
                let pv = self.focused()?;
                let t = pv.tab?;
                let pl = self.v.placement(pv.id, t, pv.parts.body)?;
                let k: usize = arg.parse().ok()?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return None;
                };
                let p = if kind == "handle" {
                    let crate::selection::Selection::Object { layer, which, .. } = self.v.sel
                    else {
                        return None;
                    };
                    *crate::shapes::handles(g, layer, which).get(k)?
                } else {
                    let l = g.layers.first()?;
                    let s = l.shapes.get(k)?;
                    let (a, b) = crate::shapes::ends(g, l, s)?;
                    if s.kind == exodus_model::ShapeKind::Line {
                        Point {
                            x: (a.x + b.x) / 2.0,
                            y: (a.y + b.y) / 2.0,
                        }
                    } else {
                        Point {
                            x: (a.x + b.x) / 2.0,
                            y: a.y.min(b.y),
                        }
                    }
                };
                Some(pl.to_screen(p))
            }
            "page" => {
                // A place on the page of the focused graph, as fractions of it.
                let (x, y) = pair(arg)?;
                let pv = self.focused()?;
                let t = pv.tab?;
                let pl = self.v.placement(pv.id, t, pv.parts.body)?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return None;
                };
                Some(pl.to_screen(Point {
                    x: x * g.width,
                    y: y * g.height,
                }))
            }
            "obj" => {
                let b = crate::objects::Btn::named(arg)?;
                self.v.paint();
                self.v
                    .objs
                    .buttons
                    .borrow()
                    .iter()
                    .find(|(_, k)| *k == b)
                    .map(|(r, _)| mid(*r))
            }
            "legend" => {
                let k: usize = arg.parse().ok()?;
                let pv = self.focused()?;
                let t = pv.tab?;
                let pl = self.v.placement(pv.id, t, pv.parts.body)?;
                let (_, _, r) = self
                    .v
                    .graphs
                    .get(&t)?
                    .geom
                    .legend
                    .iter()
                    .find(|(_, p, _)| *p == k)
                    .copied()?;
                Some(pl.to_screen(mid(r)))
            }
            "pt" => {
                let f: f64 = arg.parse().ok()?;
                let pv = self.focused()?;
                let t = pv.tab?;
                let pl = self.v.placement(pv.id, t, pv.parts.body)?;
                let pts: Vec<_> = self
                    .v
                    .graphs
                    .get(&t)?
                    .geom
                    .points
                    .iter()
                    .filter(|p| p.layer == 0 && p.plot == 0)
                    .copied()
                    .collect();
                if pts.is_empty() {
                    return None;
                }
                let k = ((pts.len() as f64 * f) as usize).min(pts.len() - 1);
                Some(pl.to_screen(pts[k].at))
            }
            "figure" => {
                use crate::panelview::Pick;
                let want = match arg.split_once(':') {
                    Some(("columns", n)) => Pick::Columns(n.parse().ok()?),
                    Some(("gap", n)) => Pick::Gap(n.parse().ok()?),
                    Some(("width", n)) => Pick::Width(n.parse().ok()?),
                    _ => match arg {
                        "shared" => Pick::Shared,
                        "letters" => Pick::Letters,
                        "keep-text" => Pick::KeepText,
                        "create" => Pick::Create,
                        "cancel" => Pick::Cancel,
                        _ => return None,
                    },
                };
                let rs = self.v.figure_rects()?;
                rs.picks.iter().find(|p| p.0 == want).map(|p| mid(p.1))
            }
            "strip" => {
                let rs = self.v.strip_rects()?;
                match arg {
                    "second" => rs.second_y.map(mid),
                    "panels" => rs.panels.map(mid),
                    "create" => Some(mid(rs.create)),
                    "cancel" => Some(mid(rs.cancel)),
                    "preview" => Some(mid(rs.preview)),
                    "outside" => Some(Point {
                        x: rs.panel.x - 8.0,
                        y: rs.panel.y + 8.0,
                    }),
                    k => rs.chips.get(k.parse::<usize>().ok()?).copied().map(mid),
                }
            }
            "sheetbtn" => {
                let g = self.v.sheet_geom()?;
                g.buttons
                    .iter()
                    .find(|(b, _)| format!("{b:?}") == arg)
                    .map(|(_, r)| mid(*r))
            }
            "source" => {
                // A button of the first bar over a book: `source:reimport` or `source:dismiss`.
                self.v.source_bar_button(arg == "reimport")
            }
            "warning" => self.v.report_target(arg.parse().ok()?),
            "badge" => {
                let p: usize = arg.parse().ok()?;
                let views = self.v.pane_views();
                views.get(p)?.badge.map(mid)
            }
            _ => None,
        }
    }

    /// What `state` says about a grid's layout: where its body ends, whether the column fits
    /// its header, how headers align, and whether more columns wait to the right.
    fn grid_facts(
        &mut self,
        s: &mut String,
        k: usize,
        key: &crate::view::GridKey,
        sheet: usize,
        g: &crate::layout::Grid,
    ) {
        let Some(win) = self.v.window(key.book) else {
            return;
        };
        let Some(t) = crate::table::of_window(win, sheet) else {
            return;
        };
        let th = self.v.theme();
        let widest = t
            .heads
            .iter()
            .map(|h| {
                exodus_scene::TextMetrics::width(
                    &self.v.ui,
                    &crate::paint::sans(&crate::table::head_label(h), 12.0, false, th.text),
                )
            })
            .fold(0.0_f64, f64::max);
        let need = (widest + 28.0).min(crate::layout::GRID_MAX_HEAD_COL);
        let rows = g.body.height / crate::layout::GRID_ROW;
        let aligns: String = (0..t.heads.len())
            .take(40)
            .map(|c| {
                if self.v.column_is_text(key.book, win, sheet, c, t.rows) {
                    'L'
                } else {
                    'R'
                }
            })
            .collect();
        let (sx, _) = self.v.scroll.get(key).copied().unwrap_or((0.0, 0.0));
        // Columns with widths of their own are listed.
        if (0..g.cols).any(|c| g.width(c) != g.col_w) {
            let widths: Vec<String> = (0..g.cols.min(12))
                .map(|c| format!("{:.0}", g.width(c)))
                .collect();
            let _ = writeln!(s, "  pane {k} grid widths: {}", widths.join(" "));
        }
        let (mx, _) = g.max_scroll();
        let _ = writeln!(
            s,
            "  pane {k} grid layout: body {rows:.2} rows{}, column {:.0} pt {} the widest header ({:.0} pt), heads align {aligns}, columns {}",
            if g.sheet_bar.is_some() && rows.fract() == 0.0 {
                " (whole, above the tabs)"
            } else {
                ""
            },
            g.col_w,
            if g.col_w + 0.5 >= need {
                "fits"
            } else {
                "is narrower than"
            },
            need,
            if sx < mx - 0.5 {
                "continue right (scroll hint shown)"
            } else {
                "end in view"
            },
        );
        if let Some(bar) = g.sheet_bar {
            let tabs = self.v.sheet_tabs(key.book, sheet, bar).tabs;
            let inside = tabs
                .iter()
                .filter(|(_, r)| r.x >= bar.x && r.x + r.width <= bar.x + bar.width)
                .count();
            let _ = writeln!(
                s,
                "  pane {k} grid tabs: {inside} of {} inside the bar",
                tabs.len()
            );
        }
    }

    fn mouse(&mut self, pos: Point, mods: Modifiers, clicks: u32, right: bool) {
        let button = if right {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        self.handle(Event::MouseDown {
            pos,
            button,
            mods,
            clicks,
        });
        self.handle(Event::MouseUp { pos, button, mods });
    }

    fn drag(&mut self, from: Point, to: Point, mods: Modifiers, release: bool) {
        self.handle(Event::MouseDown {
            pos: from,
            button: MouseButton::Left,
            mods,
            clicks: 1,
        });
        for i in 1..=8 {
            let t = f64::from(i) / 8.0;
            self.handle(Event::MouseDrag {
                pos: Point {
                    x: from.x + (to.x - from.x) * t,
                    y: from.y + (to.y - from.y) * t,
                },
                button: MouseButton::Left,
                mods,
            });
        }
        if release {
            self.handle(Event::MouseUp {
                pos: to,
                button: MouseButton::Left,
                mods,
            });
        }
    }

    fn shot(&mut self, name: &str) -> Result<(), String> {
        let t0 = Instant::now();
        let frame = self.v.paint();
        let build = t0.elapsed().as_secs_f64() * 1e3;
        let t1 = Instant::now();
        let png = render_frame_png(&frame, 2.0).map_err(|e| format!("{name}: {e}"))?;
        let draw = t1.elapsed().as_secs_f64() * 1e3;
        let path = self.dir.join(format!("{name}.png"));
        std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
        let slow = if build > SLOW_MS { " SLOW" } else { "" };
        self.note(&format!(
            "  shot {name}: frame built {build:.1} ms, drawn {draw:.1} ms{slow}"
        ));
        Ok(())
    }

    /// Logs each folder of the tree as `folder PATH: open|collapsed[, shown]`, with `visible`
    /// when its row is in the tree now; the root is `/`.
    fn folders(&mut self) {
        let vis = self.v.visible_rows();
        let mut out = String::new();
        for (i, r) in self.v.rows.iter().enumerate() {
            if r.kind != crate::rows::Kind::Folder {
                continue;
            }
            let path = self.v.folder_names(&r.path).unwrap_or_default().join("/");
            let _ = writeln!(
                out,
                "  folder /{path}: {}{}{}",
                if self.v.collapsed.contains(&i) {
                    "collapsed"
                } else {
                    "open"
                },
                if r.path == self.v.folder {
                    ", shown"
                } else {
                    ""
                },
                if vis.contains(&i) || i == 0 {
                    ", visible"
                } else {
                    ", hidden"
                },
            );
        }
        self.log.push_str(&out);
    }

    fn state(&mut self) {
        let s = self.state_text();
        self.log.push_str(&s);
    }

    pub(crate) fn state_text(&mut self) -> String {
        // An edit may have invalidated the graph and its worksheet references.
        let views = self.v.pane_views();
        let sel = format!("{:?}", self.v.sel);
        let sel: String = sel.chars().take(300).collect();
        let mut s = format!("  sel: {sel}\n");
        let _ = writeln!(
            s,
            "  workspace: {:?}, focus {:?}, drawer {:?}",
            self.v.page_mode(),
            self.v.studio.keyboard,
            self.v.chrome().drawer
        );
        if self.v.single()
            && let Some(i) = self.v.focused_graph()
            && let Some(t) = self.v.active_trace(i)
        {
            let at = self
                .v
                .studio
                .traces
                .sample
                .map_or_else(|| "none".into(), |r| (r + 1).to_string());
            let _ = writeln!(
                s,
                "  active trace: {} (layer {}, plot {}), row {at}",
                t.label, t.key.layer, t.key.plot
            );
        }
        s += &self.v.desk_state();
        // The selected book by name and id: scripts expect `book: Book1 id 2`.
        if let crate::selection::Selection::Rows { book, .. }
        | crate::selection::Selection::Cells { book, .. } = &self.v.sel
            && let Some(r) = self.v.row_of(*book)
        {
            let name = self.v.window_name(r).unwrap_or_default();
            let _ = writeln!(s, "  book: {name} id {}", book.0);
        }
        let _ = writeln!(
            s,
            "  undo: {:?} redo: {:?}",
            self.v.history.undo_label(),
            self.v.history.redo_label()
        );
        for (what, x) in [
            ("flash", &self.v.flash),
            ("sheet_warning", &self.v.sheet_warning),
            ("lost_note", &self.v.lost_note),
            ("status_note", &self.v.status_note),
            ("fit_refusal", &self.v.fit_refusal),
        ] {
            if let Some(x) = x {
                let _ = writeln!(s, "  {what}: {x}");
            }
        }
        if let Some(g) = self.v.sheet_geom() {
            let text: Vec<&str> = g.lines.iter().map(|l| l.0.as_str()).collect();
            let b: Vec<String> = g.buttons.iter().map(|(b, _)| format!("{b:?}")).collect();
            let _ = writeln!(s, "  save sheet: {} [{}]", text.join(" "), b.join(","));
        }
        if let Some(g) = self.v.export_geom() {
            let text = &g.lines;
            let _ = writeln!(s, "  export sheet: {}", text.join(" | "));
        }
        if self.v.import_open() {
            for l in self.v.import_info().lines() {
                let _ = writeln!(s, "  {l}");
            }
        }
        for l in &self.v.import.links {
            let _ = writeln!(
                s,
                "  source: {} -> {} {} {:?}",
                l.src.path.display(),
                l.src.window.name,
                l.src.sheet,
                l.status
            );
        }
        for row in 0..self.v.rows.len() {
            if let Some(b) = self.v.source_bar_text(row) {
                let _ = writeln!(s, "  source bar: {} (re-import {})", b.text, b.can_reimport);
            }
        }
        for r in self.v.import.unsaved(&self.v.project) {
            let _ = writeln!(
                s,
                "  save refuses: {} | {} | {}",
                r.subject, r.change, r.why
            );
        }
        if let Some(f) = &self.v.set_values {
            let check = self
                .v
                .worksheet(f.book_row, f.sheet)
                .map(|ws| crate::valuesview::Check::of(ws, f.col, &f.fields[0].text));
            let _ = writeln!(
                s,
                "  set values: {:?} rows {:?}..{:?} check {:?} refusal {:?}",
                f.fields[0].text.chars().take(80).collect::<String>(),
                f.fields[1].text,
                f.fields[2].text,
                check,
                f.refusal
            );
        }
        if let Some(st) = &self.v.newgraph.strip {
            let _ = writeln!(
                s,
                "  strip: {:?} {} name {} head {} \u{b7} {} scene {}",
                st.kind,
                st.summary,
                st.graph.name,
                crate::view::shown_name(&self.v.project, st.book_id, &st.book),
                st.sheet_name,
                match &st.scene {
                    Ok(_) => "ok".to_string(),
                    Err(e) => format!("error {e}"),
                }
            );
        }
        if !self.v.newgraph.created.is_empty() {
            let _ = writeln!(s, "  made here: {:?}", self.v.newgraph.created);
        }
        for m in self.v.made_matrices() {
            if self.v.images.in_file.contains(&m.book.name) {
                continue;
            }
            let b = &m.book;
            let _ = write!(s, "  matrix made here: {} \"{}\"", b.name, b.label);
            for sheet in &b.sheets {
                let present = sheet.values.iter().filter(|v| exodus_image::present(**v));
                let _ = write!(
                    s,
                    " [{} {}x{} x {:?} y {:?} sum {}]",
                    sheet.name,
                    sheet.columns,
                    sheet.rows,
                    sheet.x,
                    sheet.y,
                    present.sum::<f64>()
                );
            }
            let _ = writeln!(s);
        }
        if self.v.save.doc.is_some() {
            let _ = writeln!(
                s,
                "  document: {} edited {} asks {}",
                self.v.file,
                self.v.edited(),
                self.v.needs_asking()
            );
        }
        if let Some(r) = &self.v.refusal {
            let _ = writeln!(s, "  refusal: {}", r.text);
        }
        if let Some(m) = &self.v.context_menu {
            let _ = writeln!(s, "  context menu: {}", m.describe());
        }
        if let Some(c) = &self.v.cell_edit {
            let _ = writeln!(s, "  cell_edit: {:?}", c.edit.text);
            if let Some(r) = &c.refusal {
                let _ = writeln!(s, "  cell_edit refusal: {r}");
            }
        }
        let center = self.v.chrome().center;
        let max = self.v.ws.max_scroll(center);
        if max > 0.0 {
            let _ = writeln!(
                s,
                "  grid scroll {:.0} of {max:.0}",
                self.v.ws.scroll.clamp(0.0, max)
            );
        }
        for (k, p) in views.iter().enumerate() {
            // A lone tab uses the window title, with the same disambiguator.
            let tabs: Vec<String> = self.v.ws.panes[&p.id]
                .tabs
                .iter()
                .map(|r| crate::view::tab_label(&self.v.project, &self.v.rows[*r]))
                .collect();
            let _ = writeln!(
                s,
                "  pane {k}{} at {:.0},{:.0} {:.0}x{:.0}: {:?}",
                if p.focused { " (focus)" } else { "" },
                p.rect.x,
                p.rect.y,
                p.rect.width,
                p.rect.height,
                tabs
            );
            // The sheet a grid shows, and its tabs when the book has several.
            if let Some((key, sheet, g)) = &p.grid {
                let names = crate::sheettabs::sheet_names(self.v.window(key.book));
                let _ = writeln!(
                    s,
                    "  pane {k} grid: sheet {} ({} of {}){}",
                    names.get(*sheet).copied().unwrap_or(""),
                    sheet + 1,
                    names.len(),
                    if g.sheet_bar.is_some() {
                        " with tabs"
                    } else {
                        ""
                    }
                );
                self.grid_facts(&mut s, k, key, *sheet, g);
                let (sx, sy) = self.v.scroll.get(key).copied().unwrap_or((0.0, 0.0));
                let (mx, my) = g.max_scroll();
                let _ = writeln!(
                    s,
                    "  pane {k} grid scrolled {:.0},{:.0} of {mx:.0},{my:.0}",
                    sx.clamp(0.0, mx),
                    sy.clamp(0.0, my)
                );
            }
            if let Some(t) = p.tab
                && let Some(pl) = self.v.placement(p.id, t, p.parts.body)
                && let Some(g) = self.v.graphs.get(&t)
            {
                let b = p.parts.body;
                let (pw, ph) = (g.width * pl.scale, g.height * pl.scale);
                let _ = writeln!(
                    s,
                    "  pane {k} page {pw:.1}x{ph:.1} at {:.1},{:.1} scale {:.4} in body {:.1},{:.1} {:.1}x{:.1} gap l{:.1} r{:.1} t{:.1} b{:.1}",
                    pl.x,
                    pl.y,
                    pl.scale,
                    b.x,
                    b.y,
                    b.width,
                    b.height,
                    pl.x - b.x,
                    b.x + b.width - pl.x - pw,
                    pl.y - b.y,
                    b.y + b.height - pl.y - ph
                );
            }
            if let Some(t) = p.tab
                && self.v.zooms.contains_key(&(p.id, t))
            {
                let _ = writeln!(s, "  pane {k} zoomed");
            }
        }
        s
    }

    /// The `fitcheck` command: every graph pane unzoomed has its page contained in the pane's
    /// drawing area (`PaneParts::body`), touching it on width or height with
    /// [`layout::PAGE_MARGIN`] to spare, centred. Checked for the rectangles drawn now and for
    /// the targets.
    fn fitcheck(&mut self) -> Result<(), String> {
        let mut bad = Vec::new();
        let mut n = 0;
        for animated in [true, false] {
            for p in self.v.pane_views_at(animated) {
                let Some(t) = p.tab else { continue };
                if self.v.zooms.contains_key(&(p.id, t)) {
                    continue;
                }
                let Some(pl) = self.v.placement(p.id, t, p.parts.body) else {
                    continue;
                };
                let Some(g) = self.v.graphs.get(&t) else {
                    continue;
                };
                let (b, m) = (p.parts.body, crate::layout::PAGE_MARGIN);
                let (pw, ph) = (g.width * pl.scale, g.height * pl.scale);
                let gaps = [
                    pl.x - b.x,
                    b.x + b.width - pl.x - pw,
                    pl.y - b.y,
                    b.y + b.height - pl.y - ph,
                ];
                let touching = (gaps[0] - m).abs() <= 1.0 && (gaps[1] - m).abs() <= 1.0
                    || (gaps[2] - m).abs() <= 1.0 && (gaps[3] - m).abs() <= 1.0;
                let inside = gaps.iter().all(|&x| x >= m - 1.0);
                let centred = (gaps[0] - gaps[1]).abs() <= 1.0 && (gaps[2] - gaps[3]).abs() <= 1.0;
                n += 1;
                let line = format!(
                    "pane {} ({}) page {pw:.1}x{ph:.1} in body {:.1}x{:.1}: gaps l{:.1} r{:.1} t{:.1} b{:.1}",
                    p.id,
                    if animated { "drawn" } else { "target" },
                    b.width,
                    b.height,
                    gaps[0],
                    gaps[1],
                    gaps[2],
                    gaps[3]
                );
                self.note(&format!("  fit {line}"));
                if !(touching && inside && centred) {
                    bad.push(line);
                }
            }
        }
        if bad.is_empty() {
            self.note(&format!("  fit ok: {n} pane views"));
            Ok(())
        } else {
            Err(format!("page not fitted: {}", bad.join("; ")))
        }
    }

    pub(crate) fn cell_text(&self, b: usize, sh: usize, r: usize, c: usize) -> String {
        let Some(Window::Workbook(wb)) = self.v.window(b) else {
            return "no workbook".into();
        };
        let Some(col) = wb.sheets.get(sh).and_then(|s| s.columns.get(c)) else {
            return "no column".into();
        };
        let v = match &col.data {
            ColumnData::Numeric(v) => v
                .get(r)
                .map(|x| format!("Number({x:e} bits {:016x})", x.to_bits())),
            ColumnData::Text(v) => v.get(r).map(|t| format!("Text({t:?})")),
            ColumnData::Mixed(v) => v.get(r).map(|x| match x {
                Cell::Number(n) => format!("Mixed Number({n:e} bits {:016x})", n.to_bits()),
                other => format!("Mixed {other:?}"),
            }),
        };
        format!(
            "{} [{:?}] row {r}: {}",
            col.name,
            col.designation,
            v.unwrap_or_else(|| "past end".into())
        )
    }

    fn line(&mut self, toks: &[String]) -> Result<(), String> {
        let cmd = toks[0].as_str();
        let rest = &toks[1..];
        match cmd {
            "size" | "resize" => {
                let w: f64 = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("size W H")?;
                let h: f64 = rest.get(1).and_then(|s| s.parse().ok()).ok_or("size W H")?;
                self.handle(Event::Resize(Size {
                    width: w,
                    height: h,
                }));
            }
            "theme" => {
                self.v.system_dark = rest.first().is_some_and(|s| s == "dark");
            }
            "motion" => {
                let on = rest.first().is_some_and(|s| s == "on");
                self.v.motion.off = !on;
                self.v.motion.fixed = on.then_some(self.clock_ms / 1000.0);
            }
            "view" => {
                let to = match rest.first().map(String::as_str) {
                    Some("desktop") => crate::desk::Arrangement::Desktop,
                    Some("grid") => crate::desk::Arrangement::Grid,
                    _ => return Err("view desktop|grid".into()),
                };
                if self.v.view != to {
                    self.v.switch_view();
                    self.v.persist_layout();
                }
            }
            "overlay" => {
                use crate::animate::Overlay as O;
                let name = rest.first().ok_or("overlay NAME mid|slide|noslide|rest")?;
                let which = match name.as_str() {
                    "export" => O::Export,
                    "import" => O::Import,
                    "save" => O::Save,
                    "strip" => O::Strip,
                    "menu" => O::Menu,
                    "warnings" => O::Warnings,
                    "results" => O::Results,
                    "flash" => O::Flash,
                    "source" => O::Source,
                    "inspector" => O::Inspector,
                    _ => return Err(format!("overlay: no overlay {name:?}")),
                };
                let want = rest.get(1).map_or("", String::as_str);
                // A frame first, so the last drawn look is the one asked about.
                self.v.paint();
                let amount = self.v.motion.overlay_amount(which);
                let look = self.v.motion.ghosts.get(&which).map(|g| g.look);
                let reduce = self.v.motion.overlays.reduce_motion();
                let (dy, scale) = match (amount, look) {
                    (Some(a), Some(l)) => crate::overlay::pose(l, a, reduce),
                    _ => (0.0, 1.0),
                };
                match amount {
                    Some(a) => self.note(&format!(
                        "  overlay {name} amount={a:.4} dy={dy:.2} scale={scale:.4}"
                    )),
                    None => self.note(&format!("  overlay {name} at rest")),
                }
                let ok = match want {
                    "mid" => amount.is_some_and(|a| a > 0.0 && a < 1.0),
                    "slide" => {
                        amount.is_some_and(|a| a > 0.0 && a < 1.0) && (dy != 0.0 || scale != 1.0)
                    }
                    "noslide" => {
                        amount.is_some_and(|a| a > 0.0 && a < 1.0) && dy == 0.0 && scale == 1.0
                    }
                    "rest" => amount.is_none(),
                    _ => return Err("overlay NAME mid|slide|noslide|rest".into()),
                };
                if !ok {
                    return Err(format!(
                        "overlay {name} {want}: amount {amount:?}, dy {dy}, scale {scale}"
                    ));
                }
            }
            "animating" => {
                let want = rest.first().is_some_and(|s| s == "yes");
                if self.v.motion.animating() != want {
                    return Err(format!("animating: it is {}", !want));
                }
            }
            choice @ ("contrast" | "opaque") => {
                let mut options = self.v.studio.display;
                let on = rest.first().is_some_and(|s| s == "on");
                if choice == "contrast" {
                    options.contrast = on
                } else {
                    options.opaque = on
                }
                self.handle(Event::DisplayOptionsChanged(options));
            }
            "reduce" => {
                let on = rest.first().is_some_and(|s| s == "on");
                self.handle(Event::ReduceMotionChanged(on));
            }
            "ctxmenu" => match &self.v.context_menu {
                Some(m) => {
                    let d = m.describe();
                    self.note(&format!("  ctxmenu: {d}"));
                }
                None => self.note("  ctxmenu: closed"),
            },
            "choose" => {
                // `choose "Plot As > Scatter"`: clicks the items of the open menu along the path.
                let path = rest.join(" ");
                let Some(m) = self.v.context_menu.clone() else {
                    return Err("choose: no context menu is open".into());
                };
                let Some(item) = m.find(&path) else {
                    return Err(format!("choose: no item {path:?} in: {}", m.describe()));
                };
                if !item.enabled {
                    return Err(format!("choose: {path:?} is off"));
                }
                let (w, h) = (self.v.size.width, self.v.size.height);
                let parts: Vec<&str> = path.split(" > ").collect();
                for (depth, part) in parts.iter().enumerate() {
                    let Some(m) = self.v.context_menu.clone() else {
                        break;
                    };
                    let at = if depth == 0 {
                        let (_, boxes) = m.rects(w, h);
                        m.items
                            .iter()
                            .zip(boxes)
                            .find_map(|(i, b)| (i.as_ref()?.title == part.trim()).then_some(b?))
                    } else {
                        m.sub_rects(w, h).and_then(|(items, _, boxes)| {
                            items
                                .iter()
                                .zip(boxes)
                                .find_map(|(i, b)| (i.as_ref()?.title == part.trim()).then_some(b?))
                        })
                    };
                    let Some(at) = at else {
                        return Err(format!("choose: {part:?} is not on screen"));
                    };
                    self.mouse(mid(at), Modifiers::default(), 1, false);
                }
                self.note(&format!("  chose {path}"));
            }
            "clip" => {
                self.clip = Some(unescape(&rest.join(" ")));
            }
            "wait" => {
                let ms: f64 = rest.first().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                self.clock_ms += ms;
                let t = self.clock_ms / 1000.0;
                self.v.input_clock = Some(t);
                if !self.v.motion.off {
                    self.v.motion.fixed = Some(t);
                    self.v.advance(t);
                }
            }
            "click" | "dclick" | "rclick" => {
                let (p, n) = self.target(rest)?;
                let m = mods_of(&rest[n..]);
                let clicks = if cmd == "dclick" { 2 } else { 1 };
                if clicks == 2 {
                    // A real double click sends a single click first.
                    self.mouse(p, m, 1, false);
                }
                self.mouse(p, m, clicks, cmd == "rclick");
            }
            "down" => {
                let (p, n) = self.target(rest)?;
                let m = mods_of(&rest[n..]);
                self.handle(Event::MouseDown {
                    pos: p,
                    button: MouseButton::Left,
                    mods: m,
                    clicks: 1,
                });
            }
            "cancelpointer" => self.handle(Event::PointerCancelled),
            "move" => {
                let (p, n) = self.target(rest)?;
                let m = mods_of(&rest[n..]);
                self.handle(Event::MouseDrag {
                    pos: p,
                    button: MouseButton::Left,
                    mods: m,
                });
            }
            "up" => {
                let (p, n) = self.target(rest)?;
                let m = mods_of(&rest[n..]);
                self.handle(Event::MouseUp {
                    pos: p,
                    button: MouseButton::Left,
                    mods: m,
                });
            }
            "hover" => {
                let (p, _) = self.target(rest)?;
                self.v.paint();
                self.handle(Event::MouseMove {
                    pos: p,
                    mods: Modifiers::default(),
                });
            }
            "noteinfo" => {
                // The focused note's wrapping at its pane's width: lines, the widest, the room.
                let pv = self.focused().ok_or("no pane")?;
                let t = pv.tab.ok_or("no window")?;
                let Some(Window::Note(n)) = self.v.window(t) else {
                    return Err("the focused window is no note".into());
                };
                let room = (pv.parts.body.width - 48.0).max(40.0);
                let th = self.v.theme();
                let ui = self.v.ui;
                let w = |s: &str| {
                    exodus_scene::TextMetrics::width(
                        &ui,
                        &crate::paint::sans(s, 13.0, false, th.text),
                    )
                };
                let lines = crate::draw::note_wrap(&n.text, room, &w);
                let widest = lines.iter().map(|l| w(l)).fold(0.0_f64, f64::max);
                let _ = writeln!(
                    self.log,
                    "  note: {} lines, widest {widest:.0} pt, {} the pane's room of {room:.0} pt",
                    lines.len(),
                    if widest <= room + 0.5 {
                        "within"
                    } else {
                        "past"
                    }
                );
                for l in &lines {
                    let _ = writeln!(self.log, "  note line: {l}");
                }
            }
            "objects" => {
                // The texts and legend of every layer of the focused graph as the window has
                // them.
                let t = self.v.ws.focused().current().ok_or("no window")?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return Err("the focused window is no graph".into());
                };
                for (li, l) in g.layers.iter().enumerate() {
                    for (i, x) in l.texts.iter().enumerate() {
                        let _ = writeln!(
                            self.log,
                            "  layer {li} text {i}: {:?} at {:.3},{:.3} size {:.0}{}{}",
                            x.text,
                            x.x,
                            x.y,
                            x.size,
                            font_note(x.font),
                            through_note(x.frame.and_then(|f| f.fill))
                        );
                    }
                    for (i, x) in l.shapes.iter().enumerate() {
                        let rgb = |c: Option<exodus_model::Rgba>| {
                            c.map_or("none".into(), |c| format!("{},{},{}", c.0, c.1, c.2))
                        };
                        let _ = writeln!(
                            self.log,
                            "  layer {li} shape {i}: {:?} {:?} {:.3},{:.3} to {:.3},{:.3} width {:.1} colour {} fill {}{}",
                            x.kind,
                            x.anchor,
                            x.from.0,
                            x.from.1,
                            x.to.0,
                            x.to.1,
                            x.width,
                            rgb(x.color),
                            rgb(x.fill),
                            through_note(if x.kind == exodus_model::ShapeKind::Line {
                                x.color
                            } else {
                                x.fill
                            })
                        );
                    }
                    let f = l.frame;
                    let _ = writeln!(
                        self.log,
                        "  layer {li} frame {:.0},{:.0} {:.0} x {:.0} on {:.0} x {:.0}",
                        f.x, f.y, f.width, f.height, g.width, g.height
                    );
                    if let Some(x) = &l.legend {
                        let _ = writeln!(
                            self.log,
                            "  layer {li} legend: {:?} at {:.3},{:.3} size {:.0}{}",
                            x.text,
                            x.x,
                            x.y,
                            x.size,
                            font_note(x.font)
                        );
                    }
                    let _ = writeln!(self.log, "  layer {li} plots: {}", l.plots.len());
                }
            }
            "objfield" => {
                // The field of the text being typed into against its pane: fails when it
                // sticks out.
                let f = self.v.obj_field().ok_or("no text field is open")?;
                let views = self.v.pane_views();
                let b = views
                    .iter()
                    .find(|v| v.focused)
                    .ok_or("no focused pane")?
                    .parts
                    .body;
                let _ = writeln!(
                    self.log,
                    "  objfield {:.0},{:.0} {:.0}x{:.0} pane {:.0},{:.0} {:.0}x{:.0}",
                    f.x, f.y, f.width, f.height, b.x, b.y, b.width, b.height
                );
                if f.x < b.x
                    || f.y < b.y
                    || f.x + f.width > b.x + b.width
                    || f.y + f.height > b.y + b.height
                {
                    return Err("the text field sticks out of its pane".into());
                }
                let _ = writeln!(self.log, "  objfield inside");
            }
            "origin" => {
                // How far Exodus draws the focused graph faithfully, and whether the pane
                // shows Origin's own picture of it.
                let t = self.v.ws.focused().current().ok_or("no window")?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return Err("the focused window is no graph".into());
                };
                let id = g.id;
                match self.v.origin.previews.get(&id) {
                    Some(pv) => {
                        let size = pv
                            .png
                            .as_deref()
                            .and_then(exodus_opj::fidelity::png_size)
                            .map_or("none".to_string(), |(w, h)| format!("{w}x{h}"));
                        let _ = writeln!(
                            self.log,
                            "  origin: {:?} | shown={} | preview={size} | {}",
                            pv.assessment.level,
                            self.v.origin_shown(id),
                            pv.assessment.reason()
                        );
                    }
                    None => {
                        let _ = writeln!(self.log, "  origin: no verdict");
                    }
                }
            }
            "graphinfo" => {
                // What the graph inspector says of the focused graph: each layer's ranges and
                // each plot's points or the reason it draws none.
                let t = self.v.ws.focused().current().ok_or("no window")?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return Err("the focused window is no graph".into());
                };
                let data = exodus_plot::ProjectData::from_project(&self.v.project);
                for (li, l) in g.layers.iter().enumerate() {
                    let _ = writeln!(
                        self.log,
                        "  layer {li} X: {} | Y: {}",
                        crate::draw::range_text(&l.x),
                        crate::draw::range_text(&l.y)
                    );
                    for pl in &l.plots {
                        let _ = writeln!(
                            self.log,
                            "  plot {}: {}",
                            pl.y.column,
                            crate::draw::plot_points(&data, pl).0
                        );
                    }
                }
            }
            "axisinfo" => {
                // Every axis of the focused graph: the format settings the section edits.
                let t = self.v.ws.focused().current().ok_or("no window")?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return Err("the focused window is no graph".into());
                };
                for (li, l) in g.layers.iter().enumerate() {
                    for (name, a) in [("x", &l.x), ("y", &l.y)] {
                        if (a.title_font, a.label_font) != (None, None) {
                            let _ = writeln!(
                                self.log,
                                "  axisfonts L{li} {name}: title{} labels{}",
                                font_note(a.title_font),
                                font_note(a.label_font)
                            );
                        }
                        let _ = writeln!(
                            self.log,
                            "  axisinfo L{li} {name}: from {} to {} notation {:?} decimals {:?} factor {:?} label size {} title size {} major {:?} minor {:?} length {} opposite {} grid major {} {} {:?} grid minor {} {} breaks {} angle {} width {} colours {:?} {:?} {:?}",
                            a.from,
                            a.to,
                            a.format.notation,
                            a.format.decimals,
                            a.factor,
                            a.label_size,
                            a.title_size,
                            a.line.major,
                            a.line.minor,
                            a.tick_length,
                            if a.opposite.shown { "shown" } else { "hidden" },
                            if a.grid_major.shown { "on" } else { "off" },
                            a.grid_major.style,
                            a.grid_major.color,
                            if a.grid_minor.shown { "on" } else { "off" },
                            a.grid_minor.style,
                            a.breaks.len(),
                            a.label_rotation,
                            (a.line_width * 1000.0).round() / 1000.0,
                            a.color,
                            a.label_color,
                            a.title_color,
                        );
                    }
                }
            }
            "plotstyle" => {
                // The style of every plot of the focused graph as the window has it, and the
                // note the style editor shows.
                let t = self.v.ws.focused().current().ok_or("no window")?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return Err("the focused window is no graph".into());
                };
                for (li, l) in g.layers.iter().enumerate() {
                    for (pi, pl) in l.plots.iter().enumerate() {
                        let s = &pl.style;
                        let line = crate::plotstyle::line_kind(s)
                            .map_or("other".to_string(), |k| k.name().to_lowercase());
                        let _ = writeln!(
                            self.log,
                            "  plotstyle L{li} P{pi} {} {:?}: colour {} width {} line {line} symbol {:?} size {} symbol colour {} hollow {} connect {:?} fill {}{}{}{}{}",
                            pl.y.column,
                            pl.kind,
                            crate::plotstyle::hex(s.color),
                            crate::plotstyleview::shown_points(s.line_width),
                            s.symbol,
                            crate::plotstyleview::shown_points(s.symbol_size),
                            s.symbol_color
                                .map_or("follows".to_string(), crate::plotstyle::hex),
                            if s.symbol_hollow { "yes" } else { "no" },
                            s.connect,
                            s.fill.map_or("none".to_string(), crate::plotstyle::hex),
                            s.symbol_edge.map_or_else(String::new, |e| format!(
                                " edge {}",
                                crate::plotstyleview::shown_points(e)
                            )),
                            s.error_bar.map_or_else(String::new, |e| format!(
                                " errors width {} cap {} colour {}",
                                crate::plotstyleview::shown_points(e.width),
                                crate::plotstyleview::shown_points(e.cap),
                                e.color.map_or("follows".to_string(), crate::plotstyle::hex)
                            )),
                            crate::transparency::parts(pl.kind, s)
                                .into_iter()
                                .map(|p| (p, crate::transparency::of(pl.kind, s, p)))
                                .filter(|&(_, t)| t > 0)
                                .map(|(p, t)| format!(" transparency {} {t}", p.name()))
                                .collect::<String>(),
                            s.labels.as_ref().map_or_else(String::new, labels_note),
                        );
                    }
                }
                if let Some(n) = &self.v.style.note {
                    let _ = writeln!(self.log, "  style note: {n}");
                }
                let _ = writeln!(
                    self.log,
                    "  plot inspector: {:?} tab, inspector {}",
                    self.v.style.tab,
                    if self.v.inspector { "shown" } else { "hidden" }
                );
            }
            "warnings" => {
                // The exact messages in file order, independent of display groups.
                for (i, e) in self.v.studio.report.entries.iter().enumerate() {
                    let _ = writeln!(
                        self.log,
                        "  {} {i}: {} -> {} | {} | offset {}",
                        if e.note { "note" } else { "warning" },
                        e.subject,
                        e.target
                            .and_then(|id| self.v.row_of(id))
                            .map_or("none".to_string(), |t| format!("row {t}")),
                        e.message,
                        e.offset.as_deref().unwrap_or("-"),
                    );
                }
            }
            "tooltip" => {
                // What the platform layer would show after the pointer rests at T.
                let (p, _) = self.target(rest)?;
                self.v.paint();
                let t = self.v.tooltip_at(p);
                let _ = writeln!(self.log, "  tooltip: {}", t.as_deref().unwrap_or("(none)"));
            }
            "dragcol" => {
                // Drags the selected column header (`head:C`) onto a pane, as a pointer does,
                // and logs what the graph under the pointer got.
                let (a, n) = self.target(rest)?;
                let (b, _) = self.target(&rest[n..])?;
                let count = |s: &Self| -> usize {
                    s.v.rows
                        .iter()
                        .enumerate()
                        .filter_map(|(i, _)| match s.v.window(i) {
                            Some(Window::Graph(g)) => {
                                Some(g.layers.iter().map(|l| l.plots.len()).sum::<usize>())
                            }
                            _ => None,
                        })
                        .sum()
                };
                let before = count(self);
                // One jump from the header to the pane, so no other header is crossed.
                let m = Modifiers::default();
                self.handle(Event::MouseDown {
                    pos: a,
                    button: MouseButton::Left,
                    mods: m,
                    clicks: 1,
                });
                self.handle(Event::MouseDrag {
                    pos: b,
                    button: MouseButton::Left,
                    mods: m,
                });
                self.handle(Event::MouseUp {
                    pos: b,
                    button: MouseButton::Left,
                    mods: m,
                });
                let after = count(self);
                let note = self.v.sheet_warning.clone().unwrap_or_default();
                let _ = writeln!(
                    self.log,
                    "  dragcol: plots {before} -> {after}{}{note}",
                    if note.is_empty() { "" } else { " | " }
                );
            }
            "hidden" => {
                // The hidden plots of every layer of the focused graph.
                let t = self.v.ws.focused().current().ok_or("no window")?;
                let Some(Window::Graph(g)) = self.v.window(t) else {
                    return Err("the focused window is no graph".into());
                };
                for li in 0..g.layers.len() {
                    let list = self.v.hidden_of(t, li);
                    let _ = writeln!(self.log, "  hidden L{li}: {} plots", list.len());
                    for (k, (at, p)) in list.iter().enumerate() {
                        let _ = writeln!(
                            self.log,
                            "  hidden L{li} K{k} at {at}: {} {:?}",
                            p.y.column, p.kind
                        );
                    }
                }
            }
            "drag" | "dragheld" => {
                let (a, n) = self.target(rest)?;
                let (b, k) = self.target(&rest[n..])?;
                let m = mods_of(&rest[n + k..]);
                self.drag(a, b, m, cmd == "drag");
            }
            "scroll" => {
                let dx: f64 = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("scroll DX DY T")?;
                let dy: f64 = rest
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or("scroll DX DY T")?;
                let (p, n) = self.target(&rest[2..])?;
                let tail = &rest[2 + n..];
                let m = mods_of(tail);
                self.handle(Event::Scroll {
                    pos: p,
                    dx,
                    dy,
                    precise: !tail.iter().any(|s| s == "lines"),
                    mods: m,
                    phase: if tail.iter().any(|s| s == "begin") {
                        crate::platform::ScrollPhase::Begin
                    } else if tail.iter().any(|s| s == "fingers") {
                        crate::platform::ScrollPhase::Fingers
                    } else if tail.iter().any(|s| s == "momentum") {
                        crate::platform::ScrollPhase::Momentum
                    } else {
                        crate::platform::ScrollPhase::None
                    },
                });
            }
            "pinch" => {
                let d: f64 = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("pinch D T")?;
                let (p, _) = self.target(&rest[1..])?;
                self.handle(Event::Magnify {
                    pos: p,
                    delta: d,
                    mods: Modifiers::default(),
                });
            }
            "key" => {
                let name = rest.first().ok_or("key NAME")?;
                let (k, text) = key_code(name).ok_or_else(|| format!("unknown key {name}"))?;
                let m = mods_of(&rest[1..]);
                let text = if m.cmd { String::new() } else { text };
                let text = if m.shift { text.to_uppercase() } else { text };
                self.handle(Event::KeyDown {
                    text,
                    key: k,
                    mods: m,
                    repeat: false,
                });
            }
            "type" => {
                let s = unescape(&rest.join(" "));
                for c in s.chars() {
                    // Return and Tab in typed text are their keys, not a digit's.
                    let (k, text) = match c {
                        '\r' | '\n' => (36, "\r".to_string()),
                        '\t' => (48, "\t".to_string()),
                        _ => (
                            key_code(&c.to_ascii_lowercase().to_string()).map_or(18, |x| x.0),
                            c.to_string(),
                        ),
                    };
                    self.handle(Event::KeyDown {
                        text,
                        key: k,
                        mods: Modifiers::default(),
                        repeat: false,
                    });
                }
            }
            "text" => {
                let s = unescape(&rest.join(" "));
                self.handle(Event::Text(s));
            }
            "menu" => {
                let name = rest.first().ok_or("menu ACTION")?;
                let a = action_of(name).ok_or_else(|| format!("unknown action {name}"))?;
                let st = self.v.menu_state(a);
                let t0 = Instant::now();
                let pasted = (a == Action::Paste).then(|| self.clip.clone()).flatten();
                let done = self.v.perform(a, pasted.as_deref());
                if let Some(c) = &done.copied {
                    self.clip = Some(c.clone());
                }
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                let copied = done.copied.as_ref().map(|c| {
                    format!(
                        " copied {} bytes: {:?}",
                        c.len(),
                        c.chars().take(120).collect::<String>()
                    )
                });
                self.note(&format!(
                    "  menu {name} ({st:?}) took {ms:.1} ms{}",
                    copied.unwrap_or_default()
                ));
            }
            "paste" | "pastefile" | "pastegen" => {
                let text = match cmd {
                    "paste" => unescape(&rest.join(" ")),
                    "pastefile" => std::fs::read_to_string(rest.first().ok_or("pastefile PATH")?)
                        .map_err(|e| e.to_string())?,
                    _ => {
                        let r: usize = rest
                            .first()
                            .and_then(|s| s.parse().ok())
                            .ok_or("pastegen R C")?;
                        let c: usize = rest
                            .get(1)
                            .and_then(|s| s.parse().ok())
                            .ok_or("pastegen R C")?;
                        let mut s = String::with_capacity(r * c * 8);
                        for i in 0..r {
                            for j in 0..c {
                                if j > 0 {
                                    s.push('\t');
                                }
                                let _ = write!(s, "{}", (i * c + j) as f64 * 0.5);
                            }
                            s.push('\n');
                        }
                        s
                    }
                };
                let st = self.v.menu_state(Action::Paste);
                let t0 = Instant::now();
                self.v.perform(Action::Paste, Some(&text));
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                self.note(&format!(
                    "  paste {} bytes ({st:?}) took {ms:.1} ms",
                    text.len()
                ));
            }
            "cat" => {
                let path = rest.first().ok_or("cat PATH")?;
                let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
                for l in text.lines().take(30) {
                    self.note(&format!("  file: {l}"));
                }
            }
            "mkfile" => {
                // `mkfile PATH ENC TEXT`: a data file for an import, ENC one of utf8, utf8bom,
                // utf16 (little endian with a BOM), utf16be, latin1 (every character below 256).
                let path = writable(rest.first().ok_or("mkfile PATH ENC TEXT")?)?;
                let enc = rest.get(1).ok_or("mkfile PATH ENC TEXT")?.as_str();
                let text = unescape(&rest[2..].join(" "));
                let bytes: Vec<u8> = match enc {
                    "utf8" => text.into_bytes(),
                    "utf8bom" => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
                    "utf16" => [0xFF, 0xFE]
                        .into_iter()
                        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
                        .collect(),
                    "utf16be" => [0xFE, 0xFF]
                        .into_iter()
                        .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
                        .collect(),
                    "latin1" => text
                        .chars()
                        .map(|c| {
                            u8::try_from(u32::from(c)).map_err(|_| format!("{c:?} is not Latin-1"))
                        })
                        .collect::<Result<_, _>>()?,
                    other => return Err(format!("unknown encoding {other}")),
                };
                std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
                self.note(&format!(
                    "  wrote {} ({} bytes)",
                    path.display(),
                    bytes.len()
                ));
            }
            "mkxlsx" => {
                // `mkxlsx PATH`: a small workbook of two sheets, with a units row, dates and a
                // formula cell.
                let path = writable(rest.first().ok_or("mkxlsx PATH")?)?;
                let first = r#"
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c></row>
<row r="2"><c r="A2" t="s"><v>3</v></c><c r="B2" t="s"><v>4</v></c></row>
<row r="3"><c r="A3" s="1"><v>45000</v></c><c r="B3"><v>1.5</v></c><c r="C3"><f>B3*2</f><v>3</v></c></row>
<row r="4"><c r="A4" s="1"><v>45001</v></c><c r="B4"><v>2.5</v></c><c r="C4"><f>B4*2</f><v>5</v></c></row>"#;
                let second = r#"<row r="1"><c r="A1"><v>7</v></c></row><row r="2"><c r="A2"><v>8</v></c></row>"#;
                let bytes = exodus_import::xlsx::build(
                    &[("Run", first), ("Extra", second)],
                    &["When", "Signal", "Double", "date", "mV"],
                );
                std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
                self.note(&format!(
                    "  wrote {} ({} bytes)",
                    path.display(),
                    bytes.len()
                ));
            }
            "import" => {
                // `import PATH...`: files chosen in File > Import... or dropped on the window.
                let paths = rest.iter().map(std::path::PathBuf::from).collect();
                self.v.handle(Event::Files(paths));
            }
            "importset" => {
                // `importset KEY VALUE`: a click on the import sheet. Keys: encoding, delimiter,
                // decimal, comments, headers (a number), role N, type C (numeric|text|date),
                // dest (book|sheet|append), multi (book|sheet), file N, sheet N.
                use crate::importview::{Chip, Dest, Multi};
                use exodus_import::{Decimal, Delimiter, Encoding};
                let key = rest.first().ok_or("importset KEY VALUE")?.as_str();
                let val = rest.get(1).map(String::as_str).unwrap_or("");
                let num = || {
                    val.parse::<usize>()
                        .map_err(|_| format!("{key} needs a number"))
                };
                let chip = match (key, val) {
                    ("encoding", "utf8") => Chip::Enc(Encoding::Utf8),
                    ("encoding", "utf16le") => Chip::Enc(Encoding::Utf16Le),
                    ("encoding", "utf16be") => Chip::Enc(Encoding::Utf16Be),
                    ("encoding", "latin1") => Chip::Enc(Encoding::Latin1),
                    ("delimiter", "comma") => Chip::Delim(Delimiter::Comma),
                    ("delimiter", "tab") => Chip::Delim(Delimiter::Tab),
                    ("delimiter", "semicolon") => Chip::Delim(Delimiter::Semicolon),
                    ("delimiter", "whitespace") => Chip::Delim(Delimiter::Whitespace),
                    ("decimal", "point") => Chip::Dec(Decimal::Point),
                    ("decimal", "comma") => Chip::Dec(Decimal::Comma),
                    ("comments", _) => Chip::Comments,
                    ("headers", "plus") => Chip::Headers(1),
                    ("headers", "minus") => Chip::Headers(-1),
                    ("role", _) => Chip::Role(num()?),
                    ("type", _) => Chip::Type(
                        crate::importview::column_index(val).ok_or("type needs a column letter")?,
                    ),
                    ("dest", "book") => Chip::Dest(Dest::NewBook),
                    ("dest", "sheet") => Chip::Dest(Dest::NewSheet),
                    ("dest", "append") => Chip::Dest(Dest::Append),
                    ("multi", "book") => Chip::Multi(Multi::BookPerFile),
                    ("multi", "sheet") => Chip::Multi(Multi::SheetPerFile),
                    ("file", _) => Chip::File(num()?),
                    ("sheet", _) => Chip::Sheet(num()?),
                    _ => return Err(format!("importset {key} {val}: not a setting")),
                };
                if !self.v.import_open() {
                    return Err("the import sheet is not open".into());
                }
                self.v.press_import(chip);
            }
            "importgo" => {
                if !self.v.import_open() {
                    return Err("the import sheet is not open".into());
                }
                self.v.press_import(crate::importview::Chip::Import);
            }
            "importcancel" => self.v.press_import(crate::importview::Chip::Cancel),
            "sourcecheck" => {
                // Looks at every remembered source file now, as the window's clock does.
                let changed = self.v.check_sources_now();
                self.note(&format!(
                    "  sourcecheck: {}",
                    if changed { "changed" } else { "same" }
                ));
            }
            "analysisinfo" => {
                self.settle_analysis();
                let t = self.v.analysis_info();
                for l in t.lines() {
                    let _ = writeln!(self.log, "  analysis: {l}");
                }
            }
            "shot" => {
                self.settle_analysis();
                let name = rest.first().ok_or("shot NAME")?.clone();
                self.shot(&name)?;
            }
            "state" => self.state(),
            "settle" => {
                self.v.curves_settle();
                self.v.paint();
            }
            "curvesinfo" => {
                self.v.paint();
                let t = self.v.curves_info();
                self.log.push_str(&t);
            }
            "describe" => {
                self.v.pane_views();
                self.note(&format!("  selection: {}", self.v.describe_workspace()));
            }
            "folders" => self.folders(),
            "searchinfo" => {
                let t = self.v.search_info();
                self.log.push_str(&t);
            }
            "fitcheck" => self.fitcheck()?,
            "expectnot" => {
                let want = unescape(&rest.join(" "));
                if self.state_text().replace('"', "").contains(&want) {
                    return Err(format!("did not expect {want:?}"));
                }
            }
            "expect" => {
                let want = unescape(&rest.join(" "));
                let now = self.state_text();
                // Tokens lose their quotes, so the comparison ignores quotes on both sides.
                // Only what the window logged counts: the echo of each script line (not
                // indented) is left out, so `expect X` after a line that names X, or after an
                // earlier `expect X`, does not pass by reading the script back.
                let logged: String = self.log[self.mark..]
                    .lines()
                    .filter(|l| l.starts_with(' '))
                    .map(|l| format!("{l}\n"))
                    .collect();
                let seen = format!("{logged}{now}").replace('"', "");
                self.mark = self.log.len();
                if !seen.contains(&want) {
                    return Err(format!("expected {want:?}"));
                }
            }
            "dupes" => {
                let mut seen = std::collections::BTreeMap::<String, usize>::new();
                for r in 0..self.v.rows.len() {
                    if let Some(w) = self.v.window(r) {
                        let n = match w {
                            Window::Workbook(b) => b.name.clone(),
                            Window::Matrix(m) => m.name.clone(),
                            Window::Graph(g) => g.name.clone(),
                            Window::Note(n) => n.name.clone(),
                        };
                        *seen.entry(n).or_default() += 1;
                    }
                }
                let d: Vec<String> = seen
                    .into_iter()
                    .filter(|(_, k)| *k > 1)
                    .map(|(n, k)| format!("{n} x{k}"))
                    .collect();
                self.note(&format!("  DUPES {}", d.join(", ")));
            }
            "catalog" => {
                let mut s = String::new();
                for (i, r) in self.v.rows.iter().enumerate().filter(|(_, r)| r.is_window) {
                    let name = self.v.row_labels(i);
                    let place = self.v.placement_of(i).map(|p| (p.state, p.z));
                    let _ = writeln!(s, "  {i} {} · {} {place:?} {:?}", name.0, name.1, r.kind);
                    if let Some(a) = self.v.graph_issue(i) {
                        let _ = writeln!(s, "    {:?}: {}", a.level, a.explanation());
                    }
                    if let Some(exodus_model::Window::Graph(g)) = self.v.window(i) {
                        for (layer, l) in g.layers.iter().enumerate() {
                            for (plot, p) in l.plots.iter().enumerate() {
                                let y = &p.y;
                                let col =
                                    self.v.ref_row(y).and_then(|b| self.v.window(b)).and_then(
                                        |b| match b {
                                            exodus_model::Window::Workbook(b) => b
                                                .sheets
                                                .iter()
                                                .find(|sh| sh.name == y.sheet)?
                                                .columns
                                                .iter()
                                                .find(|c| c.name == y.column),
                                            _ => None,
                                        },
                                    );
                                let _ = writeln!(
                                    s,
                                    "    L{layer} P{plot} {} · {} / {} · {} vs {} · offset {} · {:?}",
                                    p.name,
                                    y.book,
                                    y.sheet,
                                    y.column,
                                    p.x.as_ref().map_or("index", |x| x.column.as_str()),
                                    p.y_offset,
                                    col.map(|c| (&c.long_name, &c.comments, &c.units))
                                );
                            }
                        }
                    }
                }
                self.log.push_str(&s);
            }
            "tree" => {
                let mut s = String::new();
                for (i, r) in self.v.rows.iter().enumerate() {
                    // As the tree draws it: windows sharing a name numbered (`Book1 #2`).
                    let text = match crate::rows::window(&self.v.project, r) {
                        Some(w)
                            if crate::view::shown_name(&self.v.project, w.id(), w.name())
                                != w.name() =>
                        {
                            format!(
                                "{} ({})",
                                r.text,
                                crate::view::shown_name(&self.v.project, w.id(), w.name())
                            )
                        }
                        _ => r.text.clone(),
                    };
                    let n = crate::sheettabs::sheet_names(crate::rows::window(&self.v.project, r))
                        .len();
                    let text = if n > 1 {
                        format!("{text} [{n} sheets]")
                    } else {
                        text
                    };
                    let _ = writeln!(s, "  {i}: {}{:?} {text}", "  ".repeat(r.depth), r.kind);
                }
                self.log.push_str(&s);
            }
            "texts" => {
                // Every text of the focused graph as laid out (tick labels, titles, legend).
                let t = self
                    .focused()
                    .and_then(|p| p.tab)
                    .ok_or("no graph in focus")?;
                let scene = self
                    .v
                    .graphs
                    .get(&t)
                    .and_then(|g| g.scene.as_ref())
                    .ok_or("no scene")?;
                let texts: Vec<String> = scene
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        exodus_scene::Item::Text { runs, .. } => {
                            Some(runs.iter().map(|r| r.text.as_str()).collect::<String>())
                        }
                        _ => None,
                    })
                    .collect();
                self.note(&format!("  texts: {}", texts.join(" | ")));
            }
            "menus" => {
                let s = crate::platform::menu_outline("Exodus", Some(&mut self.v));
                self.note(&s);
            }
            "shown" => {
                // The text the grid draws for a cell (`shown R C`), dates as the grid shows them.
                let r: usize = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("shown R C")?;
                let c: usize = rest
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or("shown R C")?;
                let (b, sh) = match self.v.cells_sel() {
                    Some((b, s, _)) => (b, s),
                    None => self.focused_grid().ok_or("no grid in focus")?,
                };
                let Some(win) = self.v.window(b).cloned() else {
                    return Err("no workbook".into());
                };
                let (t, _, _, muted) = self.v.shown_cell(b, &win, sh, c, r);
                let m = if muted { " (muted)" } else { "" };
                let k = if Viewer::cell_masked(&win, sh, c, r) {
                    " (masked)"
                } else {
                    ""
                };
                self.note(&format!("  shown {r},{c}: {t}{m}{k}"));
            }
            "cell" => {
                let r: usize = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("cell R C")?;
                let c: usize = rest.get(1).and_then(|s| s.parse().ok()).ok_or("cell R C")?;
                let (b, s) = match self.v.cells_sel() {
                    Some((b, s, _)) => (b, s),
                    None => self.focused_grid().ok_or("no grid in focus")?,
                };
                let t = self.cell_text(b, s, r, c);
                self.note(&format!("  {t}"));
            }
            "col" => {
                let b: usize = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("col B S C [N]")?;
                let s: usize = rest
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or("col B S C [N]")?;
                let c: usize = rest
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .ok_or("col B S C [N]")?;
                let n: usize = rest.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
                for r in 0..n {
                    let t = self.cell_text(b, s, r, c);
                    self.note(&format!("  {t}"));
                }
            }
            // Every folder in turn: a click on its tree row and one frame, each timed; a folder
            // over `SLOW_MS` is marked SLOW, the slowest is logged last.
            "sweep" => {
                // `sweep raster` also draws each frame into a bitmap, as a window would.
                let raster = rest.first().is_some_and(|s| s == "raster");
                // `sweep raster 2` rasterizes at that backing scale, as a Retina window would.
                let scale: f64 = rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
                let mut worst = (0.0_f64, String::new());
                let mut n = 0usize;
                for i in 0..self.v.rows.len() {
                    if self.v.rows[i].is_window {
                        continue;
                    }
                    let name = self.v.rows[i].text.clone();
                    let Some(p) = self.named("treerow", &i.to_string()) else {
                        continue;
                    };
                    let t0 = Instant::now();
                    self.mouse(p, Modifiers::default(), 1, false);
                    let frame = self.v.paint();
                    if raster {
                        render_frame_png(&frame, scale).map_err(|e| format!("{name}: {e}"))?;
                    }
                    let ms = t0.elapsed().as_secs_f64() * 1e3;
                    n += 1;
                    if ms > SLOW_MS {
                        self.note(&format!("  SLOW sweep folder {i} {name}: {ms:.1} ms"));
                    }
                    if ms > worst.0 {
                        worst = (ms, name);
                    }
                }
                self.note(&format!(
                    "  sweep {n} folders, slowest {:.1} ms ({})",
                    worst.0, worst.1
                ));
            }
            // `selsheet BOOKROW K`: shows sheet K of the book at tree row BOOKROW, its cell A1
            // selected, as a click on its sheet tab does.
            "selsheet" => {
                let b: usize = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or("selsheet B K")?;
                let k: usize = rest
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or("selsheet B K")?;
                let Some(Window::Workbook(wb)) = self.v.window(b) else {
                    return Err("no workbook".into());
                };
                wb.sheets.get(k).ok_or("no sheet")?;
                self.v.show_sheet(b, k);
            }
            "paintbench" => {
                let n: usize = rest.first().and_then(|s| s.parse().ok()).unwrap_or(10);
                let mut times = Vec::with_capacity(n);
                for _ in 0..n {
                    let t0 = Instant::now();
                    self.v.paint();
                    times.push(t0.elapsed().as_secs_f64() * 1e3);
                }
                let mean = times.iter().sum::<f64>() / n.max(1) as f64;
                let max = times.iter().copied().fold(0.0, f64::max);
                self.note(&format!(
                    "  paintbench {n}: mean {mean:.2} ms, max {max:.2} ms"
                ));
            }
            "save" => {
                let path = rest.first().ok_or("save PATH")?;
                let r = self.save(path);
                self.note(&format!(
                    "  save: {}",
                    r.unwrap_or_else(|e| format!("ERROR {e}"))
                ));
            }
            "open" | "reopen" => {
                let path = match (cmd, rest.first()) {
                    // A corpus file is copied into the output folder and the copy opened: the
                    // corpus is only read.
                    ("open", Some(p)) if p.starts_with("corpus:") => {
                        // Corpus names may hold spaces.
                        let spaced = rest.join(" ");
                        let name = &spaced["corpus:".len()..];
                        let src = corpus_dir().ok_or("no corpus")?.join(name);
                        let base = Path::new(name).file_name().ok_or("corpus:NAME")?;
                        let dst = self.dir.join(base);
                        std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
                        dst.to_string_lossy().into_owned()
                    }
                    ("open", Some(p)) => p.clone(),
                    _ => self
                        .v
                        .save
                        .doc
                        .as_ref()
                        .map(|d| d.path.to_string_lossy().into_owned())
                        .ok_or("reopen: no document")?,
                };
                let path = writable(&path)?;
                let t0 = Instant::now();
                let mut v = Viewer::open_with_layout(&path.to_string_lossy())?;
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                v.preview = true;
                v.motion.off = self.v.motion.off;
                v.motion.fixed = self.v.motion.fixed;
                v.mode = self.v.mode;
                v.system_dark = self.v.system_dark;
                // A document with nothing saved about it opens in the script's view.
                if v.view != self.v.view && v.layout_path.as_ref().is_none_or(|p| !p.exists()) {
                    v.switch_view();
                }
                let size = self.v.size;
                self.v = v;
                self.file = path.to_string_lossy().into_owned();
                self.handle(Event::Resize(size));
                self.note(&format!("  {cmd} {}: {ms:.0} ms", path.display()));
            }
            "filesave" | "filesaveas" => {
                self.document_guard()?;
                let a = if cmd == "filesave" {
                    Action::Save
                } else {
                    Action::SaveAs
                };
                let st = self.v.menu_state(a);
                let t0 = Instant::now();
                self.v.perform(a, None);
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                self.note(&format!("  menu {a:?} ({st:?}) took {ms:.1} ms"));
                self.requests();
            }
            "export" => {
                // export pdf|svg|png|tiff MM [DPI] [transparent] PATH
                let usage = "export pdf|svg|png|tiff MM [DPI] [transparent] PATH";
                let transparent = rest.iter().any(|a| a == "transparent");
                let rest: Vec<String> = rest
                    .iter()
                    .filter(|a| *a != "transparent")
                    .cloned()
                    .collect();
                let format = rest
                    .first()
                    .and_then(|f| crate::figexport::FigFormat::parse(f))
                    .ok_or(usage)?;
                let width_mm: f64 = rest.get(1).and_then(|w| w.parse().ok()).ok_or(usage)?;
                let (dpi, path) = match rest.len() {
                    3 => (300, &rest[2]),
                    4 => (rest[2].parse().map_err(|_| usage)?, &rest[3]),
                    _ => return Err(usage.into()),
                };
                let target = writable(path)?;
                let spec = crate::figexport::Spec {
                    format,
                    width_mm,
                    dpi,
                    transparent,
                };
                let t0 = Instant::now();
                let note = self.v.export_focused(&spec, &target)?;
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                let bytes = std::fs::metadata(&target).map_or(0, |m| m.len());
                self.note(&format!("  export: {note}; {bytes} bytes, {ms:.0} ms"));
            }
            "panel" => {
                let chosen = match rest.first().map(String::as_str) {
                    None | Some("cancel") => None,
                    Some(p) => Some(writable(p)?),
                };
                let open: Vec<std::path::PathBuf> =
                    rest.iter().skip(1).map(std::path::PathBuf::from).collect();
                self.v.panel_done(chosen, &open);
                self.requests();
            }
            "close" => {
                let ok = self.v.request_close();
                self.note(&format!("  close: {}", if ok { "closes" } else { "asks" }));
                self.requests();
            }
            "button" if self.v.export_open() => {
                let name = rest.join(" ");
                let g = self.v.export_geom().ok_or("no export sheet")?;
                let (_, r) = g
                    .buttons
                    .iter()
                    .find(|(b, _)| format!("{b:?}") == name)
                    .copied()
                    .ok_or_else(|| format!("no button {name}"))?;
                self.mouse(mid(r), Modifiers::default(), 1, false);
                self.requests();
            }
            "button" => {
                let name = rest.join(" ");
                let g = self.v.sheet_geom().ok_or("no sheet open")?;
                let (_, r) = g
                    .buttons
                    .iter()
                    .find(|(b, _)| format!("{b:?}") == name)
                    .copied()
                    .ok_or_else(|| format!("no button {name}"))?;
                self.mouse(mid(r), Modifiers::default(), 1, false);
                self.requests();
            }
            "requests" => self.requests(),
            // A crash journal in DIR, as the application keeps one; `crash` then ends the
            // process as a crash would (nothing is flushed or closed).
            "recovery" => {
                let dir = rest.first().ok_or("recovery DIR")?;
                self.v.attach_recovery(std::path::PathBuf::from(dir));
            }
            // The log so far is printed: a killed process writes no log file.
            "crash" => {
                eprint!("{}", self.log);
                crash()
            }
            "disk" => {
                let what = rest
                    .first()
                    .ok_or("disk append|readonly|writable|remove [PATH]")?;
                let p = match rest.get(1) {
                    Some(other) => writable(other)?,
                    None => {
                        let d = self
                            .v
                            .save
                            .doc
                            .as_ref()
                            .map(|d| d.path.clone())
                            .ok_or("no document")?;
                        writable(&d.to_string_lossy())?
                    }
                };
                let r = match what.as_str() {
                    "append" => std::fs::OpenOptions::new()
                        .append(true)
                        .open(&p)
                        .and_then(|mut f| std::io::Write::write_all(&mut f, b"x")),
                    "readonly" | "writable" => std::fs::metadata(&p).and_then(|m| {
                        let mut perm = m.permissions();
                        perm.set_readonly(what == "readonly");
                        std::fs::set_permissions(&p, perm)
                    }),
                    "remove" => std::fs::remove_file(&p),
                    _ => return Err(format!("disk {what}?")),
                };
                r.map_err(|e| format!("{}: {e}", p.display()))?;
                self.note(&format!("  disk {what} {}", p.display()));
            }
            "verify" => {
                let p = match rest.first() {
                    Some(p) => std::path::PathBuf::from(p),
                    None => self
                        .v
                        .save
                        .doc
                        .as_ref()
                        .map(|d| d.path.clone())
                        .ok_or("no document")?,
                };
                let r = self.verify(&p)?;
                self.note(&r);
            }
            _ => return Err(format!("unknown command {cmd}")),
        }
        Ok(())
    }

    /// Reads `p` with our reader and compares every worksheet cell, name, designation and
    /// label with what the window holds.
    fn verify(&self, p: &Path) -> Result<String, String> {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let dec = exodus_opj::read_project(&bytes).map_err(|e| e.to_string())?;
        // By the ids the file gives: a workbook made here lies elsewhere in the window's tree.
        let aligned = crate::savegraph::align(&self.v.project, &dec.project);
        let mut ours = Vec::new();
        collect_books(&aligned.as_ref().unwrap_or(&self.v.project).root, &mut ours);
        let mut theirs = Vec::new();
        collect_books(&dec.project.root, &mut theirs);
        ours.sort_by_key(|b| b.id);
        theirs.sort_by_key(|b| b.id);
        let mut diffs = Vec::new();
        let mut cells = 0usize;
        if ours.len() != theirs.len() {
            diffs.push(format!("{} books, file {}", ours.len(), theirs.len()));
        }
        for (wb, fb) in ours.iter().zip(&theirs) {
            if wb.sheets.len() != fb.sheets.len() {
                diffs.push(format!(
                    "{} has {} sheets, file {}",
                    wb.name,
                    wb.sheets.len(),
                    fb.sheets.len()
                ));
            }
            for (sh, fs) in wb.sheets.iter().zip(&fb.sheets) {
                if sh.columns.len() != fs.columns.len() {
                    diffs.push(format!(
                        "{}!{} has {} columns, file {}",
                        wb.name,
                        sh.name,
                        sh.columns.len(),
                        fs.columns.len()
                    ));
                }
                for (c, x) in sh.columns.iter().zip(&fs.columns) {
                    cells += match &c.data {
                        ColumnData::Numeric(v) => v.len(),
                        ColumnData::Text(v) => v.len(),
                        ColumnData::Mixed(v) => v.len(),
                    };
                    if c.name != x.name {
                        diffs.push(format!("{}!{} named {} in file", wb.name, c.name, x.name));
                    }
                    if !same_data(&c.data, &x.data) {
                        diffs.push(format!(
                            "{}!{}: {}",
                            wb.name,
                            c.name,
                            first_diff(&c.data, &x.data)
                        ));
                    }
                    if c.mask != x.mask {
                        diffs.push(format!(
                            "{}!{} mask: window {:?}, file {:?}",
                            wb.name,
                            c.name,
                            c.mask.rows(),
                            x.mask.rows()
                        ));
                    }
                    if (c.designation, &c.long_name, &c.units, &c.comments)
                        != (x.designation, &x.long_name, &x.units, &x.comments)
                    {
                        diffs.push(format!(
                            "{}!{} labels: window {:?} {:?} {:?} {:?}, file {:?} {:?} {:?} {:?}",
                            wb.name,
                            c.name,
                            c.designation,
                            c.long_name,
                            c.units,
                            c.comments,
                            x.designation,
                            x.long_name,
                            x.units,
                            x.comments
                        ));
                    }
                }
            }
        }
        let shown: Vec<String> = diffs.iter().take(12).cloned().collect();
        Ok(format!(
            "  verify {}: {} cells, {} differences [{}]",
            p.display(),
            cells,
            diffs.len(),
            shown.join("; ")
        ))
    }

    /// Logs and drops what the window asked of the platform.
    fn requests(&mut self) {
        let r = std::mem::take(&mut self.v.save.requests);
        if r.is_empty() {
            self.note("  requests: none");
        } else {
            self.note(&format!("  requests: {r:?}"));
        }
    }

    /// Save and Save As only write a document opened with `open` (a scratch copy).
    fn document_guard(&self) -> Result<(), String> {
        let p = self
            .v
            .save
            .doc
            .as_ref()
            .ok_or("no document: use open PATH")?;
        writable(&p.path.to_string_lossy()).map(|_| ())
    }

    /// Writes the worksheet edits of the window into a copy of the file at `path` through
    /// `ProjectEdit`, then reads it back and compares every worksheet column with the window.
    fn save(&mut self, path: &str) -> Result<String, String> {
        let target = Path::new(path);
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = parent
            .canonicalize()
            .map_err(|e| format!("{}: {e}", parent.display()))?;
        if let Some(home) = std::env::var_os("HOME")
            && parent.starts_with(Path::new(&home).join("Downloads"))
        {
            return Err("refusing to write under ~/Downloads".into());
        }
        if path.contains("/Downloads/") {
            return Err("refusing to write under Downloads".into());
        }
        if Path::new(&self.file).canonicalize().ok()
            == Some(parent.join(target.file_name().unwrap_or_default()))
        {
            return Err("refusing to write over the file opened".into());
        }
        let bytes = std::fs::read(&self.file).map_err(|e| e.to_string())?;
        let mut edit = exodus_opj::ProjectEdit::open(bytes).map_err(|e| e.to_string())?;
        let before = edit.project().clone();
        let mut log = Vec::new();
        let mut refused = Vec::new();
        let mut books = Vec::new();
        collect_books(&self.v.project.root, &mut books);
        let mut old_books = Vec::new();
        collect_books(&before.root, &mut old_books);
        // Books pair by position: names are not unique in every file.
        for (wb, old) in books.iter().zip(&old_books) {
            for (si, sh) in wb.sheets.iter().enumerate() {
                let Some(osh) = old.sheets.get(si) else {
                    continue;
                };
                for oc in &osh.columns {
                    if !sh.columns.iter().any(|c| c.name == oc.name) {
                        let r = ColumnRef {
                            book_id: wb.id,
                            book: wb.name.clone(),
                            sheet: sh.name.clone(),
                            column: oc.name.clone(),
                        };
                        match edit.delete_column(&r) {
                            Ok(()) => log.push(format!("deleted {}", oc.name)),
                            Err(e) => refused.push(format!("delete {}: {e}", oc.name)),
                        }
                    }
                }
                for c in &sh.columns {
                    let r = ColumnRef {
                        book_id: wb.id,
                        book: wb.name.clone(),
                        sheet: sh.name.clone(),
                        column: c.name.clone(),
                    };
                    let Some(oc) = osh.columns.iter().find(|o| o.name == c.name) else {
                        match edit.add_column(wb.id, &sh.name, &c.name, c.designation, &c.data) {
                            Ok(_) => log.push(format!("added {}", c.name)),
                            Err(e) => refused.push(format!("add {}: {e}", c.name)),
                        }
                        continue;
                    };
                    if oc.data != c.data {
                        match edit.set_values(&r, &c.data) {
                            Ok(()) => log.push(format!("values {}", c.name)),
                            Err(e) => refused.push(format!("values {}: {e}", c.name)),
                        }
                    }
                    if oc.designation != c.designation {
                        match edit.set_designation(&r, c.designation) {
                            Ok(()) => log.push(format!("designation {}", c.name)),
                            Err(e) => refused.push(format!("designation {}: {e}", c.name)),
                        }
                    }
                    if (&oc.long_name, &oc.units, &oc.comments)
                        != (&c.long_name, &c.units, &c.comments)
                    {
                        match edit.set_label(
                            &r,
                            Some(&c.long_name),
                            Some(&c.units),
                            Some(&c.comments),
                        ) {
                            Ok(()) => log.push(format!("label {}", c.name)),
                            Err(e) => refused.push(format!("label {}: {e}", c.name)),
                        }
                    }
                }
            }
        }
        let t0 = Instant::now();
        edit.save(Path::new(path))
            .map_err(|e| format!("save refused: {e}"))?;
        let save_ms = t0.elapsed().as_secs_f64() * 1e3;
        let back = std::fs::read(path).map_err(|e| e.to_string())?;
        let dec = exodus_opj::read_project(&back).map_err(|e| e.to_string())?;
        let mut back_books = Vec::new();
        collect_books(&dec.project.root, &mut back_books);
        let mut diffs = Vec::new();
        for (wb, bb) in books.iter().zip(&back_books) {
            for (sh, bs) in wb.sheets.iter().zip(&bb.sheets) {
                for c in &sh.columns {
                    match bs.columns.iter().find(|x| x.name == c.name) {
                        None => diffs.push(format!("{}!{} missing", wb.name, c.name)),
                        Some(x) if !same_data(&x.data, &c.data) => {
                            diffs.push(format!(
                                "{}!{} data differs: {}",
                                wb.name,
                                c.name,
                                first_diff(&c.data, &x.data)
                            ));
                        }
                        Some(x) if x.designation != c.designation => {
                            diffs.push(format!("{}!{} designation differs", wb.name, c.name));
                        }
                        Some(x) if x.long_name != c.long_name || x.units != c.units => {
                            diffs.push(format!("{}!{} label differs", wb.name, c.name));
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(format!(
            "wrote {path} in {save_ms:.0} ms; applied [{}]; refused [{}]; read back differs [{}]",
            log.join(", "),
            refused.join(" | "),
            diffs.join(", ")
        ))
    }
}

/// `path` made absolute (through its folder when it does not exist yet); refused under
/// ~/Downloads and when it names the private project.
fn writable(path: &str) -> Result<std::path::PathBuf, String> {
    let p = Path::new(path);
    let full = match p.canonicalize() {
        Ok(c) => c,
        Err(_) => {
            let parent = p
                .parent()
                .filter(|x| !x.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent
                .canonicalize()
                .map_err(|e| format!("{}: {e}", parent.display()))?
                .join(p.file_name().ok_or("no file name")?)
        }
    };
    if let Some(home) = std::env::var_os("HOME") {
        let dl = Path::new(&home).join("Downloads");
        let dl = dl.canonicalize().unwrap_or(dl);
        if full.starts_with(&dl) {
            return Err("refusing a path under ~/Downloads".into());
        }
    }
    if let Ok(private) = std::env::var("EXODUS_PRIVATE_OPJU")
        && !private.is_empty()
        && full.file_name() == Path::new(&private).file_name()
    {
        return Err("refusing the private project".into());
    }
    Ok(full)
}

/// Bit-for-bit equality of column data (NaN and -0.0 included).
fn same_data(a: &ColumnData, b: &ColumnData) -> bool {
    match (a, b) {
        (ColumnData::Numeric(x), ColumnData::Numeric(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())
        }
        _ => a == b,
    }
}

/// Where two columns first differ, for the log.
fn first_diff(a: &ColumnData, b: &ColumnData) -> String {
    fn cells(d: &ColumnData) -> Vec<String> {
        match d {
            ColumnData::Numeric(v) => v.iter().map(|x| format!("N({x:e})")).collect(),
            ColumnData::Text(v) => v.iter().map(|t| format!("T({t:?})")).collect(),
            ColumnData::Mixed(v) => v.iter().map(|c| format!("M({c:?})")).collect(),
        }
    }
    let (x, y) = (cells(a), cells(b));
    let kind = |d: &ColumnData| match d {
        ColumnData::Numeric(_) => "Numeric",
        ColumnData::Text(_) => "Text",
        ColumnData::Mixed(_) => "Mixed",
    };
    for i in 0..x.len().max(y.len()) {
        if x.get(i) != y.get(i) {
            return format!(
                "window {} len {} vs file {} len {}; row {i}: {:?} vs {:?}",
                kind(a),
                x.len(),
                kind(b),
                y.len(),
                x.get(i),
                y.get(i)
            );
        }
    }
    format!("{} vs {} (same cells)", kind(a), kind(b))
}

fn collect_books<'a>(f: &'a exodus_model::Folder, out: &mut Vec<&'a exodus_model::Workbook>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            out.push(b);
        }
    }
    for s in &f.folders {
        collect_books(s, out);
    }
}

/// Runs `script` on `file` with output in `dir`; the number of lines that failed.
/// The corpus of real Origin files: `EXODUS_CORPUS`, else `~/Downloads/opju-corpus`. Only
/// ever read.
fn corpus_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("EXODUS_CORPUS")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| std::path::PathBuf::from(h).join("Downloads/opju-corpus"))
        })
}

fn run_script(file: &str, script: &str, dir: &Path) -> Result<usize, String> {
    if let Ok(private) = std::env::var("EXODUS_PRIVATE_OPJU")
        && !private.is_empty()
        && Path::new(file).file_name() == Path::new(&private).file_name()
    {
        return Err("refusing to open the private project".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
    let t0 = Instant::now();
    let mut v = match file.strip_prefix("synth:") {
        Some(spec) => {
            let p = synth(spec).ok_or("synth:ROWSxCOLS")?;
            Viewer::from_project(p, "synth.opj")
        }
        None if file == "example:" => Viewer::example(
            "Urbach.opju",
            include_bytes!("../../../web/example.opju").to_vec(),
        )?,
        None => Viewer::load(file)?,
    };
    let open_ms = t0.elapsed().as_secs_f64() * 1e3;
    v.preview = true;
    v.motion.off = true;
    v.mode = crate::theme::Mode::System;
    let mut run = Run {
        v,
        dir: dir.to_path_buf(),
        log: String::new(),
        file: file.to_string(),
        clock_ms: 0.0,
        mark: 0,
        clip: None,
    };
    run.v.input_clock = Some(0.0);
    run.note(&format!(
        "open {file}: {open_ms:.0} ms (read {:.0} ms)",
        run.v.read_ms
    ));
    run.handle(Event::Resize(Size {
        width: 1440.0,
        height: 900.0,
    }));
    let t1 = Instant::now();
    run.v.paint();
    let first = t1.elapsed().as_secs_f64() * 1e3;
    run.note(&format!("first frame built in {first:.1} ms"));
    // `$DIR` is the output folder (for the files a script saves).
    let text = text.replace("$DIR", &dir.to_string_lossy());
    let lines: Vec<Vec<String>> = text.lines().map(strip_comment).map(tokens).collect();
    let mut errors = 0;
    exec(&mut run, &lines, &mut errors);
    let log_path = dir.join("log.txt");
    std::fs::write(&log_path, &run.log).map_err(|e| e.to_string())?;
    eprint!("{}", run.log);
    if errors > 0 {
        eprintln!("{errors} script lines failed");
    }
    Ok(errors)
}

fn exec(run: &mut Run, lines: &[Vec<String>], errors: &mut usize) {
    let mut i = 0;
    while i < lines.len() {
        let toks = &lines[i];
        i += 1;
        if toks.is_empty() {
            continue;
        }
        if toks[0] == "repeat" {
            let n: usize = toks.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
            let start = i;
            let mut depth = 1;
            while i < lines.len() {
                match lines[i].first().map(String::as_str) {
                    Some("repeat") => depth += 1,
                    Some("end") => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let body = &lines[start..i.min(lines.len())];
            i += 1;
            let t0 = Instant::now();
            for _ in 0..n {
                exec(run, body, errors);
            }
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            run.note(&format!("repeat {n}: {ms:.1} ms total"));
            continue;
        }
        let t0 = Instant::now();
        let r = run.line(toks);
        run.wait_step(t0);
        run.v.recovery_flush();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        let shown = toks.join(" ");
        let shown: String = shown.chars().take(100).collect();
        match r {
            Ok(()) => run.note(&format!("{shown}  [{ms:.1} ms]")),
            Err(e) => {
                *errors += 1;
                run.note(&format!("{shown}  ERROR {e}"));
            }
        }
    }
}

/// Ends the process at once: SIGKILL where there is `kill`.
fn crash() -> ! {
    #[cfg(unix)]
    let _ = std::process::Command::new("kill")
        .args(["-9", &std::process::id().to_string()])
        .status();
    std::process::abort();
}

pub fn run(file: &str, script: &str, dir: &str) -> i32 {
    match run_script(file, script, Path::new(dir)) {
        Ok(0) => 0,
        Ok(_) => 1,
        Err(e) => {
            eprintln!("exodus: {e}");
            1
        }
    }
}

/// ` labels FROM AT SIZE ...` for a plot with point labels.
fn labels_note(l: &exodus_model::PointLabels) -> String {
    use exodus_model::LabelFrom;
    let from = match &l.from {
        LabelFrom::Y => "Y",
        LabelFrom::X => "X",
        LabelFrom::Row => "Row",
        LabelFrom::Column(c) => &c.column,
    };
    let mut s = format!(" labels {from} {:?} {}", l.at, l.size);
    if let Some(d) = l.decimals {
        s += &format!(" places {d}");
    }
    if let Some(c) = l.color {
        s += &format!(" colour {}", crate::plotstyle::hex(c));
    }
    if l.avoid_overlap {
        s += " apart";
    }
    if !l.rows.is_empty() {
        s += &format!(" rows {:?}", l.rows);
    }
    s
}

/// ` transparency N` for a see-through colour.
fn through_note(c: Option<exodus_model::Rgba>) -> String {
    c.map(exodus_model::Rgba::transparency)
        .filter(|&t| t > 0)
        .map_or(String::new(), |t| format!(" transparency {t}"))
}

/// ` font <name>` for a text the file sets in a font by name; nothing for the default font.
fn font_note(font: Option<exodus_model::Font>) -> String {
    font.map_or_else(String::new, |f| format!(" font {f:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The project a regression script names on its first line: `# file: example:`, `# file: synth:RxC` or
    /// `# file: corpus:NAME` (read only, from `EXODUS_CORPUS` or `~/Downloads/opju-corpus`).
    /// `None` when it is a corpus file that is not there.
    fn source(script: &str) -> Option<String> {
        let first = script.lines().next().unwrap_or("");
        let spec = first
            .strip_prefix("# file:")
            .map(str::trim)
            .expect("a regression script starts with `# file: ...`");
        if spec == "example:" || spec.starts_with("synth:") {
            return Some(spec.to_string());
        }
        let name = spec.strip_prefix("corpus:").expect("synth: or corpus:");
        let path = corpus_dir()?.join(name);
        path.exists().then(|| path.to_string_lossy().into_owned())
    }

    /// Every script in `tests/scripts` replays without a failed line: each `expect` holds.
    #[test]
    fn regression_scripts_replay_as_expected() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripts");
        let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("tests/scripts")
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "txt"))
            .collect();
        scripts.sort();
        assert!(!scripts.is_empty());
        let out = std::env::temp_dir().join(format!("exodus-scripts-{}", std::process::id()));
        let mut failed = Vec::new();
        for path in &scripts {
            let text = std::fs::read_to_string(path).unwrap();
            let Some(file) = source(&text) else {
                assert!(
                    std::env::var_os("EXODUS_REQUIRE_CORPUS").is_none(),
                    "corpus file of {} absent",
                    path.display()
                );
                eprintln!("corpus absent: skipping {}", path.display());
                continue;
            };
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            match run_script(&file, &path.to_string_lossy(), &out.join(&name)) {
                Ok(0) => {}
                Ok(n) => failed.push(format!(
                    "{name}: {n} lines failed, see {}",
                    out.join(&name).join("log.txt").display()
                )),
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        if failed.is_empty() {
            let _ = std::fs::remove_dir_all(&out);
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
