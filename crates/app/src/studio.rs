//! Workspace presentation. The folder owns its panes, history and zoom.
//! Switching Figure, Source and Compare never creates a second document.
use crate::layout::{self, Chrome, Drawer, Panels};
use crate::platform::{Action, Size};
use crate::rows::Kind;
use crate::selection::Selection;
use crate::view::Viewer;
use exodus_model::WindowId;
use exodus_scene::{Point, Rect};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    #[default]
    Figure,
    Source,
    Compare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Menu,
    Project,
    Inspector,
    Overview,
    /// Desktop or grid.
    SwitchView,
    BrowseFolder(usize),
    BrowseMore,
    FindWindow,
    ChooseProject,
    Root,
    FocusPage,
    ReturnGraph,
    SideBySide,
    Slider,
    BackToFigure,
    GraphReport,
    Quiet,
    Report,
    Help,
    Appearance,
    Undo,
    Redo,
    Save,
    Export,
    ZoomIn,
    Fit,
    ZoomOut,
    Page(Page),
    CloseDrawer,
    Dismiss,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Graphs,
    Books,
    Notes,
    Issues,
}

#[derive(Default)]
pub struct Studio {
    pub display: exodus_shell::DisplayOptions,
    pub pages: crate::pagecache::Pages,
    pub frost: Option<crate::sheets::Frost>,
    pub line_preview: Option<exodus_scene::Scene>,
    pub compare: crate::compare::Compare,
    pub report: crate::projectreport::Report,
    pub pressed_sample: Option<crate::probe::SampleClick>,
    pub details: crate::inspector::DetailScroll,
    pub traces: crate::trace::Traces,
    pub hide_project: bool,
    pub quiet: bool,
    pub drawer: Option<Drawer>,
    pub filter: Filter,
    pub guide: bool,
    pub guide_hover: Option<Point>,
    pub guide_focus: Option<bool>,
    pub reading: crate::sheets::Reading,
    pub overview_inspector: bool,
    pub page: Option<(WindowId, Page)>,
    pub reveal: bool,
    pub keyboard: Option<crate::navigation::Focus>,
    /// Order of the windows visible at launch, fixed for the session.
    pub first: std::collections::HashMap<WindowId, usize>,
    pub thumbnails: std::collections::HashMap<WindowId, crate::sidebar::Thumbnail>,
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        x,
        y,
        width: w.max(0.),
        height: h.max(0.),
    }
}
pub fn mid(r: Rect) -> Point {
    Point {
        x: r.x + r.width * 0.5,
        y: r.y + r.height * 0.5,
    }
}

impl Viewer {
    /// Bring the windows in the initial viewport to the top of their
    /// folder. Reranking while navigating would move rows under the pointer.
    pub fn pin_opening_windows(&mut self) {
        if self.placements.is_empty() {
            return;
        }
        let area = self.chrome().center;
        let mut first: Vec<usize> = self
            .ws
            .layout(area)
            .0
            .into_iter()
            .filter(|(_, r)| {
                r.y + r.height > area.y + r.height * 0.5
                    && r.y < area.y + area.height - r.height * 0.5
            })
            .filter_map(|(id, _)| self.ws.panes[&id].current())
            .collect();
        let current = self.ws.focused().current();
        first.sort_by_key(|&i| (self.rows[i].kind != Kind::Graph, current != Some(i)));
        self.studio.first = first
            .into_iter()
            .enumerate()
            .map(|(n, i)| (self.window_id(i), n))
            .collect();
        if let Some(i) = self.folder_row(&self.folder) {
            let nav = self.navigator(self.chrome().tree);
            if let Some(r) = nav.get(i) {
                self.tree_scroll = (r.y - nav.clip.y).max(0.);
            }
        }
    }

    pub fn overview(&self) -> bool {
        self.ws.panes.len() > 1 && self.ws.maximized.is_none() && self.ws.cards
    }

