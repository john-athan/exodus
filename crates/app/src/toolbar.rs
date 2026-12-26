//! The document toolbar and the zoom controls share a single layout with
//! pointer handling. At compact widths only the labels collapse.
use crate::layout::{self, Chrome, Drawer, PaneParts, contains};
use crate::paint::{Painter, sans, with_alpha};
use crate::platform::{Event, MouseButton};
use crate::studio::{Page, Tool, mid, rect};
use crate::symbols::Symbol;
use crate::theme::hex;
use crate::view::{Hover, Viewer};
use exodus_scene::{Color, HAlign, Point, Rect};

const GUIDE_ROW: f64 = 34.;
const GUIDE_COMMANDS: &[(&str, &str)] = &[
    (crate::platform::shortcut!("F"), "Search this project"),
    ("G / S / C", "Figure, Source or Compare"),
    ("↑ / ↓", "Step through rows or windows"),
    ("F6", "Focus workspace controls"),
    ("Tab", "Move between controls"),
    ("Return", "Activate the focused control"),
    ("F", "Hide or restore both panels"),
    ("I", "Show or hide the inspector"),
    ("V", "Desktop or grid"),
    ("D", "Switch appearance"),
    ("+ / − / 0", "Zoom in, zoom out or fit"),
    ("W", "Open the Project Report"),
    (crate::platform::shortcut!("\\"), "Split the focused view"),
    ("Esc", "Dismiss the current control"),
];

fn guide_actions(b: Rect) -> (Rect, Rect) {
    (
        rect(b.x + b.width - 100., b.y + b.height - 51., 78., 32.),
        rect(b.x + b.width - 43., b.y + 10., 34., 34.),
    )
}

#[derive(Default)]
pub struct Toolbar {
    pub tools: Vec<(Tool, Rect)>,
    pub title: Option<Rect>,
    views: Option<Rect>,
    history: Option<Rect>,
    zoom: Option<Rect>,
}

impl Toolbar {
    fn append(&mut self, tool: Tool, r: Rect) {
        self.tools.push((tool, r))
    }
    fn find(&self, point: Point) -> Option<(Tool, Rect)> {
        self.tools
            .iter()
            .copied()
            .find(|(_, r)| contains(*r, point))
    }
}

impl Viewer {
    pub fn graph_has_tabs(&self) -> bool {
        self.ws.focused().tabs.len() > 1 || self.ws.maximized.is_some() && !self.ws.cards
    }

    pub fn side_dock(&self, area: Rect) -> bool {
        area.width >= 612. && area.height < 478.
    }

    /// Keep the zoom bar attached to the available figure space as the
    /// source slides in, including when a short window puts it alongside.
    fn zoom_center(&self, area: Rect, parts: &PaneParts) -> Point {
        let y = if self.side_dock(area) {
            area.y + area.height - 32.
        } else {
            parts
                .sheet
                .map_or(area.y + area.height - 37., |r| r.y - 34.)
        };
        Point {
            x: mid(parts.body).x,
            y,
        }
    }

    fn toolbar_y(&self, ch: &Chrome) -> f64 {
        if crate::platform::INSET_WINDOW_BUTTONS && self.size.width < 560. {
            41.
        } else {
            mid(ch.title).y
        }
    }

