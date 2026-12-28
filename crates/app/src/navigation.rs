//! Keyboard navigation for the workspace. A focus target points to the
//! control in the document, never to the place it happened to be drawn.
//! Fields, worksheets and split-pane traversal keep their editing keys.
use crate::inspector::Control;
use crate::layout::Drawer;
use crate::paint::{Painter, inset, round_path, stroke};
use crate::platform::Modifiers;
use crate::plotstyleview::Ctl;
use crate::rows::Kind;
use crate::sourcedock::Target;
use crate::studio::{Page, Tool, mid};
use crate::textedit::*;
use crate::view::Viewer;
use exodus_model::WindowId;
use exodus_scene::Rect;

const DOWN: u16 = 125;
const UP: u16 = 126;
const F6: u16 = 97;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Tool(Tool),
    Search,
    Filter,
    Tree(usize),
    Panel(WindowId, Control),
    Dock(WindowId, Target),
    Rows(WindowId),
}

type Stops = Vec<(Focus, Rect)>;

impl Viewer {
    fn tree_focus(&self) -> Option<usize> {
        let rows = self.visible_rows();
        let focused = if let Some(Focus::Tree(i)) = self.studio.keyboard {
            Some(i)
        } else {
            None
        };
        focused
            .filter(|i| rows.contains(i))
            .or_else(|| self.ws.focused().current().filter(|i| rows.contains(i)))
            .or_else(|| rows.first().copied())
    }

    fn panel_stops(&self, ins: Rect, out: &mut Stops) {
        use Control::*;
        let Some(row) = self.focused_graph() else {
            return;
        };
        let id = self.window_id(row);
        let mut push = |c, b| out.push((Focus::Panel(id, c), b));
        if let Some(b) = self.panel_back(self.detail_contents(ins)) {
            push(Back, b);
        }
        if let Some(p) = self.plot_panel(ins) {
            for (c, b) in p.buttons {
                if self.studio.traces.palette != matches!(c, Edit(Ctl::Swatch(_) | Ctl::Hex)) {
                    continue;
                }
                if let Trace(k) = c
                    && self.active_trace(row).is_none_or(|t| t.key != k)
                {
                    continue;
                }
                if matches!(c, Source | Open)
                    && self.active_trace(row).is_none_or(|t| t.pair.is_err())
                {
                    continue;
                }
                push(c, b)
            }
        }
    }

    fn stops(&self) -> Stops {
        let ch = self.chrome();
        let mut out = Vec::new();
        if self.studio.traces.palette
            && let Some(ins) = ch.inspector
        {
            self.panel_stops(ins, &mut out);
            if !out.is_empty() {
                return out;
            }
        }
        let docked = ch.drawer.is_none();
        if docked {
            let mut tools = self.toolbar(&ch).tools;
            tools.sort_by(|a, b| {
                let top = |r: Rect| r.y < ch.title.height;
                top(b.1)
                    .cmp(&top(a.1))
                    .then_with(|| a.1.x.total_cmp(&b.1.x))
            });
            for (t, r) in tools.into_iter().chain(self.compare_tools(&ch)) {
                if self.tool_enabled(t) {
                    out.push((Focus::Tool(t), r))
                }
            }
            if let Some(d) = self.dock_area().and_then(|a| self.dock(a)) {
                let id = self.window_id(d.row);
                if d.body.height > 0. {
                    out.push((Focus::Rows(id), d.body));
                }
                out.push((Focus::Dock(id, Target::Book), d.book));
                out.push((Focus::Dock(id, Target::Close), d.close));
                for (i, (r, col)) in d.cells.into_iter().enumerate() {
                    if col.is_some() {
                        out.push((Focus::Dock(id, Target::Column(i)), r))
                    }
                }
            }
        }
        if ch.drawer != Some(Drawer::Project)
            && let Some(ins) = ch.inspector
        {
            self.panel_stops(ins, &mut out);
            if ch.drawer == Some(Drawer::Inspector) {
                for (tool, b) in self.compare_tools(&ch) {
                    if tool == Tool::BackToFigure {
                        out.push((Focus::Tool(tool), b))
                    }
                }
            }
            if ch.drawer == Some(Drawer::Inspector)
                && let Some((_, b)) = self
                    .toolbar(&ch)
                    .tools
                    .into_iter()
                    .find(|&(t, _)| t == Tool::Inspector)
            {
                out.push((Focus::Tool(Tool::Inspector), b));
            }
        }
        if ch.drawer != Some(Drawer::Inspector) && ch.sidebar.is_some() {
            for (t, b) in self.sidebar_tools(&ch) {
                if t == Tool::Overview {
                    let (field, filter) = crate::searchview::header_parts(ch.search);
                    out.push((Focus::Search, field));
                    out.push((Focus::Filter, filter));
                }
                out.push((Focus::Tool(t), b));
                if t == Tool::Overview
                    && let Some(i) = self.tree_focus()
                    && let Some(b) = self.navigator(ch.tree).get(i)
                {
                    out.push((Focus::Tree(i), b));
                }
            }
        }
        if docked && let Some(b) = self.toast_box() {
            out.push((Focus::Tool(Tool::Dismiss), b));
        }
        out.retain(|(_, b)| b.width > 1. && b.height > 1.);
        out
    }