    pub fn single(&self) -> bool {
        self.ws.panes.len() == 1 || self.ws.maximized.is_some() && self.ws.max_group.is_empty()
    }

    pub fn focused_graph(&self) -> Option<usize> {
        let row = self.ws.focused().current()?;
        (self.rows.get(row)?.kind == Kind::Graph).then_some(row)
    }

    pub fn page_mode(&self) -> Page {
        if self.single()
            && let Some(row) = self.focused_graph()
            && let Some((id, page)) = self.studio.page
            && id == self.window_id(row)
        {
            return page;
        }
        Page::Figure
    }

    pub fn chrome_at(&self, size: Size) -> Chrome {
        let inspect = self.inspector
            && (!self.overview() || self.studio.overview_inspector || self.sel != Selection::None);
        let panels = Panels {
            project: !self.studio.hide_project && !self.studio.quiet,
            inspector: inspect && !self.studio.quiet && !self.show_warnings,
            drawer: self.studio.drawer,
        };
        self.search_chrome(layout::chrome(size.width, size.height, panels))
    }

    pub fn navigator(&self, tree: Rect) -> layout::TreeLayout {
        layout::TreeLayout::new(
            tree,
            self.visible_rows()
                .into_iter()
                .map(|i| (i, self.rows[i].kind)),
            self.tree_scroll,
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn expand_parents(&mut self, row: usize) {
        let Some(r) = self.rows.get(row) else { return };
        let path = &r.path[..r.path.len().saturating_sub(1)];
        self.collapsed.retain(|&i| {
            self.rows
                .get(i)
                .is_some_and(|parent| !path.starts_with(&parent.path))
        });
    }

    pub fn reveal_project_row(&mut self, row: usize) {
        let tree = self.chrome().tree;
        if tree.height > layout::TREE_TOP {
            self.tree_scroll = self.navigator(tree).reveal(row);
        }
    }

    pub fn show_project(&mut self) {
        self.studio.quiet = false;
        self.studio.hide_project = false;
        if self.size.width < layout::SIDEBAR_BREAK {
            self.studio.drawer = Some(Drawer::Project);
        }
        self.studio.reveal = true;
    }

    pub fn toggle_project(&mut self) {
        if self.chrome().sidebar.is_none() {
            self.show_project()
        } else {
            if self.size.width >= layout::SIDEBAR_BREAK {
                self.studio.hide_project = true;
            }
            self.studio.drawer = None;
            self.search.focused = false;
        }
        if self.overview() {
            self.refit_folder();
        }
    }

    pub fn toggle_inspector(&mut self) {
        self.studio.traces.palette = false;
        let shown = self.chrome().inspector.is_some();
        self.studio.quiet = false;
        self.studio.drawer = None;
        if self.size.width < layout::INSPECTOR_BREAK {
            if !shown {
                self.studio.drawer = Some(Drawer::Inspector);
            }
        } else {
            self.inspector = !shown;
            if self.overview() {
                self.studio.overview_inspector = !shown;
                self.refit_folder();
            }
        }
    }

    pub fn show_overview(&mut self) {
        if self.page_mode() == Page::Source
            && self.focused_graph().is_some_and(|r| self.marker_matches(r))
        {
            self.sel = Selection::None;
        }
        self.studio.drawer = None;
        self.studio.quiet = false;
        self.show_warnings = false;
        self.studio.overview_inspector = false;
        self.studio.page = None;
        if self.ws.maximized.is_some() {
            self.ws.toggle_maximize(self.ws.focus)
        }
        self.refit_folder();
        self.ws.reveal(self.chrome().center, self.ws.focus);
        self.studio.reveal = true;
    }

    /// Enlarge just the chosen pane. Maximizing is the workspace's existing
    /// reversible operation, so Overview brings back every split and tab.
    pub fn focus_page(&mut self) {
        self.show_warnings = false;
        self.studio.drawer = None;
        if !self.single() {
            if self.ws.maximized.is_some() {
                self.ws.toggle_maximize(self.ws.focus);
            }
            self.ws.toggle_maximize(self.ws.focus);
        }
        self.studio.reveal = true;
        self.drop_selection_off_screen();
    }

    pub fn open_from_project(&mut self, row: usize, new_tab: bool) {
        self.open_row(row, new_tab);
        // On the desk a window comes to the front, among the others.
        if !new_tab && self.overview() && !self.ws.desk_on() {
            self.focus_page();
        } else {
            self.studio.drawer = None;
        }
        self.search_opened(row);
    }

    pub fn select_page(&mut self, page: Page) {
        let Some(row) = self.focused_graph() else {
            return;
        };
        if !self.single() {
            self.focus_page()
        }
        self.ensure_graph(row);
        if page == Page::Compare && !self.prepare_comparison(row) {
            return;
        }
        self.studio.drawer = None;
        self.studio.traces.palette = false;
        if self.shows_origin_picture(row) && self.can_compare_origin(row) {
            self.set_origin_compare(row, false);
        }
        self.ensure_graph(row);
        self.refresh_traces(row);
        if page == Page::Compare {
            self.sel = Selection::None;
            self.hover = crate::view::Hover::None
        }
        if page == Page::Source {
            let Some(t) = self.active_trace(row) else {
                self.flash = Some("This graph has no linked worksheet.".into());
                return;
            };
            if let Err(why) = t.pair {
                self.flash = Some(why.into());
                return;
            }
            self.pick_trace(row, t.key, None, true);
        } else if self.marker_matches(row) {
            self.sel = Selection::None
        }
        self.show_warnings = false;
        self.studio.page = Some((self.window_id(row), page));
    }

    pub fn filter_rows(&self, visible: Vec<usize>) -> Vec<usize> {
        if self.studio.filter == Filter::All {
            return visible;
        }
        let mut keep = std::collections::BTreeSet::new();
        let mut parents = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            if row.kind == Kind::Folder {
                parents.truncate(row.depth);
                parents.push(i);
                continue;
            }
            if match self.studio.filter {
                Filter::All => true,
                Filter::Graphs => row.kind == Kind::Graph,
                Filter::Books => matches!(row.kind, Kind::Workbook | Kind::Matrix),
                Filter::Notes => row.kind == Kind::Note,
                Filter::Issues => self.graph_issue(i).is_some(),
            } {
                keep.insert(i);
                keep.extend(parents.iter().copied());
            }
        }
        visible.into_iter().filter(|i| keep.contains(i)).collect()
    }

    pub fn graph_issue(&self, row: usize) -> Option<&exodus_opj::fidelity::Assessment> {
        let a = &self
            .origin
            .previews
            .get(&self.window(row)?.id())?
            .assessment;
        (a.level != exodus_opj::fidelity::Fidelity::Faithful).then_some(a)
    }

    pub fn filter_menu(&mut self, point: Point) {
        use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem};
        let items = [
            ("All Windows", Filter::All),
            ("Graphs", Filter::Graphs),
            ("Workbooks & Matrices", Filter::Books),
            ("Notes & Reports", Filter::Notes),
            ("Graphs with Warnings", Filter::Issues),
        ]
        .into_iter()
        .map(|(name, f)| {
            Some(MenuItem::new(name, MenuCmd::Filter(f)).checked(self.studio.filter == f))
        })
        .collect();
        self.context_menu = Some(ContextMenu::new(point, items));
    }

