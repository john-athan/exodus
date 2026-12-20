//! Project search in the sidebar: the field at its top (Cmd-F, or the magnifier), the tree
//! filtered to what matches, a count on each window whose content matches, and under the tree
//! a list of the matches grouped by window. The index and the query are in `search.rs`.
//!
//! Search opens the field and gives it the keyboard; typing filters at once; Up and Down move
//! through the list, Return (or a click) shows the match: the window through the tree's own
//! path (`open_row`, so another folder comes on screen), then the cell, column, text, axis,
//! plot or note line is selected and scrolled into view. Esc clears and closes it.
//!
//! The index is built when the field opens and again when the project changed and the field
//! is used (the history's revision, the data revision and the tree's size tell). While the
//! field is not in use an edit only marks it stale, so editing a large sheet never pays for a
//! rebuild per cell.

use crate::animate::Overlay;
use crate::gridsel::GridSel;
use crate::layout::{self, Chrome};
use crate::overlay::Look;
use crate::paint::{self, Painter, sans, with_alpha};
use crate::search::{At, Hit, Index, MAX_HITS, Query, Results};
use crate::selection::Selection;
use crate::textedit::{self, Outcome, TextEdit};
use crate::view::{Viewer, shown_name};
use exodus_model::host::Instant;
use exodus_scene::{HAlign, Point, Rect, TextRun};

const KEY_F: u16 = 3;
const KEY_DOWN: u16 = 125;
const KEY_UP: u16 = 126;
const KEY_PAGE_UP: u16 = 116;
const KEY_PAGE_DOWN: u16 = 121;

/// The results panel's title line, a group's header and a hit's row.
const PANEL_HEAD: f64 = 28.0;
const GROUP_H: f64 = 26.0;
const HIT_H: f64 = 24.0;
/// The tag column of a hit ("B[12]", "NOTE").
const TAG_W: f64 = 50.0;
const PAD: f64 = 10.0;

pub const PLACEHOLDER: &str = "Search";
pub const BUTTON_TIP: &str = concat!("Search the project (", crate::platform::shortcut!("F"), ")");

type Rev = (usize, usize, u64, u64, usize);

/// One line of the results panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// The window (or folder) a run of hits belongs to.
    Group(usize),
    Hit(usize),
}

impl Line {
    fn height(self) -> f64 {
        match self {
            Line::Group(_) => GROUP_H,
            Line::Hit(_) => HIT_H,
        }
    }
}

/// A note line to bring into view and mark: found among the note's wrapped lines when drawn.
#[derive(Clone, Debug)]
pub struct NoteFocus {
    pub row: usize,
    /// The start of the logical line, folded, and the first word of the query.
    pub start: String,
    pub word: String,
    /// The pane still has to scroll to it.
    pub pending: bool,
}

pub struct SearchUi {
    pub open: bool,
    /// The field has the keyboard.
    pub focused: bool,
    pub edit: TextEdit,
    index: Option<Index>,
    /// What the index was built from.
    built: Rev,
    /// The project changed since: the index is rebuilt when the field is next used.
    stale: bool,
    /// The text the results answer.
    query: String,
    pub results: Option<Results>,
    /// The highlighted hit.
    pub selected: usize,
    pub scroll: f64,
    lines: Vec<Line>,
    pub note: Option<NoteFocus>,
    pub build_ms: f64,
    pub query_ms: f64,
}

impl Default for SearchUi {
    fn default() -> SearchUi {
        SearchUi {
            open: false,
            focused: false,
            edit: TextEdit::new(""),
            index: None,
            built: (0, 0, 0, 0, 0),
            stale: false,
            query: String::new(),
            results: None,
            selected: 0,
            scroll: 0.0,
            lines: Vec::new(),
            note: None,
            build_ms: 0.0,
            query_ms: 0.0,
        }
    }
}

impl SearchUi {
    fn panel_content_h(&self) -> f64 {
        PANEL_HEAD + self.lines.iter().map(|l| l.height()).sum::<f64>() + 6.0
    }
}