    /// Page margins are independent of zoom, including the reserved strip
    /// under the figure. The source dock never covers a mark on the page.
    pub fn frame_figure(&self, area: Rect, parts: &mut PaneParts) {
        let warning = self.issue_height(area);
        parts.body.y += warning;
        parts.body.height = (parts.body.height - warning).max(0.);
        let compact = area.width < 560.;
        let pad = if compact { 6. } else { 18. };
        if self.side_dock(area)
            && let Some(dock) = &mut parts.sheet
        {
            let width = (area.width * 0.44).clamp(280., 490.);
            let remaining = (area.y + area.height - parts.body.y).max(0.);
            *dock = rect(
                area.x + area.width - width - 12.,
                parts.body.y + 6.,
                width,
                remaining - 17.,
            );
            parts.body = rect(
                area.x + 10.,
                parts.body.y,
                dock.x - area.x - 20.,
                remaining - 56.,
            );
            return;
        }
        if let Some(dock) = &mut parts.sheet {
            let height = if compact {
                (area.height * 0.39).clamp(204., 310.)
            } else {
                layout::SHEET_H
            };
            let bottom = if compact { 10. } else { 16. };
            let width = if compact { 9. } else { 20. };
            *dock = rect(
                area.x + width,
                area.y + area.height - bottom - height.min(area.height * 0.5),
                area.width - width * 2.,
                height.min(area.height * 0.5),
            );
            parts.body.height = (dock.y - parts.body.y).max(0.);
        }
        let strip: f64 = if parts.sheet.is_some() || compact {
            64.
        } else {
            73.
        };
        parts.body = rect(
            parts.body.x + pad,
            parts.body.y,
            parts.body.width - pad * 2.,
            parts.body.height - strip.min(parts.body.height * 0.4),
        );
    }

    pub fn toolbar(&self, ch: &Chrome) -> Toolbar {
        let mut b = Toolbar::default();
        let w = self.size.width;
        let compact = w < 560.;
        let small = ch.title.width < 935.;
        let cy = self.toolbar_y(ch);
        let h = if compact { 42. } else { 36. };
        let space = if compact { 2. } else { 8. };
        let mut left = ch.title.x + if compact { 5. } else { 12. };
        if ch.title.x == 0. && crate::platform::INSET_WINDOW_BUTTONS && !compact {
            left = crate::platform::TITLE_INSET;
        }
        if crate::platform::WEB && ch.title.x == 0. && !compact {
            b.append(Tool::Menu, rect(left, cy - h / 2., h, h));
            left += h + space;
        }
        b.append(Tool::Project, rect(left, cy - h / 2., h, h));
        left += h + space;
        let mut right = w - if compact { 6. } else { 18. };
        let mut from_right = |tool: Tool, width: f64| {
            right -= width;
            b.append(tool, rect(right, cy - h / 2., width, h));
            right -= space;
        };
        let single = self.single() && !self.show_warnings;
        let graph = single && self.focused_graph().is_some();
        if !self.show_warnings {
            from_right(Tool::Inspector, h)
        }
        if graph {
            from_right(Tool::Export, if small { h } else { 96. })
        }
        if w >= 374. || !graph {
            from_right(Tool::Save, if small { h } else { 78. })
        }
        if ch.title.width > 655. {
            let history = rect(right - 76., cy - 17., 76., 34.);
            b.history = Some(history);
            b.append(
                Tool::Undo,
                Rect {
                    width: 38.,
                    ..history
                },
            );
            b.append(
                Tool::Redo,
                Rect {
                    x: history.x + 38.,
                    width: 38.,
                    ..history
                },
            );
            right -= 92.;
        }
        if self.return_graph().is_some() {
            let width = if right - left > 340. { 182. } else { h };
            right -= width;
            b.append(Tool::ReturnGraph, rect(right, cy - h / 2., width, h));
            right -= space;
        }
        // Where the folder itself is on show, not one window that fills it.
        if !self.show_warnings
            && self.ws.maximized.is_none()
            && self.can_switch_view()
            && (!graph || ch.title.width > 655.)
        {
            let width = if !graph && right - left > 420. {
                106.
            } else {
                h
            };
            right -= width;
            b.append(Tool::SwitchView, rect(right, cy - h / 2., width, h));
            right -= space;
        }
        if graph {
            let room = (right - left).max(0.);
            let width = (if compact && room < 195. {
                126.
            } else if room > 530. {
                292.
            } else if room > 415. {
                276.
            } else {
                132.0_f64
            })
            .min(room);
            let x = if compact {
                right - width
            } else {
                (mid(ch.center).x - width / 2.)
                    .min(right - width)
                    .max(left + if room > width + 65. { 65. } else { 0. })
            };
            let sh = if compact { 46. } else { 36. };
            let views = rect(x, cy - sh / 2., width, sh);
            b.views = Some(views);
            let step = (width - 6.).max(0.) / 3.;
            for (i, page) in [Page::Figure, Page::Source, Page::Compare]
                .into_iter()
                .enumerate()
            {
                b.append(
                    Tool::Page(page),
                    rect(x + 3. + step * i as f64, views.y + 3., step, sh - 6.),
                );
            }
            right = views.x - space;
            if self.page_mode() != Page::Compare {
                let mut parts = layout::pane_parts(
                    ch.center,
                    self.graph_has_tabs(),
                    self.page_mode() == Page::Source,
                );
                self.frame_figure(ch.center, &mut parts);
                let zoom_at = self.zoom_center(ch.center, &parts);
                let focus = ch.center.width >= 545.;
                let (zw, zh) = if focus { (168., 37.) } else { (146., 43.) };
                let zoom = rect(zoom_at.x - zw / 2., zoom_at.y - zh / 2., zw, zh);
                b.zoom = Some(zoom);
                let plus = if focus { 40. } else { 0. };
                let fw = (zw - plus - 58.) / 2.;
                b.append(Tool::ZoomOut, rect(zoom.x, zoom.y, fw, zh));
                b.append(Tool::Fit, rect(zoom.x + fw, zoom.y, 58., zh));
                b.append(Tool::ZoomIn, rect(zoom.x + fw + 58., zoom.y, fw, zh));
                if focus {
                    b.append(Tool::Quiet, rect(zoom.x + zw - 40., zoom.y, 40., zh))
                }
            }
        } else if !self.single() && !self.show_warnings {
            let width = if right - left > 420. { 173. } else { h };
            right -= width;
            b.append(Tool::FocusPage, rect(right, cy - h / 2., width, h));
            right -= space;
        }
        if single && self.ws.focused().current().is_none() {
            b.tools.extend(self.empty_actions(ch.center));
        }
        if self.show_warnings {
            right -= h;
            b.append(Tool::Report, rect(right, cy - h / 2., h, h));
        }
        if right > left + 35. {
            b.title = Some(rect(left, 0., right - left, ch.title.height))
        }
        b
    }