    pub fn resize_focus(&mut self) {
        let ch = self.chrome();
        let k = self.studio.keyboard;
        if ch.inspector.is_none() {
            self.studio.traces.palette = false;
        }
        let Some(k) = k else { return };
        let next = match k {
            Focus::Panel(..) | Focus::Tool(Tool::BackToFigure) if ch.inspector.is_none() => {
                Focus::Tool(Tool::Inspector)
            }
            Focus::Tree(_)
            | Focus::Search
            | Focus::Filter
            | Focus::Tool(
                Tool::Root | Tool::CloseDrawer | Tool::Overview | Tool::Help | Tool::Appearance,
            ) if ch.sidebar.is_none() => Focus::Tool(Tool::Project),
            _ => k,
        };
        // Changing the width can remove a toolbar item or turn the
        // inspector into a drawer. Keep focus on a visible control.
        if self.stops().iter().any(|(s, _)| *s == next) {
            self.focus_control(next);
        } else {
            self.studio.keyboard = None
        }
    }

    pub fn draw_keyboard(&self, p: &mut Painter<'_>) {
        let Some(focus) = self.studio.keyboard else {
            return;
        };
        if self.field().is_some()
            || self.show_warnings
            || self.studio.guide
            || self.context_menu.is_some()
            || self.export_open()
            || self.save.sheet.is_some()
        {
            return;
        }
        let Some((_, b)) = self.stops().into_iter().find(|(k, _)| *k == focus) else {
            return;
        };
        let ch = self.chrome();
        let clip = match focus {
            Focus::Tree(_) => Some(self.navigator(ch.tree).clip),
            Focus::Panel(_, _) => ch.inspector,
            _ => None,
        };
        if let Some(b) = clip {
            p.clip(b)
        }
        let r = inset(b, 1.5);
        let radius = (r.height / 2.).min(10.);
        p.path(round_path(r, radius), None, Some(stroke(p.th.focus, 2.)));
        if clip.is_some() {
            p.unclip()
        }
    }

    fn focus_control(&mut self, focus: Focus) {
        self.studio.keyboard = Some(focus);
        match focus {
            Focus::Tree(i) => self.reveal_project_row(i),
            Focus::Panel(_, Control::Trace(key)) => self.reveal_trace(key),
            Focus::Panel(_, Control::Back) | Focus::Tool(Tool::BackToFigure) => {
                self.studio.details.offset = 0.
            }
            Focus::Panel(_, c) => {
                if let Some(ins) = self.chrome().inspector
                    && let Some(b) = self.plot_panel(ins).and_then(|pn| pn.button(c))
                {
                    let dy = (b.y + b.height - ins.y - ins.height + 7.)
                        .max(0.)
                        .min(b.y - ins.y - 7.);
                    self.panel_scroll(-dy);
                }
            }
            _ => {}
        }
    }

    fn cycle_controls(&mut self, back: bool) {
        let stops = self.stops();
        let n = stops.len();
        if n == 0 {
            self.studio.keyboard = None;
            return;
        }
        let k = stops
            .iter()
            .position(|(el, _)| Some(*el) == self.studio.keyboard);
        let next = if back {
            (k.unwrap_or(0) + n - 1) % n
        } else {
            k.map_or(0, |i| (i + 1) % n)
        };
        self.focus_control(stops[next].0)
    }