/// The text field and the magnifier button inside the header strip.
pub(crate) fn header_parts(s: Rect) -> (Rect, Rect) {
    let h = 32.0;
    let y = s.y + (s.height - h) / 2.0;
    let button = Rect {
        x: s.x + s.width - PAD - h,
        y,
        width: h,
        height: h,
    };
    let field = Rect {
        x: s.x + PAD,
        y,
        width: (button.x - 4.0 - (s.x + PAD)).max(0.0),
        height: h,
    };
    (field, button)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// "B[12]" of a hit on a cell, else its kind's tag.
fn tag(h: &Hit) -> String {
    match h.at {
        At::Cell { .. } => h
            .what
            .strip_prefix("Cell ")
            .and_then(|r| r.split(" of ").next())
            .unwrap_or("CELL")
            .to_string(),
        a => a.tag().to_string(),
    }
}

impl Viewer {
    // -- state --------------------------------------------------------------------------------

    fn search_rev(&self) -> Rev {
        let (a, b, c) = self.history.revision();
        (a, b, c, self.data_rev, self.rows.len())
    }

    /// Whether the tree is filtered by a query now.
    pub fn search_filtering(&self) -> bool {
        self.search.open && self.search.results.is_some()
    }

    /// The rows the tree shows while there is a query.
    pub fn search_keep(&self) -> Option<&[bool]> {
        self.search
            .results
            .as_ref()
            .filter(|_| self.search.open)
            .map(|r| r.keep.as_slice())
    }

    /// Builds the index when there is none or the project changed and the field is in use.
    fn search_index(&mut self, force: bool) {
        let rev = self.search_rev();
        if self.search.index.is_some() && self.search.built == rev {
            self.search.stale = false;
            return;
        }
        let rows_changed = self.search.built.4 != rev.4;
        if self.search.index.is_some() && !force && !rows_changed {
            self.search.stale = true;
            return;
        }
        let t0 = Instant::now();
        let ix = Index::build(&self.project, &self.rows, &self.date_cols);
        self.search.build_ms = t0.elapsed().as_secs_f64() * 1e3;
        self.search.index = Some(ix);
        self.search.built = rev;
        self.search.stale = false;
        // The answers were of the old index.
        self.search.query.clear();
    }

    /// Brings the results up to date with the field's text. Called after every event.
    pub fn search_sync(&mut self) {
        if !self.search.open {
            return;
        }
        let text = self.search.edit.text.clone();
        let force = self.search.focused;
        self.search_index(force);
        if text == self.search.query && (self.search.results.is_some() || text.trim().is_empty()) {
            return;
        }
        let q = Query::new(&text);
        self.search.query = text;
        self.search.scroll = 0.0;
        self.search.selected = 0;
        if q.is_empty() {
            self.search.results = None;
            self.search.lines.clear();
            return;
        }
        let t0 = Instant::now();
        let res = match &self.search.index {
            Some(ix) => ix.search(&self.project, &self.rows, &q),
            None => Results::default(),
        };
        self.search.query_ms = t0.elapsed().as_secs_f64() * 1e3;
        let mut lines = Vec::new();
        let mut last = usize::MAX;
        for (i, h) in res.hits.iter().enumerate() {
            if h.row != last {
                lines.push(Line::Group(h.row));
                last = h.row;
            }
            lines.push(Line::Hit(i));
        }
        self.search.lines = lines;
        self.search.results = Some(res);
    }

    /// Opens the field and gives it the keyboard; open already, selects its text (Cmd-F).
    pub fn search_open(&mut self) {
        self.show_project();
        // What was typed into a sheet field goes where it belongs first.
        if self.cell_edit.is_some() {
            self.commit_or_drop();
        }
        if !self.search.open {
            self.search = SearchUi {
                index: self.search.index.take(),
                built: self.search.built,
                ..SearchUi::default()
            };
            self.search.open = true;
        } else {
            let t = self.search.edit.text.clone();
            self.search.edit = TextEdit::new(&t);
        }
        self.search.focused = true;
        self.search_index(true);
        self.search_sync();
    }

    /// Clears the query and closes the field; the tree is whole again.
    pub fn search_close(&mut self) {
        let index = self.search.index.take();
        let built = self.search.built;
        self.search = SearchUi {
            index,
            built,
            ..SearchUi::default()
        };
    }

    /// The field's box, for the caret and the input methods.
    pub fn search_field_box(&self) -> Rect {
        header_parts(self.chrome().search).0
    }

    /// The chrome with the results panel carved out under the tree.
    pub fn search_chrome(&self, mut c: Chrome) -> Chrome {
        if !self.search.open || self.search.results.is_none() {
            return c;
        }
        let body = c.tree;
        let want = self.search.panel_content_h();
        let h = want
            .min((body.height * 0.58).floor())
            .max(PANEL_HEAD + 30.0)
            .min(body.height * 0.8);
        c.tree.height = (body.height - h).max(0.0);
        c.results = Some(rect(body.x, body.y + c.tree.height, body.width, h));
        c
    }

    // -- keys ---------------------------------------------------------------------------------

    /// Cmd-F anywhere; while the field has the keyboard: typing, Up and Down, Return, Esc.
    pub fn search_key(&mut self, text: &str, key: u16, mods: crate::platform::Modifiers) -> bool {
        if key == KEY_F && mods.cmd && !mods.alt && !mods.ctrl {
            self.search_open();
            return true;
        }
        if !self.search.open || !self.search.focused {
            return false;
        }
        match key {
            textedit::KEY_ESC => {
                self.search_close();
                true
            }
            textedit::KEY_RETURN | textedit::KEY_ENTER => {
                self.search_go(self.search.selected);
                true
            }
            KEY_UP | KEY_DOWN | KEY_PAGE_UP | KEY_PAGE_DOWN if !mods.cmd => {
                let n = self.search.results.as_ref().map_or(0, |r| r.hits.len());
                if n > 0 {
                    let step = if key == KEY_PAGE_UP || key == KEY_PAGE_DOWN {
                        8
                    } else {
                        1
                    };
                    let s = self.search.selected;
                    self.search.selected = if key == KEY_UP || key == KEY_PAGE_UP {
                        s.saturating_sub(step)
                    } else {
                        (s + step).min(n - 1)
                    };
                    self.search_scroll_to_selected();
                }
                true
            }
            _ => match self.search.edit.key(text, key, mods.shift, mods.cmd) {
                Outcome::Ignored => false,
                Outcome::Commit => {
                    self.search_go(self.search.selected);
                    true
                }
                Outcome::Cancel => {
                    self.search_close();
                    true
                }
                Outcome::Edited | Outcome::Next { .. } => true,
            },
        }
    }

    fn search_scroll_to_selected(&mut self) {
        let Some(panel) = self.chrome().results else {
            return;
        };
        let sel = Line::Hit(self.search.selected);
        let Some(k) = self.search.lines.iter().position(|&l| l == sel) else {
            return;
        };
        let top: f64 = self.search.lines[..k].iter().map(|l| l.height()).sum();
        let view = panel.height - PANEL_HEAD;
        // Its group header with it when it is the group's first.
        let above = match k.checked_sub(1).map(|j| self.search.lines[j]) {
            Some(Line::Group(_)) => GROUP_H,
            _ => 0.0,
        };
        if top - above < self.search.scroll {
            self.search.scroll = top - above;
        } else if top + HIT_H > self.search.scroll + view {
            self.search.scroll = top + HIT_H - view;
        }
    }

    // -- mouse --------------------------------------------------------------------------------

    /// A press on the header strip or the results panel. A press elsewhere than the sidebar
    /// takes the keyboard from the field (and goes on to what it hit).
    pub fn search_press(&mut self, pos: Point, clicks: u32) -> bool {
        let ch = self.chrome();
        if layout::contains(ch.search, pos) {
            let (field, button) = header_parts(ch.search);
            if layout::contains(button, pos) {
                if self.search.open {
                    self.search_close()
                } else {
                    self.filter_menu(Point {
                        x: field.x,
                        y: field.y + field.height + 4.,
                    })
                }
            } else if layout::contains(field, pos) {
                if !self.search.open {
                    self.search_open();
                } else {
                    if self.cell_edit.is_some() {
                        self.commit_or_drop();
                    }
                    self.search.focused = true;
                    self.search_index(true);
                    self.search_sync();
                    let x0 = field.x + 9.0
                        - self.edit_scroll(&self.search.edit.clone(), field.width - 18.0);
                    let ui = self.ui;
                    let w = |s: &str| {
                        exodus_scene::TextMetrics::width(
                            &ui,
                            &sans(s, 13.0, false, exodus_scene::Color::BLACK),
                        )
                    };
                    if clicks >= 2 {
                        let t = self.search.edit.text.clone();
                        self.search.edit = TextEdit::new(&t);
                    } else {
                        self.search.edit.place(pos.x - x0, &w);
                    }
                }
            }
            return true;
        }
        if !self.search.open {
            return false;
        }
        if let Some(panel) = ch.results
            && layout::contains(panel, pos)
        {
            if let Some(line) = self.search_line_at(panel, pos) {
                match line {
                    Line::Hit(i) => self.search_go(i),
                    Line::Group(row) => {
                        let first = self.search.results.as_ref().and_then(|r| r.first_of(row));
                        match first {
                            Some(i) => self.search_go(i),
                            None => self.open_row(row, false),
                        }
                    }
                }
            }
            return true;
        }
        if !layout::contains(ch.tree, pos) {
            self.search.focused = false;
        }
        false
    }

    /// The results line under `pos`.
    fn search_line_at(&self, panel: Rect, pos: Point) -> Option<Line> {
        let mut y = panel.y + PANEL_HEAD - self.search.scroll;
        if pos.y < panel.y + PANEL_HEAD {
            return None;
        }
        for &l in &self.search.lines {
            let h = l.height();
            if pos.y >= y && pos.y < y + h {
                return Some(l);
            }
            y += h;
        }
        None
    }

    /// A scroll over the results panel. Whether it was one.
    pub fn search_scroll(&mut self, pos: Point, dy: f64) -> bool {
        let Some(panel) = self.chrome().results else {
            return false;
        };
        if !layout::contains(panel, pos) {
            return false;
        }
        let max = (self.search.panel_content_h() - panel.height).max(0.0);
        self.search.scroll = (self.search.scroll - dy).clamp(0.0, max);
        true
    }

    /// The tooltip of the header and of a hit.
    pub fn search_tooltip(&self, pos: Point) -> Option<String> {
        let ch = self.chrome();
        if layout::contains(ch.search, pos) {
            if layout::contains(header_parts(ch.search).1, pos) {
                return Some(
                    if self.search.open {
                        "Close Search"
                    } else {
                        "Filter project windows"
                    }
                    .into(),
                );
            }
            return Some(BUTTON_TIP.to_string());
        }
        let panel = ch.results?;
        if !layout::contains(panel, pos) {
            return None;
        }
        let res = self.search.results.as_ref()?;
        if pos.y < panel.y + PANEL_HEAD {
            return res.truncated.then(|| {
                "Some cell text is beyond the search index's memory limit and is not searched."
                    .to_string()
            });
        }
        match self.search_line_at(panel, pos)? {
            Line::Hit(i) => {
                let h = res.hits.get(i)?;
                let text: String = h.text.chars().take(300).collect();
                Some(format!("{}: {text}", h.what))
            }
            Line::Group(row) => {
                let r = self.rows.get(row)?;
                let folder = self
                    .folder_names(&r.path[..r.path.len().saturating_sub(usize::from(r.is_window))])
                    .unwrap_or_default()
                    .join("/");
                Some(format!("{} in /{folder}", r.text))
            }
        }
    }

    // -- going to a match ---------------------------------------------------------------------

    /// Shows hit `i`: its window (or folder) the way a tree click does, then the match itself.
    pub fn search_go(&mut self, i: usize) {
        let Some(h) = self
            .search
            .results
            .as_ref()
            .and_then(|r| r.hits.get(i))
            .cloned()
        else {
            return;
        };
        self.search.selected = i;
        self.search_scroll_to_selected();
        self.reveal_hit(&h);
        if self.studio.drawer.is_some() {
            self.studio.drawer = None;
            self.search.focused = false;
        }
    }

    fn reveal_hit(&mut self, h: &Hit) {
        let row = h.row;
        self.search.note = None;
        if h.at == At::Folder {
            if let Some(r) = self.rows.get(row) {
                let path = r.path.clone();
                self.switch_folder(path);
            }
            return;
        }
        self.open_row(row, false);
        if self.overview() {
            self.focus_page()
        }
        match h.at {
            At::Cell { sheet, col, row: r } => {
                self.select_cells(row, sheet as usize, GridSel::cell(r as usize, col as usize));
                self.reveal_cursor();
            }
            At::ColName(s, c) | At::ColLong(s, c) | At::ColUnits(s, c) | At::ColComment(s, c) => {
                self.select_cells(row, s as usize, GridSel::columns(c as usize, c as usize));
                self.reveal_cursor();
            }
            At::Sheet(s) => self.show_sheet(row, s as usize),
            At::NoteLine(_) => {
                let q = Query::new(&self.search.edit.text);
                self.search.note = Some(NoteFocus {
                    row,
                    start: crate::search::fold(h.text.trim())
                        .chars()
                        .take(24)
                        .collect(),
                    word: q.words.first().cloned().unwrap_or_default(),
                    pending: true,
                });
            }
            At::Axis { layer, y } => {
                self.sel = Selection::Axis {
                    graph: row,
                    layer: layer as usize,
                    kind: if y {
                        crate::figure::AxisKind::Y
                    } else {
                        crate::figure::AxisKind::X
                    },
                };
            }
            At::Legend { layer } => {
                self.sel = Selection::Object {
                    graph: row,
                    layer: layer as usize,
                    which: crate::objects::Which::Legend,
                };
            }
            At::Text { layer, index } => {
                self.sel = Selection::Object {
                    graph: row,
                    layer: layer as usize,
                    which: crate::objects::Which::Text(index as usize),
                };
            }
            At::Plot { layer, plot } => {
                self.sel = Selection::Plot {
                    graph: row,
                    layer: layer as usize,
                    plot: plot as usize,
                };
            }
            At::Window | At::Folder => {}
        }
        self.sync_set_values();
    }

    /// A window was opened from the tree while searching: its first match shows too.
    pub fn search_opened(&mut self, row: usize) {
        if !self.search.open {
            return;
        }
        let first = self.search.results.as_ref().and_then(|r| r.first_of(row));
        if let Some(i) = first {
            self.search.selected = i;
            self.search_scroll_to_selected();
            if let Some(h) = self
                .search
                .results
                .as_ref()
                .and_then(|r| r.hits.get(i))
                .cloned()
            {
                self.reveal_hit(&h);
            }
        }
    }

    // -- drawing ------------------------------------------------------------------------------

    /// The header strip with the field and the button, and the results panel.
    pub fn paint_search(&mut self, p: &mut Painter<'_>, ch: &Chrome) {
        let th = p.th;
        let s = ch.search;
        let bg = if th.dark {
            crate::theme::hex(0x363a42)
        } else {
            crate::theme::hex(0xe5eaf1)
        };
        p.round(
            rect(
                s.x + PAD,
                s.y + (s.height - 32.) / 2.,
                s.width - PAD * 2.,
                32.,
            ),
            10.,
            Some(bg),
            Some(with_alpha(th.line, 0.72)),
        );
        let (field, button) = header_parts(s);
        let open = self.search.open;
        let edit = self.search.edit.clone();
        if open && self.search.focused {
            self.edit_box(p, field, &edit, false);
        } else {
            if !open {
                p.symbol(
                    crate::symbols::Symbol::Search,
                    field.x + 17.,
                    field.y + 16.,
                    17.,
                    th.muted,
                );
            }
            if open {
                p.clip(rect(
                    field.x + 2.0,
                    field.y,
                    field.width - 4.0,
                    field.height,
                ));
                p.text(
                    field.x + 9.0,
                    field.y + field.height / 2.0,
                    &edit.text,
                    13.0,
                    false,
                    th.text,
                    HAlign::Left,
                );
                p.unclip();
            }
        }
        if edit.text.is_empty() && edit.marked.is_none() {
            let x = field.x
                + if open && self.search.focused {
                    14.0
                } else {
                    31.0
                };
            p.text(
                x,
                field.y + field.height / 2.0,
                PLACEHOLDER,
                13.0,
                false,
                th.muted,
                HAlign::Left,
            );
            if !open {
                p.text(
                    field.x + field.width - 8.0,
                    field.y + field.height / 2.0,
                    crate::platform::shortcut!("F"),
                    11.0,
                    false,
                    th.muted,
                    HAlign::Right,
                );
            }
        }
        let filtered = self.studio.filter != crate::studio::Filter::All;
        let ink = if filtered { th.link } else { th.muted };
        p.symbol(
            if open {
                crate::symbols::Symbol::Close
            } else {
                crate::symbols::Symbol::Filter
            },
            button.x + button.width / 2.,
            button.y + button.height / 2.,
            18.,
            ink,
        );
        let results = ch.results;
        self.overlay(p, Overlay::Results, Look::Fade, |v, p| {
            if let Some(panel) = results {
                v.paint_results(p, panel);
            }
        });
    }

    fn paint_results(&mut self, p: &mut Painter<'_>, a: Rect) {
        let th = p.th;
        p.fill(a, th.side);
        p.hline(a.x, a.x + a.width, a.y, th.line);
        let Some(res) = self.search.results.clone() else {
            return;
        };
        let max = (self.search.panel_content_h() - a.height).max(0.0);
        self.search.scroll = self.search.scroll.clamp(0.0, max);
        let title = if res.total == 0 {
            "No matches".to_string()
        } else if res.hits.len() < res.total {
            format!("First {MAX_HITS} of {} results", thousands(res.total))
        } else {
            crate::draw::plural(res.total, "result", "results")
        };
        p.text(
            a.x + PAD + 2.0,
            a.y + PANEL_HEAD / 2.0 + 1.0,
            &title,
            11.0,
            true,
            th.muted,
            HAlign::Left,
        );
        if res.truncated {
            p.text(
                a.x + a.width - PAD,
                a.y + PANEL_HEAD / 2.0 + 1.0,
                "not all cells",
                10.0,
                false,
                th.muted,
                HAlign::Right,
            );
        }
        let body = rect(a.x, a.y + PANEL_HEAD, a.width, a.height - PANEL_HEAD);
        p.clip(body);
        let mut y = body.y - self.search.scroll;
        let lines = self.search.lines.clone();
        for l in lines {
            let h = l.height();
            if y + h < body.y {
                y += h;
                continue;
            }
            if y > body.y + body.height {
                break;
            }
            let row = rect(a.x + PAD - 4.0, y, a.width - 2.0 * PAD + 8.0, h);
            match l {
                Line::Group(r) => {
                    let name = match self.window(r) {
                        Some(w) => shown_name(&self.project, w.id(), w.name()),
                        None => self.rows.get(r).map(|x| x.text.clone()).unwrap_or_default(),
                    };
                    let n = res.content.get(&r).copied().unwrap_or(0);
                    let count = if n > 0 { n.to_string() } else { String::new() };
                    let cw = p.text_width(&count, 11.0, false);
                    let run = p.fit_run(
                        sans(&name, 12.5, true, th.text),
                        (row.width - cw - 24.0).max(40.0),
                    );
                    p.runs(row.x + 8.0, y + h / 2.0 + 2.0, vec![run], HAlign::Left);
                    p.text(
                        row.x + row.width - 6.0,
                        y + h / 2.0 + 2.0,
                        &count,
                        11.0,
                        false,
                        th.muted,
                        HAlign::Right,
                    );
                }
                Line::Hit(i) => {
                    let Some(hit) = res.hits.get(i) else {
                        y += h;
                        continue;
                    };
                    if i == self.search.selected {
                        p.round(
                            rect(row.x, y + 1.0, row.width, h - 2.0),
                            5.0,
                            Some(th.soft),
                            None,
                        );
                    }
                    let cy = y + h / 2.0;
                    let t = p.fit_run(
                        paint::run(
                            &tag(hit),
                            exodus_scene::FontFamily::Mono,
                            9.5,
                            false,
                            th.muted,
                        ),
                        TAG_W - 6.0,
                    );
                    p.runs(row.x + 8.0, cy, vec![t], HAlign::Left);
                    let room = row.width - TAG_W - 14.0;
                    let runs = snippet_runs(p, hit, room, th.text, th.accent);
                    p.runs(row.x + TAG_W + 6.0, cy, runs, HAlign::Left);
                }
            }
            y += h;
        }
        p.unclip();
    }

    /// Room a tree row gives to the count of content matches, and draws it. `reserve` is what
    /// the row keeps free at its right already.
    pub fn search_badge(
        &self,
        p: &mut Painter<'_>,
        rr: Rect,
        row: usize,
        active: bool,
        reserve: f64,
    ) -> f64 {
        let Some(n) = self
            .search
            .results
            .as_ref()
            .filter(|_| self.search.open)
            .and_then(|r| r.content.get(&row).copied())
        else {
            return 0.0;
        };
        let th = p.th;
        let text = if n > 99 {
            "99+".to_string()
        } else {
            n.to_string()
        };
        let w = p.text_width(&text, 10.5, true) + 10.0;
        let right = rr.x + rr.width - reserve + 4.0;
        let b = rect(right - w, rr.y + (rr.height - 16.0) / 2.0, w, 16.0);
        let (bg, fg) = if active {
            (with_alpha(th.panel, 0.65), th.selected_text)
        } else {
            (th.soft, th.accent)
        };
        p.round(b, 8.0, Some(bg), None);
        p.text(
            b.x + w / 2.0,
            b.y + 8.5,
            &text,
            10.5,
            true,
            fg,
            HAlign::Center,
        );
        w + 6.0
    }

    /// For a note on show: the wrapped line the search points at, and whether the pane still
    /// has to scroll to it (once).
    pub fn search_note_target(&mut self, row: usize, lines: &[String]) -> Option<(usize, bool)> {
        let n = self
            .search
            .note
            .as_mut()
            .filter(|n| n.row == row && self.search.open)?;
        let at = lines
            .iter()
            .position(|l| crate::search::fold(l).contains(n.start.as_str()))
            .unwrap_or(0);
        let k = (at..lines.len())
            .find(|&k| {
                n.word.is_empty() || crate::search::fold(&lines[k]).contains(n.word.as_str())
            })
            .unwrap_or(at);
        let jump = std::mem::take(&mut n.pending);
        Some((k, jump))
    }

    // -- scripts ------------------------------------------------------------------------------

    /// A point of the search UI for a script target: `field`, `button`, `hit:K`, `group:K`.
    pub fn search_target(&mut self, arg: &str) -> Option<Point> {
        let ch = self.chrome();
        let mid = |r: Rect| Point {
            x: r.x + r.width / 2.0,
            y: r.y + r.height / 2.0,
        };
        let (field, button) = header_parts(ch.search);
        let (kind, n) = arg.split_once(':').unwrap_or((arg, ""));
        match kind {
            "field" => Some(mid(field)),
            "button" => Some(mid(button)),
            "hit" | "group" => {
                let panel = ch.results?;
                let k: usize = n.parse().ok()?;
                let mut y = panel.y + PANEL_HEAD - self.search.scroll;
                let (mut hits, mut groups) = (0, 0);
                for &l in &self.search.lines {
                    let h = l.height();
                    let found = match l {
                        Line::Hit(_) => {
                            hits += 1;
                            kind == "hit" && hits - 1 == k
                        }
                        Line::Group(_) => {
                            groups += 1;
                            kind == "group" && groups - 1 == k
                        }
                    };
                    if found {
                        return Some(Point {
                            x: panel.x + panel.width / 2.0,
                            y: y + h / 2.0,
                        });
                    }
                    y += h;
                }
                None
            }
            _ => None,
        }
    }

    /// What the `searchinfo` script command logs.
    pub fn search_info(&mut self) -> String {
        use std::fmt::Write as _;
        let mut s = String::new();
        let ui = &self.search;
        let _ = writeln!(
            s,
            "  search: open {} focused {} query {:?}",
            ui.open, ui.focused, ui.edit.text
        );
        if let Some(ix) = &ui.index {
            let _ = writeln!(
                s,
                "  search index: {} cells, {:.1} MB, built in {:.1} ms{}",
                ix.cells,
                ix.bytes() as f64 / 1e6,
                ui.build_ms,
                if ix.truncated { ", cells left out" } else { "" }
            );
        }
        if let Some(r) = &ui.results {
            let _ = writeln!(
                s,
                "  search results: {} total, {} listed, {} tree rows, in {:.2} ms",
                r.total,
                r.hits.len(),
                r.keep.iter().filter(|k| **k).count(),
                ui.query_ms
            );
            for (i, h) in r.hits.iter().take(40).enumerate() {
                let _ = writeln!(
                    s,
                    "  search hit {i}: {} | {} | {:?}{}",
                    self.rows.get(h.row).map_or("", |r| r.text.as_str()),
                    h.what,
                    h.snippet,
                    if i == ui.selected { " (selected)" } else { "" }
                );
            }
            for (row, n) in r.content.iter() {
                let _ = writeln!(
                    s,
                    "  search count: {} {n}",
                    self.rows.get(*row).map_or("", |r| r.text.as_str())
                );
            }
        }
        let folder = self
            .folder_names(&self.folder)
            .unwrap_or_default()
            .join("/");
        let _ = writeln!(
            s,
            "  search folder: /{folder}{}",
            if self.folder.is_empty() {
                " (the project)"
            } else {
                ""
            }
        );
        if let Selection::Cells {
            book_row,
            sheet,
            grid,
            ..
        } = self.sel.clone()
        {
            let idx = self
                .window(book_row)
                .map_or(0, |w| crate::table::sheet_index(w, &sheet));
            let cur = grid.cursor;
            let seen = self
                .grid_of(book_row, idx)
                .map(|(key, g, _)| {
                    let (sx, sy) = self.scroll.get(&key).copied().unwrap_or((0.0, 0.0));
                    let c = g.cell_rect(cur.row, cur.col, sx, sy);
                    let b = g.body;
                    c.y >= b.y - 0.5
                        && c.y + c.height <= b.y + b.height + 0.5
                        && c.x >= b.x - 0.5
                        && c.x + c.width <= b.x + b.width + 0.5
                })
                .unwrap_or(false);
            let _ = writeln!(
                s,
                "  search cell: row {} col {} sheet {sheet} {}",
                cur.row,
                cur.col,
                if seen { "visible" } else { "not visible" }
            );
        }
        s
    }
}

/// The snippet as runs: plain text, the matches in the accent colour and bold, cut with an
/// ellipsis where `room` ends.
fn snippet_runs(
    p: &Painter<'_>,
    hit: &Hit,
    room: f64,
    text: exodus_scene::Color,
    accent: exodus_scene::Color,
) -> Vec<TextRun> {
    let chars: Vec<char> = hit.snippet.chars().collect();
    let mut runs = Vec::new();
    let mut used = 0.0;
    let mut at = 0;
    let push = |s: &str, mark: bool, runs: &mut Vec<TextRun>, used: &mut f64| -> bool {
        if s.is_empty() {
            return true;
        }
        let run = sans(s, 12.0, mark, if mark { accent } else { text });
        let left = (room - *used).max(0.0);
        let fitted = p.fit_run(run, left);
        let w = p.width(&fitted);
        *used += w;
        let whole = fitted.text == s;
        if !fitted.text.is_empty() {
            runs.push(fitted);
        }
        whole
    };
    for m in &hit.marks {
        let s: String = chars[at.min(chars.len())..m.start.min(chars.len())]
            .iter()
            .collect();
        if !push(&s, false, &mut runs, &mut used) {
            return runs;
        }
        let s: String = chars[m.start.min(chars.len())..m.end.min(chars.len())]
            .iter()
            .collect();
        if !push(&s, true, &mut runs, &mut used) {
            return runs;
        }
        at = m.end;
    }
    let s: String = chars[at.min(chars.len())..].iter().collect();
    push(&s, false, &mut runs, &mut used);
    runs
}

/// 1234 as "1,234".
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