    /// The area behind a drawer dismisses it without passing the press to
    /// the chart, sheet, or a button on the other side.
    pub fn shield_press(&mut self, pos: Point) -> bool {
        let ch = self.chrome();
        let outside = ch.shielded(pos);
        if outside {
            self.studio.drawer = None;
            self.search.focused = false;
        }
        outside
    }

    pub fn tool_at(&self, pos: Point) -> Option<(Tool, Rect)> {
        let ch = self.chrome();
        if ch.sidebar.is_some_and(|s| contains(s, pos)) {
            return self
                .sidebar_tools(&ch)
                .into_iter()
                .find(|(_, r)| contains(*r, pos));
        }
        if ch.drawer == Some(Drawer::Project) {
            return None;
        }
        if let Some(c) = self.toast_box()
            && contains(c, pos)
        {
            return Some((Tool::Dismiss, c));
        }
        if (ch.drawer != Some(Drawer::Inspector)
            || ch.inspector.is_some_and(|ins| contains(ins, pos)))
            && let Some(hit) = self
                .compare_tools(&ch)
                .into_iter()
                .find(|(_, b)| contains(*b, pos))
        {
            return Some(hit);
        }
        if ch.drawer == Some(Drawer::Inspector) && pos.y >= ch.title.height {
            return None;
        }
        if contains(ch.title, pos) || (self.single() && contains(ch.center, pos)) {
            return self.toolbar(&ch).find(pos);
        }
        None
    }