    fn activate_focus(&mut self, f: Focus, b: Rect, shift: bool) {
        match f {
            Focus::Tool(t) => {
                self.activate_tool(t, b);
                if self.studio.drawer.is_some() && self.chrome().drawer.is_some() {
                    self.studio.keyboard = None;
                    if let Some((first, _)) = self.stops().into_iter().find(|(k, _)| {
                        matches!(k, Focus::Search | Focus::Panel(_, Control::Trace(_)))
                    }) {
                        self.focus_control(first);
                    } else {
                        self.cycle_controls(false)
                    }
                } else if t == Tool::BackToFigure {
                    self.focus_control(Focus::Tool(Tool::Page(Page::Figure)))
                } else if t == Tool::CloseDrawer {
                    self.studio.keyboard = Some(Focus::Tool(Tool::Project))
                } else if t == Tool::Page(Page::Source)
                    && let Some(i) = self.focused_graph()
                    && self.page_mode() == Page::Source
                {
                    self.focus_control(Focus::Rows(self.window_id(i)));
                } else if t == Tool::ReturnGraph {
                    self.studio.keyboard = Some(Focus::Tool(Tool::Page(Page::Source)))
                }
            }
            Focus::Tree(i) => {
                if self.rows[i].kind == Kind::Folder {
                    self.collapsed.remove(&i);
                    self.switch_folder(self.rows[i].path.clone());
                } else {
                    self.open_from_project(i, false);
                }
                if self.chrome().sidebar.is_none() {
                    self.focus_control(Focus::Tool(Tool::Project))
                } else {
                    self.reveal_project_row(i)
                }
            }
            Focus::Search | Focus::Filter => {
                self.search_press(mid(b), 1);
            }
            Focus::Panel(id, c) => {
                self.do_panel(
                    if c == Control::Width {
                        Control::Edit(Ctl::WField)
                    } else {
                        c
                    },
                    b,
                    mid(b),
                    shift,
                );
                if self.studio.traces.palette {
                    self.cycle_controls(false)
                } else if matches!(c, Control::Edit(Ctl::Swatch(_) | Ctl::Hex)) {
                    self.focus_control(Focus::Panel(id, Control::Color))
                } else if c == Control::Source {
                    self.focus_control(Focus::Rows(id))
                } else if c == Control::More || c == Control::Details {
                    self.focus_control(Focus::Panel(id, Control::Back))
                } else if c == Control::Back
                    && let Some(i) = self.focused_graph()
                    && let Some(t) = self.active_trace(i)
                {
                    self.focus_control(Focus::Panel(id, Control::Trace(t.key)));
                }
            }
            Focus::Dock(_, t) => {
                self.press_dock(mid(b), 1);
                if t == Target::Close {
                    self.focus_control(Focus::Tool(Tool::Page(Page::Figure)))
                }
            }
            Focus::Rows(_) => self.open_plot_book(),
        }
        if self.return_graph().is_some()
            && matches!(
                f,
                Focus::Dock(..) | Focus::Rows(_) | Focus::Panel(_, Control::Open)
            )
        {
            self.studio.keyboard = None;
        }
    }

    fn step_tree(&mut self, i: usize, key: u16) {
        let visible = self.visible_rows();
        let Some(k) = visible.iter().position(|&n| n == i) else {
            return;
        };
        let next = match key {
            UP => k.saturating_sub(1),
            DOWN => (k + 1).min(visible.len() - 1),
            KEY_HOME => 0,
            KEY_END => visible.len() - 1,
            KEY_RIGHT if self.collapsed.remove(&i) => k,
            KEY_LEFT if self.rows[i].kind == Kind::Folder && i > 0 && self.collapsed.insert(i) => k,
            KEY_LEFT => (0..k)
                .rev()
                .find(|&n| self.rows[visible[n]].depth < self.rows[i].depth)
                .unwrap_or(k),
            KEY_RIGHT
                if self.rows[i].kind == Kind::Folder
                    && visible
                        .get(k + 1)
                        .is_some_and(|&n| self.rows[n].depth > self.rows[i].depth) =>
            {
                k + 1
            }
            _ => k,
        };
        self.focus_control(Focus::Tree(visible[next]))
    }