    pub fn activate_tool(&mut self, tool: Tool, r: Rect) {
        use Tool::*;
        let below = Point {
            x: r.x,
            y: r.y + r.height + 4.,
        };
        match tool {
            Menu => self.open_web_menu(below),
            Project => self.toggle_project(),
            Inspector => self.toggle_inspector(),
            Quiet => {
                self.studio.traces.palette = false;
                self.studio.quiet = !self.studio.quiet;
                self.studio.drawer = None;
            }
            Overview => self.show_overview(),
            SwitchView => self.switch_view(),
            BrowseFolder(row) => {
                if let Some(item) = self.rows.get(row).filter(|r| r.kind == Kind::Folder) {
                    self.collapsed.remove(&row);
                    self.switch_folder(item.path.clone());
                    self.studio.keyboard = None;
                    self.reveal_project_row(row);
                }
            }
            FindWindow => self.search_open(),
            BrowseMore => {
                self.show_project();
                if let Some(i) = self.folder_row(&self.folder) {
                    self.collapsed.remove(&i);
                    self.reveal_project_row(i)
                }
            }
            ChooseProject => self.save.requests.push(crate::platform::Request::OpenPanel),
            Root => {
                self.switch_folder(Vec::new());
                self.show_overview()
            }
            FocusPage => self.focus_page(),
            ReturnGraph => self.restore_plot(),
            Help => {
                self.studio.guide = !self.studio.guide;
                self.studio.reading = Default::default();
                self.studio.guide_hover = None;
                self.studio.guide_focus = None;
                self.hover = crate::view::Hover::None;
            }
            CloseDrawer => self.studio.drawer = None,
            SideBySide | Slider => self.studio.compare.slider = tool == Slider,
            BackToFigure => self.select_page(crate::studio::Page::Figure),
            GraphReport => self.open_project_report(self.focused_graph()),
            Report => {
                if self.show_warnings
                    && self.studio.report.graph.is_some()
                    && self
                        .chrome()
                        .sidebar
                        .is_some_and(|s| layout::contains(s, mid(r)))
                {
                    self.open_project_report(None);
                } else {
                    self.toggle_report();
                }
                self.studio.drawer = None;
            }
            Appearance => self.mode.toggle(self.system_dark),
            Undo => {
                self.act(Action::Undo, None);
            }
            Redo => {
                self.act(Action::Redo, None);
            }
            Save => {
                self.review_save();
            }
            Export => self.open_export(),
            ZoomIn => {
                self.act(Action::ZoomIn, None);
            }
            ZoomOut => {
                self.act(Action::ZoomOut, None);
            }
            Fit => self.fit_focused(),
            Page(view) => self.select_page(view),
            Dismiss => {
                self.dismiss_notice();
                self.studio.keyboard = None;
            }
        }
    }