    pub fn tool_tip(&self, tool: Tool) -> String {
        match tool {
            Tool::Project => "Show or hide the project sidebar",
            Tool::Root => return format!("{} · Show the root folder", self.file),
            Tool::Menu => "Application menu",
            Tool::Inspector => "Show or hide the inspector (I)",
            Tool::Quiet => "Hide or restore both panels (F)",
            Tool::Overview => "Overview of this folder",
            Tool::SwitchView => crate::deskview::switch_look(self.view.other()).2,
            Tool::BrowseFolder(i) => {
                return self
                    .rows
                    .get(i)
                    .map_or_else(String::new, |r| format!("Open folder {}", r.text));
            }
            Tool::BrowseMore => "See all folders in the project sidebar",
            Tool::FindWindow => "Search all windows in this project",
            Tool::ChooseProject => "Open an Origin project",
            Tool::Report => "Project Report (W)",
            Tool::GraphReport => "See what was read from this graph",
            Tool::Slider => "Drag between drawing and preview",
            Tool::SideBySide => "Show both images",
            Tool::BackToFigure => "Back to Figure (G)",
            Tool::FocusPage => "Focus on the active window",
            Tool::ReturnGraph => "Return to the selected point (G)",
            Tool::Page(Page::Figure) => "Figure (G)",
            Tool::Page(Page::Source) if !self.tool_enabled(tool) => {
                "No linked worksheet was found for this graph."
            }
            Tool::Page(Page::Source) => "Show source worksheet (S)",
            Tool::Page(Page::Compare) if !self.tool_enabled(tool) => {
                "No comparable Origin preview was stored in this file."
            }
            Tool::Page(Page::Compare) => "Compare with the saved Origin preview (C)",
            Tool::Undo => {
                return self
                    .history
                    .undo_label()
                    .map_or_else(|| "Undo".into(), |s| format!("Undo {s}"));
            }
            Tool::Redo => {
                return self
                    .history
                    .redo_label()
                    .map_or_else(|| "Redo".into(), |s| format!("Redo {s}"));
            }
            Tool::Save if self.save.doc.is_none() => "This window has no project file.",
            Tool::Save if self.saving() => "A project save is in progress.",
            Tool::Save => "Save project",
            Tool::Export if !self.graph_page_ready() => "Only an Exodus drawing can be exported.",
            Tool::Export => "Export the Exodus drawing",
            Tool::ZoomIn => "Zoom in (+)",
            Tool::Fit => "Fit page (0)",
            Tool::ZoomOut => "Zoom out (−)",
            Tool::Help => "Guide and keyboard shortcuts (?)",
            Tool::Appearance => "Switch appearance (D)",
            Tool::Dismiss => {
                if let Some((text, ..)) = self.notification() {
                    return format!("{text} · Dismiss this message");
                }
                "Dismiss this message"
            }
            Tool::CloseDrawer => "Close panel (Esc)",
        }
        .into()
    }

    pub fn tool_enabled(&self, tool: Tool) -> bool {
        match tool {
            Tool::Undo => self.history.undo_label().is_some() || self.field().is_some(),
            Tool::Redo => self.history.redo_label().is_some() && self.field().is_none(),
            Tool::Save => self.save.doc.is_some() && !self.saving(),
            Tool::Export => self.graph_page_ready(),
            Tool::ZoomOut => self
                .focused_graph()
                .is_some_and(|t| self.zooms.contains_key(&(self.ws.focus, t))),
            Tool::Page(Page::Source) => self
                .focused_graph()
                .and_then(|t| self.active_trace(t)?.pair.ok())
                .is_some(),
            Tool::Page(Page::Compare) => self
                .focused_graph()
                .is_some_and(|t| self.can_compare_origin(t)),
            _ => true,
        }
    }

    pub(crate) fn heading_text(&self) -> (String, String) {
        if self.show_warnings {
            return ("Project Report".to_owned(), self.file.clone());
        }
        if self.single()
            && let Some(t) = self.ws.focused().current()
        {
            return self.row_labels(t);
        }
        let folder = self
            .folder_names(&self.folder)
            .and_then(|mut v| v.pop())
            .unwrap_or_else(|| self.file.clone());
        let n = self
            .ws
            .shown()
            .iter()
            .filter(|id| self.ws.panes.get(id).is_some_and(|p| p.current().is_some()))
            .count();
        let children = if n == 0 {
            self.rows
                .iter()
                .filter(|r| {
                    !r.is_window
                        && r.path.len() == self.folder.len() + 1
                        && r.path.starts_with(&self.folder)
                })
                .count()
        } else {
            0
        };
        (
            folder,
            if children > 0 {
                crate::draw::plural(children, "folder", "folders")
            } else {
                let away = self.ws.desk.as_ref().map_or(0, |d| d.minimized.len());
                let shown = crate::draw::plural(n, "window", "windows");
                match away {
                    0 => shown,
                    _ => format!("{shown}, {away} minimized"),
                }
            },
        )
    }