    pub fn navigation_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if mods.ctrl
            || mods.cmd
            || mods.alt
            || self.context_menu.is_some()
            || (self.newgraph.strip.is_some() || self.newgraph.figure.is_some())
            || self.show_warnings
        {
            return false;
        }
        if self.search.focused {
            if key != KEY_TAB {
                return false;
            }
            self.search.focused = false;
            self.studio.keyboard = Some(Focus::Search);
        } else if self.field().is_some() || self.objs.edit.is_some() {
            return false;
        }
        if key == KEY_ESC {
            if self.studio.traces.palette {
                self.studio.traces.palette = false;
                if self.studio.keyboard.is_some()
                    && let Some(i) = self.focused_graph()
                {
                    self.focus_control(Focus::Panel(self.window_id(i), Control::Color))
                }
            } else if let Some(drawer) = self.studio.drawer.take() {
                if self.studio.keyboard.is_some() {
                    self.focus_control(Focus::Tool(match drawer {
                        Drawer::Project => Tool::Project,
                        Drawer::Inspector => Tool::Inspector,
                    }))
                }
            } else if self.studio.keyboard.is_some()
                && matches!(self.studio.keyboard, Some(Focus::Rows(_) | Focus::Dock(..)))
            {
                self.select_page(Page::Figure);
                self.focus_control(Focus::Tool(Tool::Page(Page::Source)))
            } else {
                return self.studio.keyboard.take().is_some();
            }
            return true;
        }
        if key == F6 || key == KEY_TAB {
            if key == KEY_TAB
                && self.studio.keyboard.is_none()
                && self.studio.drawer.is_none()
                && (!self.single() || self.cells_in_focus().is_some())
            {
                return false;
            }
            self.cycle_controls(mods.shift);
            return true;
        }
        let Some(focus) = self.studio.keyboard else {
            return false;
        };
        let Some((_, b)) = self.stops().into_iter().find(|(k, _)| *k == focus) else {
            self.studio.keyboard = None;
            return false;
        };
        if matches!(key, KEY_RETURN | KEY_ENTER | 49) {
            self.activate_focus(focus, b, mods.shift);
            return true;
        }
        match focus {
            Focus::Tree(i)
                if matches!(key, UP | DOWN | KEY_LEFT | KEY_RIGHT | KEY_HOME | KEY_END) =>
            {
                self.step_tree(i, key);
                true
            }
            Focus::Panel(id, Control::Trace(prev))
                if matches!(key, UP | DOWN | KEY_HOME | KEY_END) =>
            {
                let traces = &self.studio.traces.items;
                if let Some(k) = traces.iter().position(|t| t.key == prev) {
                    let j = match key {
                        UP => k.saturating_sub(1),
                        DOWN => (k + 1).min(traces.len() - 1),
                        KEY_HOME => 0,
                        _ => traces.len() - 1,
                    };
                    let next = traces[j].key;
                    self.do_panel(Control::Trace(next), b, mid(b), false);
                    self.focus_control(Focus::Panel(id, Control::Trace(next)));
                }
                true
            }
            Focus::Panel(_, Control::Width) if matches!(key, KEY_LEFT | KEY_RIGHT | UP | DOWN) => {
                let c = if key == KEY_LEFT || key == DOWN {
                    Ctl::WMinus
                } else {
                    Ctl::WPlus
                };
                self.do_panel(Control::Edit(c), b, mid(b), false);
                true
            }
            Focus::Search if !text.is_empty() => {
                self.search_open();
                self.search_key(text, key, mods)
            }
            Focus::Rows(_) => self.dock_key(key),
            _ => false,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::contains;
    use crate::platform::{Event, Size};

    fn example() -> Viewer {
        let mut v = Viewer::example(
            "Demo.opju",
            include_bytes!("../../../web/example.opju").to_vec(),
        )
        .unwrap();
        v.motion.off = true;
        v.pane_views();
        v
    }

    #[test]
    fn tools_and_linked_cells_survive_breakpoints() {
        let mut v = example();
        // Include both sides of each change in toolbar, panel and table layout.
        for mode in [Page::Figure, Page::Source, Page::Compare] {
            v.select_page(mode);
            assert_eq!(v.page_mode(), mode);
            for (w, h) in [
                (320, 568),
                (374, 670),
                (390, 844),
                (559, 356),
                (560, 356),
                (612, 380),
                (655, 380),
                (656, 380),
                (844, 390),
                (934, 768),
                (935, 768),
                (949, 768),
                (950, 768),
                (1179, 850),
                (1180, 850),
                (1440, 900),
                (2320, 1040),
            ] {
                v.handle_event(Event::Resize(Size {
                    width: f64::from(w),
                    height: f64::from(h),
                }));
                v.pane_views();
                let ch = v.chrome();
                let toolbar = v.toolbar(&ch);
                for (tool, b) in toolbar
                    .tools
                    .into_iter()
                    .chain(v.compare_tools(&ch))
                    .chain(v.sidebar_tools(&ch))
                {
                    let p = mid(b);
                    assert!(
                        p.x >= 0. && p.y >= 0. && p.x <= v.size.width && p.y <= v.size.height,
                        "{mode:?} {w} {tool:?} {b:?}"
                    );
                    assert_eq!(
                        v.tool_at(p).map(|(t, _)| t),
                        Some(tool),
                        "{mode:?} {w} {tool:?} {b:?}"
                    );
                    if w <= 390
                        && matches!(
                            tool,
                            Tool::Page(_) | Tool::Project | Tool::Inspector | Tool::Export
                        )
                    {
                        assert!(b.width >= 40. && b.height >= 40., "{w} {tool:?} {b:?}");
                    }
                }
                if mode == Page::Source {
                    let area = v.dock_area().unwrap();
                    let dock = v.dock(area).unwrap();
                    assert!(contains(ch.center, mid(dock.close)));
                    assert!(contains(ch.center, mid(dock.book)));
                    for (b, c) in dock.cells.iter().take(2) {
                        assert!(contains(area, mid(*b)) && c.is_some(), "{w} {b:?}");
                    }
                    assert!(dock.body.height >= 26., "{w} {:?}", dock.body);
                    v.flash = Some("Undid Edit AC[770] in Sheet1".to_string());
                    let msg = v.toast_box().unwrap();
                    assert!(
                        msg.x + msg.width <= area.x || msg.y + msg.height <= area.y,
                        "the message covers data at {w} × {h}: {msg:?} {area:?}"
                    );
                    assert_eq!(v.tool_at(mid(msg)).unwrap().0, Tool::Dismiss);
                    v.dismiss_notice();
                }
            }
        }
    }

    #[test]
    fn dismissing_a_message_leaves_other_warnings_for_review() {
        let mut v = example();
        v.flash = Some("Undid edit".into());
        v.sheet_warning = Some("Check the value".into());
        v.lost_note = Some("Text was discarded".into());
        v.status_note = Some("A graph is still unsaved".into());
        for text in [
            "Undid edit",
            "Check the value",
            "Text was discarded",
            "A graph is still unsaved",
        ] {
            let b = v.toast_box().unwrap();
            let tool = v.tool_at(mid(b)).unwrap().0;
            assert_eq!(tool, Tool::Dismiss);
            assert!(v.tool_tip(tool).contains(text));
            v.activate_tool(tool, b);
        }
        assert!(v.toast_box().is_none());
    }

    #[test]
    fn a_menu_over_search_owns_the_press_until_dismissed() {
        use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem};
        use crate::platform::MouseButton;
        use crate::studio::Filter;
        use exodus_scene::Point;

        let mut v = example();
        v.handle_event(Event::Resize(Size {
            width: 390.,
            height: 844.,
        }));
        v.show_project();
        let pos = mid(crate::searchview::header_parts(v.chrome().search).0);
        let at = Point {
            x: pos.x - 30.,
            y: pos.y - 25.,
        };
        let books = MenuItem::new("Workbooks", MenuCmd::Filter(Filter::Books));
        let item = MenuItem::submenu("Filter", vec![Some(books)]);
        v.context_menu = Some(ContextMenu::new(at, vec![Some(item)]));
        let press = |v: &mut Viewer, pos| {
            v.handle_event(Event::MouseDown {
                pos,
                button: MouseButton::Left,
                mods: Default::default(),
                clicks: 1,
            });
        };
        let hover = v.menu_hover(pos).unwrap();
        v.menu_follow(hover);
        assert!(v.context_menu.as_ref().unwrap().sub_open.is_none());
        press(&mut v, pos);
        assert!(!v.search.open);
        assert_eq!(v.context_menu.as_ref().unwrap().sub_open, Some(0));
        press(&mut v, pos); // Back
        assert!(v.context_menu.as_ref().unwrap().sub_open.is_none());
        assert!(!v.search.open);
        press(&mut v, pos);
        let (_, _, items) = v
            .context_menu
            .as_ref()
            .unwrap()
            .sub_rects(390., 844.)
            .unwrap();
        press(&mut v, mid(items[0].unwrap()));
        assert!(v.context_menu.is_none());
        assert!(!v.search.open);
        assert_eq!(v.studio.filter, Filter::Books);
    }

    #[test]
    fn inspector_focus_returns_after_a_resize_and_escape() {
        let mut v = example();
        v.handle_event(Event::Resize(Size {
            width: 1440.,
            height: 900.,
        }));
        let id = v.window_id(v.focused_graph().unwrap());
        v.studio.traces.palette = true;
        v.focus_control(Focus::Panel(id, Control::Edit(Ctl::Swatch(0))));
        v.handle_event(Event::Resize(Size {
            width: 390.,
            height: 844.,
        }));
        assert!(!v.studio.traces.palette);
        let toggle = Some(Focus::Tool(Tool::Inspector));
        assert_eq!(v.studio.keyboard, toggle);
        assert!(v.navigation_key("", KEY_RETURN, Modifiers::default()));
        assert!(matches!(
            v.studio.keyboard,
            Some(Focus::Panel(_, Control::Trace(_)))
        ));
        assert!(v.navigation_key("", KEY_ESC, Modifiers::default()));
        assert_eq!(v.studio.keyboard, toggle);
        assert_eq!(v.chrome().drawer, None);
    }
}