    pub fn workspace_key(
        &mut self,
        text: &str,
        key: u16,
        mods: crate::platform::Modifiers,
    ) -> bool {
        if self.field().is_some() || mods.cmd || mods.ctrl || mods.alt {
            return false;
        }
        if self.studio.drawer.is_none() && self.review_key(key, mods.shift) {
            return true;
        }
        if self.studio.drawer.is_none() && self.dock_key(key) {
            return true;
        }
        if self.return_graph().is_some() && (key == 53 || text.eq_ignore_ascii_case("g")) {
            self.restore_plot();
            return true;
        }
        if key == 53 {
            if self.studio.drawer.take().is_some() || self.studio.keyboard.take().is_some() {
                return true;
            }
            if self.studio.quiet {
                self.studio.quiet = false;
                return true;
            }
            if self.page_mode() != Page::Figure && self.sel == Selection::None {
                self.select_page(Page::Figure);
                return true;
            }
        }
        let tool = match text.to_ascii_lowercase().as_str() {
            "d" => Tool::Appearance,
            "i" => Tool::Inspector,
            "f" => Tool::Quiet,
            "?" => Tool::Help,
            "v" if self.can_switch_view() => Tool::SwitchView,
            "g" if self.focused_graph().is_some() => Tool::Page(Page::Figure),
            "s" if self.focused_graph().is_some() => Tool::Page(Page::Source),
            "c" if self.focused_graph().is_some() => Tool::Page(Page::Compare),
            "+" | "=" if self.focused_graph().is_some() => Tool::ZoomIn,
            "-" if self.focused_graph().is_some() => Tool::ZoomOut,
            _ => return false,
        };
        self.activate_tool(tool, self.chrome().title);
        true
    }
}