    pub fn control_wash(&self, p: &mut Painter<'_>, tool: Tool, r: Rect, rad: f64) {
        if self.hover == Hover::Tool(tool) {
            p.round(r, rad, Some(with_alpha(p.th.text, 0.065)), None);
        }
    }

    pub fn title_strip(&self, p: &mut Painter<'_>, ch: &Chrome) {
        let t = p.th;
        let mut bar = self.toolbar(ch);
        if let Some(zoom) = &mut bar.zoom {
            let body = self.drawn_center();
            let parts = self.drawn_figure_parts(
                body,
                self.graph_has_tabs(),
                self.page_mode() == Page::Source,
            );
            let at = self.zoom_center(body, &parts);
            let dx = at.x - mid(*zoom).x;
            let dy = at.y - mid(*zoom).y;
            zoom.x += dx;
            zoom.y += dy;
            for (tool, b) in &mut bar.tools {
                if matches!(tool, Tool::ZoomIn | Tool::Fit | Tool::ZoomOut | Tool::Quiet) {
                    b.x += dx;
                    b.y += dy;
                }
            }
        }
        let cy = self.toolbar_y(ch);
        if self.preview && crate::platform::INSET_WINDOW_BUTTONS {
            for (i, c) in [0xff5f57, 0xfebc2e, 0x28c840].iter().enumerate() {
                p.circle(
                    Point {
                        x: 20. + i as f64 * 20.,
                        y: 14.,
                    },
                    6.,
                    Some(hex(*c)),
                    None,
                );
            }
            if self.edited() {
                p.circle(Point { x: 20., y: 14. }, 2.5, Some(hex(0x8c1a10)), None)
            }
        }
        if let Some(r) = bar.title {
            let (title, subtitle) = self.heading_text();
            let compact = r.width < 130. || self.size.width < 560.;
            let big = p.fit_run(
                sans(&title, if compact { 14. } else { 19. }, true, t.text),
                r.width - 2.,
            );
            p.runs(
                r.x,
                if compact || subtitle.is_empty() {
                    cy
                } else {
                    cy - 9.
                },
                vec![big],
                HAlign::Left,
            );
            if !compact && !subtitle.is_empty() {
                p.runs(
                    r.x,
                    cy + 11.,
                    vec![p.fit_run(sans(&subtitle, 12., false, t.muted), r.width - 4.)],
                    HAlign::Left,
                );
            }
        }
        let chip = |p: &mut Painter<'_>, r: Rect| {
            p.lift(r, r.height / 2., false);
            p.round(
                r,
                r.height / 2.,
                Some(t.chrome),
                Some(with_alpha(t.line, 0.74)),
            );
        };
        if let Some(r) = bar.views {
            p.round(
                r,
                r.height / 2.,
                Some(t.well),
                Some(with_alpha(t.line, 0.68)),
            );
        }
        if let Some(v) = bar.views {
            let i = self.motion.slides.shown_or(
                &crate::animate::Slide::View,
                crate::transitions::index(self.page_mode()),
            );
            let step = (v.width - 6.).max(0.) / 3.;
            let thumb = rect(v.x + 3. + step * i, v.y + 3., step, v.height - 6.);
            p.lift(thumb, thumb.height / 2., false);
            p.round(thumb, thumb.height / 2., Some(t.raised), None);
        }
        if let Some(r) = bar.history {
            chip(p, r);
        }
        if let Some(r) = bar.zoom {
            chip(p, r);
            if r.width > 150. {
                p.vline(r.x + r.width - 40., r.y + 10., r.y + r.height - 10., t.line);
            }
        }
        for (tool, r) in bar.tools {
            let at = mid(r);
            let (x, y) = (at.x, at.y);
            let enabled = self.tool_enabled(tool);
            let over = self.hover == Hover::Tool(tool);
            let mut ink = if enabled {
                t.text
            } else {
                with_alpha(t.muted, 0.48)
            };
            let mut label = String::new();
            let mut size = 19.;
            let mut bold = false;
            let mut icon = match tool {
                Tool::Project => Symbol::Project,
                Tool::Inspector => Symbol::Inspector,
                Tool::Menu => Symbol::Menu,
                Tool::Undo => Symbol::Undo,
                Tool::Redo => Symbol::Redo,
                Tool::Page(page) => {
                    let selected = self.page_mode() == page;
                    if selected {
                        bold = true;
                    } else if enabled {
                        ink = t.muted
                    }
                    let (name, symbol) = match page {
                        Page::Figure => ("Figure", Symbol::Graph),
                        Page::Source => ("Source", Symbol::Source),
                        Page::Compare => ("Compare", Symbol::Split),
                    };
                    if r.width >= 76. {
                        label = name.into();
                        size = 16.
                    }
                    symbol
                }
                Tool::Save => {
                    if r.width > 50. {
                        label = "Save".into()
                    }
                    Symbol::Save
                }
                Tool::Export => {
                    if r.width > 50. {
                        label = "Export".into()
                    }
                    if enabled {
                        p.primary(r, over);
                        ink = Color::WHITE;
                    } else {
                        p.round(r, r.height / 2., Some(t.well), None)
                    }
                    bold = true;
                    Symbol::Export
                }
                Tool::ReturnGraph => {
                    chip(p, r);
                    if let Some(row) = self.return_graph()
                        && r.width > 65.
                    {
                        label = p
                            .fit_run(
                                sans(
                                    &format!("Back to {}", self.row_labels(row).0),
                                    13.,
                                    true,
                                    ink,
                                ),
                                r.width - 46.,
                            )
                            .text;
                        bold = true
                    }
                    Symbol::Back
                }
                Tool::FocusPage => {
                    chip(p, r);
                    if r.width > 60. {
                        let current = self
                            .ws
                            .focused()
                            .current()
                            .map(|t| self.row_labels(t).0)
                            .unwrap_or_default();
                        label = p
                            .fit_run(
                                sans(&format!("Focus on {current}"), 13., false, ink),
                                r.width - 49.,
                            )
                            .text;
                    }
                    Symbol::Graph
                }
                Tool::SwitchView => {
                    chip(p, r);
                    let (icon, name, _) = crate::deskview::switch_look(self.view.other());
                    if r.width > 60. {
                        label = name.into();
                        size = 17.;
                    }
                    icon
                }
                Tool::Quiet => {
                    if self.studio.quiet {
                        Symbol::Restore
                    } else {
                        Symbol::Focus
                    }
                }
                Tool::Fit => {
                    self.control_wash(p, tool, r, 16.);
                    let zoom = self
                        .focused_graph()
                        .and_then(|t| self.zooms.get(&(self.ws.focus, t)));
                    let label = zoom
                        .map_or_else(|| "Fit".to_string(), |z| format!("{:.0}%", z.scale * 100.));
                    p.text(x, y, &label, 13., true, ink, HAlign::Center);
                    continue;
                }
                Tool::ZoomOut => Symbol::Minus,
                Tool::ZoomIn => Symbol::Plus,
                Tool::Report => Symbol::Close,
                _ => continue,
            };
            if tool != Tool::Export {
                self.control_wash(p, tool, r, r.height / 2.);
            }
            if self.studio.quiet && tool == Tool::Quiet {
                icon = Symbol::Restore
            }
            let width = if label.is_empty() {
                0.
            } else {
                p.text_width(&label, 13., bold) + 6.
            };
            let accent = tool == Tool::Page(self.page_mode());
            p.symbol(
                icon,
                x - width / 2.,
                y,
                size,
                if accent { t.link } else { ink },
            );
            if !label.is_empty() {
                p.text(
                    x + (size + 6.) / 2.,
                    y,
                    &label,
                    13.,
                    bold,
                    ink,
                    HAlign::Center,
                )
            }
        }
    }

    fn notification(&self) -> Option<(&str, bool, f64)> {
        if let Some((s, a)) = self.flash_shown() {
            return Some((s, false, a));
        }
        self.sheet_warning
            .as_deref()
            .or(self.lost_note.as_deref())
            .or(self.status_note.as_deref())
            .map(|s| (s, true, 1.))
    }

    /// A temporary message can be in front of an independent warning.
    /// Acknowledge only what the person actually saw.
    pub fn dismiss_notice(&mut self) {
        if self.flash_shown().is_some() {
            self.flash = None;
        } else if self.sheet_warning.is_some() {
            self.sheet_warning = None;
        } else if self.lost_note.is_some() {
            self.lost_note = None;
        } else {
            self.status_note = None;
        }
    }

    pub fn toast_box(&self) -> Option<Rect> {
        let (s, _, _) = self.notification()?;
        let ch = self.chrome();
        let mut area = ch.center;
        // The user may be checking the exact cell that just changed. Keep
        // the message outside the table, including in landscape.
        if let Some(dock) = self.dock_area() {
            if self.side_dock(area) {
                area.width = (dock.x - area.x).max(0.);
            } else {
                area.height = (dock.y - area.y).max(0.);
            }
        }
        let p = Painter::new(self.theme(), &self.ui);
        let w = (p.text_width(s, 13., false) + 64.)
            .min(area.width - 24.)
            .max(0.);
        let lines =
            crate::paint::wrap_width(s, (w - 54.).max(24.), &|s| p.text_width(s, 13., false));
        let h = (lines.len() as f64 * 17. + 20.).min(area.height * 0.65);
        let mut x = mid(area).x - w / 2.;
        let mut y = area.y + area.height - h - 72.;
        if let Some(zoom) = self.toolbar(&ch).zoom {
            if h <= 46. && area.x + w + 36. < zoom.x {
                x = area.x + 20.;
                y = mid(zoom).y - h / 2.;
            } else {
                y = zoom.y - h - 10.;
            }
        }
        Some(rect(x, y.max(area.y + 4.), w, h))
    }

    pub fn notice(&self, p: &mut Painter<'_>) {
        let Some((s, warn, a)) = self.notification() else {
            return;
        };
        let Some(r) = self.toast_box() else { return };
        let t = p.th;
        let (bg, ink) = if warn {
            (t.amber, t.warn)
        } else {
            (hex(0x262730), Color::WHITE)
        };
        p.round(r, 14., Some(with_alpha(bg, a)), None);
        let ink = with_alpha(ink, a);
        p.clip(r);
        for (i, line) in crate::paint::wrap_width(s, (r.width - 54.).max(24.), &|s| {
            p.text_width(s, 13., false)
        })
        .iter()
        .enumerate()
        {
            p.text(
                r.x + 15.,
                r.y + 18.5 + 17. * i as f64,
                line,
                13.,
                false,
                ink,
                HAlign::Left,
            );
        }
        p.symbol(Symbol::Close, r.x + r.width - 19., mid(r).y, 15., ink);
        p.unclip();
    }

    fn guide_box(&self) -> Rect {
        let w = (self.size.width - 24.).clamp(0., 512.);
        let h = (self.size.height - 32.).clamp(0., 554.);
        rect(
            (self.size.width - w) / 2.,
            (self.size.height - h) / 2.,
            w,
            h,
        )
    }

    pub fn describe_guide(&self) -> String {
        match self.studio.guide_focus {
            Some(true) => "Guide. Done".into(),
            Some(false) => "Close guide".into(),
            None => {
                let mut out = "Exodus Guide.".to_string();
                for &(key, cmd) in GUIDE_COMMANDS {
                    out.push_str(&format!(" {key}. {cmd}."));
                }
                out
            }
        }
    }

    pub fn guide_event(&mut self, event: &Event) -> bool {
        if !self.studio.guide {
            return false;
        }
        let b = self.guide_box();
        let (done, close) = guide_actions(b);
        self.studio.reading.measure(
            (b.height - 140.).max(0.),
            GUIDE_ROW * GUIDE_COMMANDS.len() as f64,
        );
        if self.studio.reading.scroll(event) {
            return true;
        }
        match event {
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if !contains(b, *pos) || contains(done, *pos) || contains(close, *pos) {
                    self.studio.guide = false
                }
            }
            Event::MouseMove { pos, .. } => {
                self.studio.guide_hover = Some(*pos);
                self.cursor = if contains(done, *pos) || contains(close, *pos) {
                    crate::platform::Cursor::PointingHand
                } else {
                    crate::platform::Cursor::Arrow
                }
            }
            Event::KeyDown {
                key, text, mods, ..
            } => {
                if *key == crate::textedit::KEY_TAB {
                    self.studio.guide_focus =
                        Some(self.studio.guide_focus.map_or(!mods.shift, |b| !b))
                } else if matches!(key, 53 | 36 | 49 | 76) || text == "?" {
                    self.studio.guide = false
                }
            }
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => return false,
            _ => {}
        }
        true
    }

    pub fn guide(&mut self, p: &mut Painter<'_>) {
        if !self.studio.guide {
            return;
        }
        let t = p.th;
        let r = self.guide_box();
        self.modal(p, r, 22.);
        p.text(
            r.x + 24.,
            r.y + 30.,
            "Exodus Guide",
            19.,
            true,
            t.text,
            HAlign::Left,
        );
        let (button, close) = guide_actions(r);
        let hover = self.studio.guide_hover;
        crate::sheets::close(p, close, hover.is_some_and(|pt| contains(close, pt)));
        if let Some(done) = self.studio.guide_focus {
            let b = if done { button } else { close };
            p.path(
                crate::paint::round_path(crate::paint::inset(b, -3.), b.height * 0.5 + 3.),
                None,
                Some(crate::paint::stroke(t.focus, 2.)),
            );
        }
        let count = crate::rows::counts(&self.rows);
        let text = format!(
            "{} graphs · {} books · {} notes  ·  Opened in {:.0} ms",
            count.0,
            count.1,
            count.2,
            self.read_ms.max(1.)
        );
        p.runs(
            r.x + 24.,
            r.y + 55.,
            vec![p.fit_run(sans(&text, 12., false, t.muted), r.width - 44.)],
            HAlign::Left,
        );
        let commands = GUIDE_COMMANDS;
        let step = GUIDE_ROW;
        let clip = rect(r.x + 12., r.y + 76., r.width - 18., r.height - 140.);
        let reading = &mut self.studio.reading;
        reading.measure(clip.height, step * commands.len() as f64);
        p.clip(clip);
        for (i, &(key, name)) in commands.iter().enumerate() {
            let y = clip.y + (i as f64 + 0.5) * step - reading.offset;
            let c = if r.width < 400. { 11.5 } else { 13. };
            p.hline(r.x + 24., r.x + r.width - 24., y - step / 2., t.line);
            p.runs(
                r.x + 24.,
                y,
                vec![p.fit_run(sans(name, c, false, t.text), r.width - 116.)],
                HAlign::Left,
            );
            p.text(
                r.x + r.width - 24.,
                y,
                key,
                12.,
                true,
                t.muted,
                HAlign::Right,
            )
        }
        p.unclip();
        crate::inspector::scroll_thumb(p, clip, reading.offset, reading.max);
        p.primary(button, hover.is_some_and(|pt| contains(button, pt)));
        p.text(
            mid(button).x,
            mid(button).y,
            "Done",
            13.,
            true,
            Color::WHITE,
            HAlign::Center,
        );
    }
}
