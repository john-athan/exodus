//! Drawing the window: every pixel of chrome is a scene item.

use crate::animate::Overlay;
use crate::edit::{AxisId, Field};
use crate::figure::{AxisKind, Hit, scale_name};
use crate::interact::note_lines;
use crate::layout::Slot;
use crate::layout::{self, Grid};
use crate::overlay::Look;
use crate::paint::{self, Painter, inset, mono, sans, stroke, with_alpha};
use crate::platform::Frame;
use crate::plotstyleview::InsHit;
use crate::rows::{self, Kind};
use crate::selection::Selection;
use crate::split::{Edge, PaneId};
use crate::table::{self, number};
use crate::view::{Drag, DragSrc, GridKey, Hover, PaneView, Viewer, tab_label};
use exodus_model::{Designation, PlotKind, Window};
use exodus_scene::{Color, HAlign, PathCommand, Point, Rect, Scene, TextRun};
use std::collections::BTreeSet;

const PAD: f64 = 16.0;

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn kind_glyph(k: Kind) -> &'static str {
    match k {
        Kind::Workbook => "B",
        Kind::Matrix => "M",
        Kind::Graph => "G",
        Kind::Note => "N",
        Kind::Folder => "",
    }
}

pub(crate) fn plot_kind(k: PlotKind) -> &'static str {
    match k {
        PlotKind::Line => "Line",
        PlotKind::Scatter => "Scatter",
        PlotKind::LineSymbol => "Line + symbol",
        PlotKind::Column => "Column",
        PlotKind::Bar => "Bar",
        PlotKind::Area => "Area",
        PlotKind::Box => "Box",
        PlotKind::StackedColumn => "Stacked column",
        PlotKind::ColorMap => "Colour map",
        PlotKind::StackedArea => "Stacked area",
    }
}

fn tag(d: Designation) -> &'static str {
    match d {
        Designation::X => "X",
        Designation::Y => "Y",
        Designation::Z => "Z",
        Designation::XError => "xEr",
        Designation::YError => "yEr",
        Designation::Label => "L",
        Designation::Disregard => "N",
    }
}

/// Where the title strip's text may start: right of the window buttons AppKit draws (three of
/// 12 pt, 20 pt apart from x = 14) and a gap; on Windows the buttons are in the caption above.
const TITLE_BUTTONS: f64 = crate::platform::TITLE_INSET + crate::platform::MENU_BUTTON;

/// A number as a person reads it in a field: the table's fixed format.
fn num(v: f64) -> String {
    number(v)
}

/// A path of more commands than this makes a figure heavy enough to keep its placed items.
const HEAVY_COMMANDS: usize = 20_000;
/// So does a figure of more items than this (the symbols of a scatter).
const HEAVY_ITEMS: usize = 5_000;

impl Viewer {
    pub fn paint(&mut self) -> Frame {
        // Scenes kept for the plot strip go with it.
        if self.newgraph.strip.is_none() && !self.strip_cache.is_empty() {
            self.strip_cache.clear();
        }
        let th = self.theme();
        let metrics = self.ui;
        let mut p = Painter::new(th, &metrics);
        let ch = self.chrome();
        let (w, h) = (self.size.width, self.size.height);
        // While the inspector slides, the work area as drawn follows it.
        let center = self.drawn_center();
        // The centre's ground is the divider colour; panes cover all of it but the dividers.
        p.fill(center, th.line);
        // The panes stay under the warnings panel while it fades in or out.
        if !self.show_warnings || self.motion.overlay_amount(Overlay::Warnings).is_some() {
            // A scrolled workspace's panes reach past the work area: cut at its edges.
            p.clip(center);
            self.paint_center(&mut p, center);
            // The folder shown before a switch, fading out over this one.
            self.draw_old_folder(&mut p);
            p.unclip();
        }
        self.overlay(&mut p, Overlay::Warnings, Look::Fade, |v, p| {
            if v.show_warnings {
                v.warnings_panel(p, center);
            }
        });
        self.overlay(&mut p, Overlay::Source, Look::Fade, |v, p| {
            v.draw_source_bars(p);
        });
        self.tree(&mut p, ch.tree);
        self.paint_search(&mut p, &ch);
        p.vline(
            ch.search.x + ch.search.width,
            ch.search.y,
            ch.center.y + ch.center.height,
            th.line,
        );
        if let Some(ins) = self.drawn_inspector() {
            p.vline(ins.x - 1.0, ins.y, ins.y + ins.height, th.line);
            p.clip(Rect {
                width: w - ins.x,
                ..ins
            });
            let begin = p.items.len();
            self.inspector_panel(&mut p, ins);
            self.inspector_crossfade(&mut p, begin);
            p.unclip();
        }
        self.title_strip(&mut p, ch.title);
        self.status_bar(&mut p, ch.status);
        self.draw_fit_tooltip(&mut p);
        self.draw_stat_tooltip(&mut p);
        let menu = match &self.context_menu {
            Some(m) => Look::Pop {
                about: m.at,
                from: 0.92,
                backdrop: false,
            },
            None => Look::Fade,
        };
        self.overlay(&mut p, Overlay::Menu, menu, |v, p| v.draw_context_menu(p));
        let strip = match self.strip_rects() {
            Some(rs) => Look::Pop {
                about: Point {
                    x: rs.panel.x + rs.panel.width / 2.0,
                    y: rs.panel.y + rs.panel.height / 2.0,
                },
                from: 0.98,
                backdrop: true,
            },
            None => Look::Fade,
        };
        self.overlay(&mut p, Overlay::Strip, strip, |v, p| v.draw_plot_strip(p));
        self.overlay(&mut p, Overlay::Save, Look::Sheet, |v, p| {
            v.draw_save_sheet(p);
        });
        self.overlay(&mut p, Overlay::Export, Look::Sheet, |v, p| {
            v.draw_export_sheet(p);
        });
        self.overlay(&mut p, Overlay::Import, Look::Sheet, |v, p| {
            v.draw_import_sheet(p);
        });
        // A tab or tree item being dragged with nowhere to land follows the pointer.
        if let Drag::Moving { src, at } = self.drag
            && self.drop_target(src, at).is_none()
        {
            let label = self.drag_label(src);
            self.ghost(&mut p, at.x + 14.0, at.y + 10.0, &label, false);
        }
        self.reveal = false;
        self.motion.drawn = true;
        Frame {
            scene: Scene {
                width: w,
                height: h,
                background: Some(th.win),
                items: p.items,
            },
            document: p.doc,
        }
    }

    /// The panes of the work area as they are on screen, the panes that are closing, what a
    /// drag would drop, and the scroll bar.
    pub fn paint_center(&mut self, p: &mut Painter<'_>, center: Rect) {
        let th = p.th;
        let views = self.pane_views_at(true);
        self.placed.retain(|(_, t), _| self.graphs.contains_key(t));
        let several = views.len() > 1 || self.ws.panes.len() > 1;
        // A closing pane collapses into the pane that takes its place, blank.
        let leaving: Vec<(u32, Rect)> = self
            .motion
            .leaving
            .keys()
            .filter_map(|id| Some((*id, self.motion.leaving.shown(id)?)))
            .collect();
        for (id, r) in leaving {
            let panel = self.motion.leaving_panel.get(&id).copied().unwrap_or(false);
            p.fill(r, if panel { th.panel } else { th.backdrop });
        }
        let now = self.now();
        let mut drawn = Vec::new();
        for v in &views {
            let mut v = v.clone();
            // Tabs slide to where their strip puts them (making room for a dragged one).
            if let Some(bar) = v.parts.bar {
                for (t, r) in &mut v.tabs {
                    let off = self.motion.tab_offset((v.id, *t), r.x - bar.x, now);
                    r.x = bar.x + off;
                    drawn.push((v.id, *t));
                }
            }
            self.pane(p, &v, several);
        }
        self.motion.keep_tabs(&drawn);
        self.drop_overlay(p);
        self.workspace_scrollbar(p, center);
    }

    fn drag_label(&self, src: DragSrc) -> String {
        let row = match src {
            DragSrc::Tab { pane, idx } => self
                .ws
                .panes
                .get(&pane)
                .and_then(|p| p.tabs.get(idx).copied()),
            DragSrc::Tree { row } => Some(row),
        };
        row.map(|t| tab_label(&self.project, &self.rows[t]))
            .unwrap_or_default()
    }

    // -- title strip and status bar --------------------------------------------------------

    fn title_strip(&mut self, p: &mut Painter<'_>, a: Rect) {
        let th = p.th;
        p.fill(a, th.side);
        p.hline(a.x, a.x + a.width, a.y + a.height - 1.0, th.line);
        let cy = a.y + (a.height - 1.0) / 2.0;
        if self.preview && cfg!(target_os = "macos") {
            // On screen AppKit draws these; the offscreen render shows where they sit.
            for (i, c) in [0xFF5F57u32, 0xFEBC2E, 0x28C840].iter().enumerate() {
                let col = Color {
                    r: (c >> 16) as u8,
                    g: (c >> 8) as u8,
                    b: *c as u8,
                    a: 255,
                };
                p.circle(
                    Point {
                        x: 20.0 + i as f64 * 20.0,
                        y: cy,
                    },
                    6.0,
                    Some(col),
                    None,
                );
            }
            // AppKit marks an edited document with a dot in the close button.
            if self.edited() {
                let dot = Color {
                    r: 0x8C,
                    g: 0x1A,
                    b: 0x10,
                    a: 255,
                };
                p.circle(Point { x: 20.0, y: cy }, 2.5, Some(dot), None);
            }
        }
        if cfg!(target_arch = "wasm32") {
            // No menu bar on the web: one small button opens the application's own menu.
            let b = crate::web::menu_button(a);
            p.round(b, 6.0, Some(th.field), Some(th.line));
            for k in 0..3 {
                let y = b.y + 7.0 + f64::from(k) * 5.0;
                p.hline(b.x + 7.0, b.x + b.width - 7.0, y, th.text);
            }
        }
        // The views on screen: a maximized pane hides the others.
        let n = self.ws.shown().len();
        // The folder on show, unless it is the root (the project itself).
        let folder = self
            .folder_names(&self.folder)
            .and_then(|v| v.last().cloned())
            .map(|f| format!("  \u{b7}  {f}"))
            .unwrap_or_default();
        let sub = if n > 1 {
            format!("{folder}  \u{b7}  {} views", n)
        } else {
            self.ws
                .focused()
                .current()
                .map(|t| {
                    format!(
                        "{folder}  \u{b7}  {}",
                        tab_label(&self.project, &self.rows[t])
                    )
                })
                .unwrap_or(folder)
        };
        // Unsaved sheet changes: "Edited" after the name, as AppKit titles an edited document.
        let mut title = vec![sans(&self.file, 13.0, true, th.text)];
        if self.edited() {
            title.push(sans("  Edited", 13.0, false, th.muted));
        }
        title.push(sans(&sub, 13.0, false, th.muted));
        // Zoom of the focused figure, as the page is shown now.
        let zoom = self.focused_zoom();
        self.zoom_pill = None;
        // The title keeps clear of the window buttons on the left and the zoom pill on the
        // right: centred on the window while it fits, else in the room between, shortened
        // from its end (the view, then "Edited", then the file name with an ellipsis).
        let pill_w = zoom.map_or(0.0, |z| {
            p.text_width(&format!("{:.0} %", z * 100.0), 12.0, false) + 20.0 + 12.0
        });
        let left = a.x + TITLE_BUTTONS;
        let right = a.x + a.width - 14.0 - pill_w;
        let room = (right - left).max(0.0);
        let width = |p: &Painter<'_>, t: &[TextRun]| t.iter().map(|r| p.width(r)).sum::<f64>();
        while title.len() > 1 && width(p, &title) > room {
            title.pop();
        }
        if width(p, &title) > room {
            let first = title.remove(0);
            title = vec![p.fit_run(first, room)];
        }
        let w = width(p, &title);
        let x = (a.x + a.width / 2.0 - w / 2.0).clamp(left, (right - w).max(left));
        if room > 0.0 {
            p.runs(x, cy, title, HAlign::Left);
        }
        if let Some(z) = zoom {
            let s = format!("{:.0} %", z * 100.0);
            let tw = p.text_width(&s, 12.0, false);
            let pill = r(a.x + a.width - 14.0 - tw - 20.0, cy - 11.0, tw + 20.0, 22.0);
            self.zoom_pill = Some(pill);
            p.round(pill, 6.0, Some(th.field), Some(th.line));
            p.text(
                pill.x + pill.width / 2.0,
                cy,
                &s,
                12.0,
                false,
                th.text,
                HAlign::Center,
            );
        }
    }

    fn focused_zoom(&mut self) -> Option<f64> {
        let views = self.pane_views();
        let v = views.iter().find(|v| v.focused)?;
        let t = v.tab?;
        self.placement(v.id, t, v.parts.body).map(|pl| pl.scale)
    }

    fn status_bar(&self, p: &mut Painter<'_>, a: Rect) {
        let th = p.th;
        p.fill(a, th.side);
        p.hline(a.x, a.x + a.width, a.y, th.line);
        let cy = a.y + a.height / 2.0 + 0.5;
        let (g, b, n) = rows::counts(&self.rows);
        let mut lead: Vec<(String, Color)> = Vec::new();
        if let Some(n) = &self.status_note {
            lead.push((n.clone(), th.warn));
        }
        if let Some((f, a)) = self.flash_shown() {
            lead.push((f.to_string(), with_alpha(th.text, a)));
        }
        if let Some(w) = &self.lost_note {
            lead.push((w.clone(), th.warn));
        }
        if let Some(w) = &self.sheet_warning {
            lead.push((w.clone(), th.warn));
        }
        let mut parts = vec![
            format!("Read in {:.0} ms", self.read_ms.max(1.0)),
            [
                plural(g, "graph", "graphs"),
                plural(b, "book", "books"),
                plural(n, "note", "notes"),
            ]
            .join(" \u{b7} "),
        ];
        if self.ws.panes.len() > 1 {
            parts.push(
                concat!(
                    crate::platform::keys!("\\"),
                    " split \u{b7} ",
                    crate::platform::keys!(opt "arrows"),
                    " move between views \u{b7} double-click a tab to maximize"
                )
                .to_string(),
            );
        } else {
            parts.push(
                concat!(
                    crate::platform::keys!("\\"),
                    " split \u{b7} drag a tab or item to a pane edge"
                )
                .to_string(),
            );
        }
        let mut x = a.x + 14.0;
        let warn_n = self.warning_lines().len();
        let warn = if warn_n == 0 {
            "No warnings".to_string()
        } else {
            plural(warn_n, "warning", "warnings")
        };
        let ww = p.text_width(&warn, 11.0, warn_n > 0);
        let limit = a.x + a.width - 14.0 - ww - 24.0;
        let all = lead
            .into_iter()
            .chain(parts.into_iter().map(|s| (s, th.muted)));
        for (s, col) in all {
            let run = p.fit_run(sans(&s, 11.0, false, col), limit - x);
            let w = p.width(&run);
            p.runs(x, cy, vec![run], HAlign::Left);
            x += w + 16.0;
            if x > limit {
                break;
            }
        }
        let col = if warn_n == 0 { th.muted } else { th.warn };
        let wx = a.x + a.width - 14.0;
        if warn_n > 0 {
            p.circle(
                Point {
                    x: wx - ww - 9.0,
                    y: cy,
                },
                3.0,
                Some(col),
                None,
            );
        }
        p.text(wx, cy, &warn, 11.0, warn_n > 0, col, HAlign::Right);
    }

    // -- project tree ------------------------------------------------------------------------

    fn tree(&mut self, p: &mut Painter<'_>, a: Rect) {
        let th = p.th;
        p.fill(a, th.side);
        let vis = self.visible_rows();
        let max = (layout::tree_content_h(vis.len()) - a.height).max(0.0);
        self.tree_scroll = self.tree_scroll.clamp(0.0, max);
        p.clip(a);
        // The PROJECT heading stands for the root folder, marked like a folder when shown.
        let root_on = self.folder.is_empty();
        if root_on {
            folder_mark(p, layout::tree_header(a, self.tree_scroll));
        }
        p.text(
            a.x + layout::TREE_PAD + 8.0,
            a.y + 22.0 - self.tree_scroll,
            "PROJECT",
            11.0,
            true,
            if root_on { th.accent } else { th.muted },
            HAlign::Left,
        );
        let current = self.ws.focused().current();
        let open: BTreeSet<usize> = self
            .ws
            .panes
            .values()
            .flat_map(|p| p.tabs.iter().copied())
            .collect();
        let first = ((self.tree_scroll - layout::TREE_TOP) / layout::TREE_PITCH)
            .floor()
            .max(0.0) as usize;
        for (k, &i) in vis.iter().enumerate().skip(first) {
            let rr = layout::tree_row(a, k, self.tree_scroll);
            if rr.y > a.y + a.height {
                break;
            }
            let row = &self.rows[i];
            let active = current == Some(i);
            let hovered = self.hover_amount(Hover::Tree(i));
            // The folder on show: a tint, a bar at its edge, its name in the accent.
            let shown = row.kind == Kind::Folder && row.path == self.folder;
            if active {
                p.round(rr, 6.0, Some(th.accent), None);
            } else if shown {
                folder_mark(p, rr);
            } else if self.menu_subject() == Some(i) {
                p.round(rr, 6.0, Some(with_alpha(th.text, 0.12)), None);
            } else if hovered > 0.0 {
                p.round(rr, 6.0, Some(with_alpha(th.text, 0.06 * hovered)), None);
            }
            let cy = rr.y + rr.height / 2.0;
            let fg = if active {
                th.on_accent
            } else if shown {
                th.accent
            } else {
                th.text
            };
            let glyph_fg = if active {
                th.on_accent
            } else if shown {
                th.accent
            } else {
                th.muted
            };
            let glyph = layout::tree_glyph(rr, row.depth.saturating_sub(1));
            if row.kind == Kind::Folder {
                let c = Point {
                    x: glyph.x + 9.0,
                    y: cy,
                };
                let tri = if self.collapsed.contains(&i) && !self.search_filtering() {
                    vec![
                        Point {
                            x: c.x - 2.0,
                            y: c.y - 4.0,
                        },
                        Point {
                            x: c.x + 3.0,
                            y: c.y,
                        },
                        Point {
                            x: c.x - 2.0,
                            y: c.y + 4.0,
                        },
                    ]
                } else {
                    vec![
                        Point {
                            x: c.x - 4.0,
                            y: c.y - 2.0,
                        },
                        Point {
                            x: c.x + 4.0,
                            y: c.y - 2.0,
                        },
                        Point {
                            x: c.x,
                            y: c.y + 3.0,
                        },
                    ]
                };
                p.path(
                    vec![
                        exodus_scene::PathCommand::MoveTo(tri[0]),
                        exodus_scene::PathCommand::LineTo(tri[1]),
                        exodus_scene::PathCommand::LineTo(tri[2]),
                        exodus_scene::PathCommand::Close,
                    ],
                    Some(glyph_fg),
                    None,
                );
            } else {
                if row.kind == Kind::Graph {
                    let bg = if active {
                        with_alpha(th.on_accent, 0.2)
                    } else {
                        th.soft
                    };
                    p.round(glyph, 4.0, Some(bg), None);
                }
                p.runs(
                    glyph.x + 9.0,
                    cy,
                    vec![paint::run(
                        kind_glyph(row.kind),
                        exodus_scene::FontFamily::Mono,
                        10.0,
                        true,
                        glyph_fg,
                    )],
                    HAlign::Center,
                );
            }
            let tx = glyph.x + 26.0;
            // The dot (open in another view) and the ring (not in the file yet) own the right
            // edge: a name ends in an ellipsis before them.
            let dot = !active && row.is_window && open.contains(&i);
            let reserve = if self.made_here(i) {
                layout::TREE_DOT_ZONE + layout::TREE_RING_ZONE
            } else if dot {
                layout::TREE_DOT_ZONE
            } else {
                8.0
            };
            let reserve = reserve + self.search_badge(p, rr, i, active, reserve);
            let max_w = rr.x + rr.width - reserve - tx;
            // Name strong, long name muted after it, as in the mockup's "Book1  Decay".
            let (name, label) = match rows::window(&self.project, row) {
                Some(Window::Workbook(b)) => (b.name.clone(), b.label.clone()),
                Some(Window::Matrix(m)) => (m.name.clone(), m.label.clone()),
                Some(Window::Graph(g)) => (g.name.clone(), g.label.clone()),
                Some(Window::Note(n)) => (n.name.clone(), String::new()),
                None => (row.text.clone(), String::new()),
            };
            // Windows sharing a name are told apart here as on their tabs: `Book1 #2`.
            let numbered = match rows::window(&self.project, row) {
                Some(w) => crate::view::shown_name(&self.project, w.id(), &name),
                None => name.clone(),
            };
            let name_run = p.fit_run(sans(&numbered, 13.0, active || shown, fg), max_w);
            let nw = p.width(&name_run);
            let mut runs = vec![name_run];
            if !label.trim().is_empty() && label.trim() != name.trim() && nw + 24.0 < max_w {
                let lc = if active {
                    with_alpha(th.on_accent, 0.8)
                } else {
                    th.muted
                };
                runs.push(p.fit_run(sans(&format!("  {label}"), 13.0, false, lc), max_w - nw));
            }
            p.runs(tx, cy, runs, HAlign::Left);
            // A graph made here that the Origin file does not hold yet (`plotstrip.rs`).
            self.tree_marker(p, rr, i, active);
            // A window open in a view other than the focused one gets a small mark.
            if !active && row.is_window && open.contains(&i) {
                p.circle(
                    Point {
                        x: rr.x + rr.width - 10.0,
                        y: cy,
                    },
                    2.5,
                    Some(th.accent),
                    None,
                );
            }
        }
        p.unclip();
    }

    /// Where a grid of panes taller than the work area is scrolled: an overlay bar at its
    /// right edge, its thumb as long as the share on show, to drag or click beside
    /// (`gridscroll.rs`). Nothing when it fits.
    fn workspace_scrollbar(&self, p: &mut Painter<'_>, area: Rect) {
        let max = self.ws.max_scroll(area);
        let Some(b) = crate::gridscroll::bar(area, self.ws.scroll, max) else {
            return;
        };
        let held = matches!(self.drag, Drag::GridBar { .. });
        let lane = Rect {
            x: b.thumb.x - 2.0,
            width: b.thumb.width + 4.0,
            ..b.track
        };
        p.round(lane, 6.0, Some(with_alpha(p.th.text, 0.07)), None);
        let w = b.thumb.width / 2.0;
        p.round(
            b.thumb,
            w,
            Some(with_alpha(p.th.text, if held { 0.6 } else { 0.42 })),
            None,
        );
    }

    // -- panes -----------------------------------------------------------------------------

    fn pane(&mut self, p: &mut Painter<'_>, v: &PaneView, several: bool) {
        let th = p.th;
        let kind = v.tab.map(|t| self.rows[t].kind);
        let ground = match kind {
            Some(Kind::Graph) | None => th.backdrop,
            _ => th.panel,
        };
        p.fill(v.rect, ground);
        p.clip(v.rect);
        if let Some(bar) = v.parts.bar {
            self.tab_bar(p, v, bar, ground, several);
        }
        match (kind, v.tab) {
            (Some(Kind::Graph), Some(t)) => self.figure(p, v, t),
            (Some(Kind::Note), Some(t)) if self.report_of(t).is_some() => self.draw_report(p, v, t),
            (Some(Kind::Note), Some(t)) => self.note(p, v.id, v.parts.body, t),
            (Some(_), Some(_)) => {}
            _ => {
                let b = v.parts.body;
                p.text(
                    b.x + b.width / 2.0,
                    b.y + b.height / 2.0,
                    &self.empty_pane_note(),
                    13.0,
                    false,
                    th.muted,
                    HAlign::Center,
                );
            }
        }
        if let Some((key, sheet, g)) = v.grid {
            if let Some(s) = v.parts.sheet
                && key.linked
            {
                p.hline(s.x, s.x + s.width, s.y, th.line);
            }
            self.grid(p, key, sheet, g);
        }
        p.unclip();
    }

    fn tab_bar(&self, p: &mut Painter<'_>, v: &PaneView, bar: Rect, ground: Color, several: bool) {
        let th = p.th;
        p.fill(bar, th.side);
        p.hline(bar.x, bar.x + bar.width, bar.y + bar.height - 1.0, th.line);
        let active = self.ws.panes.get(&v.id).map_or(0, |p| p.active);
        let cy = bar.y + bar.height / 2.0;
        for (i, (t, tr)) in v.tabs.iter().enumerate() {
            if v.lifted == Some(i) {
                continue;
            }
            let label = tab_label(&self.project, &self.rows[*t]);
            if i == active {
                p.fill(
                    Rect {
                        width: tr.width - 1.0,
                        ..*tr
                    },
                    ground,
                );
                if v.focused && several {
                    p.fill(r(tr.x, tr.y, tr.width - 1.0, 2.0), th.accent);
                }
            }
            p.vline(
                tr.x + tr.width - 1.0,
                tr.y,
                tr.y + tr.height - if i == active { 0.0 } else { 1.0 },
                th.line,
            );
            let hovered = self.hover_amount(Hover::Tab(v.id, i));
            let col = if i == active {
                th.text
            } else {
                crate::animview::mix(th.muted, th.text, hovered)
            };
            let run = p.fit_run(sans(&label, 13.0, i == active, col), tr.width - 20.0);
            p.runs(tr.x + 14.0, cy, vec![run], HAlign::Left);
        }
        // Right side: what is selected in this view.
        let info = match v.tab.map(|t| self.rows[t].kind) {
            Some(Kind::Graph) => {
                let t = v.tab.expect("has a tab");
                match (self.window(t), self.graphs.get(&t)) {
                    (Some(Window::Graph(g)), Some(gv)) => {
                        // Counted once per layout and selection: a million points are not
                        // walked again for every frame.
                        let mut cache = self.point_count.borrow_mut();
                        let n = match &*cache {
                            Some((serial, sel, n)) if *serial == gv.serial && *sel == self.sel => {
                                *n
                            }
                            _ => {
                                let n = self.sel.count_points(g, &gv.geom);
                                *cache = Some((gv.serial, self.sel.clone(), n));
                                n
                            }
                        };
                        (n > 0).then(|| plural(n, "point selected", "points selected"))
                    }
                    _ => None,
                }
            }
            Some(Kind::Workbook) => v.grid.as_ref().and_then(|(key, sheet, _)| {
                let t = self
                    .window(key.book)
                    .and_then(|w| table::of_window(w, *sheet))?;
                let n = self.sel.rows_of(t.book_id, &t.sheet)?.len();
                Some(plural(n, "row selected", "rows selected"))
            }),
            _ => None,
        };
        let right = match (v.badge, v.tab) {
            (Some(b), Some(t)) => {
                let on = self.linked_x.contains(&t);
                let col = if on { th.accent } else { th.muted };
                let hovered = self.hover_amount(Hover::Badge(v.id));
                if !on && hovered > 0.0 {
                    p.fill(b, with_alpha(th.text, 0.05 * hovered));
                }
                if on {
                    p.round(
                        Rect {
                            x: b.x + 3.0,
                            y: b.y + 5.0,
                            width: b.width - 6.0,
                            height: b.height - 10.0,
                        },
                        5.0,
                        Some(with_alpha(th.accent, 0.14)),
                        None,
                    );
                }
                link_icon(
                    p,
                    Point {
                        x: b.x + b.width / 2.0,
                        y: cy,
                    },
                    col,
                );
                b.x
            }
            _ => bar.x + bar.width - 12.0,
        };
        if let Some(s) = info {
            let end = v.tabs.last().map_or(bar.x, |(_, r)| r.x + r.width);
            if right - p.text_width(&s, 11.0, false) > end + 8.0 {
                p.text(right, cy, &s, 11.0, false, th.muted, HAlign::Right);
            }
        }
    }

    fn figure(&mut self, p: &mut Painter<'_>, v: &PaneView, t: usize) {
        let th = p.th;
        let body = v.parts.body;
        // While an axis range glides, the graph is drawn at the range on its way.
        let glide = self.glide_view(t);
        let Some(gv) = self.graphs.get(&t) else {
            return;
        };
        let Some(scene) = &gv.scene else {
            let msg = gv.error.clone().unwrap_or_default();
            p.text(
                body.x + 24.0,
                body.y + 28.0,
                &self
                    .origin_headline(t)
                    .unwrap_or_else(|| format!("Cannot lay out {}", self.rows[t].text)),
                14.0,
                true,
                th.warn,
                HAlign::Left,
            );
            let cols = ((body.width - 48.0) / 6.5).max(8.0) as usize;
            for (i, line) in paint::wrap(&msg, cols).iter().enumerate() {
                p.text(
                    body.x + 24.0,
                    body.y + 52.0 + i as f64 * 18.0,
                    line,
                    12.0,
                    false,
                    th.text,
                    HAlign::Left,
                );
            }
            return;
        };
        let Some(pl) = self.placement(v.id, t, body) else {
            return;
        };
        let (scene, geom) = match &glide {
            Some((s, g)) => (s, g),
            None => (scene, &gv.geom),
        };
        let appear = self.motion.select_amount();
        p.clip(body);
        let page = r(pl.x, pl.y, gv.width * pl.scale, gv.height * pl.scale);
        p.shadow(page);
        p.fill(page, th.page);
        p.clip(page);
        // A selected plot: a wash along its line, or small rings on its points. Drawn under
        // the document, so a legend or label over the line stays readable.
        if let Selection::Plot {
            graph: g,
            layer,
            plot,
        } = self.sel
            && g == t
        {
            match geom
                .curves
                .iter()
                .find(|c| c.layer == layer && c.plot == plot)
            {
                Some(c) => p.path(
                    polyline(c.at.iter().map(|q| pl.to_screen(*q))),
                    None,
                    Some(stroke(with_alpha(th.accent, 0.45 * appear), 4.0)),
                ),
                None => {
                    let mut rings = Vec::new();
                    for q in gv
                        .geom
                        .points
                        .iter()
                        .filter(|q| q.layer == layer && q.plot == plot)
                    {
                        rings.extend(paint::circle_path(pl.to_screen(q.at), 5.0));
                    }
                    p.path(
                        rings,
                        None,
                        Some(stroke(with_alpha(th.accent, 0.8 * appear), 1.2)),
                    );
                }
            }
        }
        // A graph of many points is placed once and reused while nothing moved.
        let heavy = glide.is_none()
            && (scene.items.len() > HEAVY_ITEMS
                || scene.items.iter().any(|i| match i {
                    exodus_scene::Item::Path { commands, .. } => commands.len() > HEAVY_COMMANDS,
                    _ => false,
                }));
        if heavy {
            let key = (
                gv.serial,
                pl.scale.to_bits(),
                pl.x.to_bits(),
                pl.y.to_bits(),
            );
            let slot = (v.id, t);
            let hit = self.placed.get(&slot).is_some_and(|c| c.key == key);
            if !hit {
                let mut items = Vec::new();
                paint::place(&scene.items, pl.scale, pl.x, pl.y, &mut items);
                self.placed
                    .insert(slot, crate::view::PlacedFigure { key, items });
            }
            if let Some(c) = self.placed.get(&slot) {
                p.document_placed(&c.items);
            }
        } else {
            self.placed.remove(&(v.id, t));
            p.document(&scene.items, pl.scale, pl.x, pl.y);
        }
        p.unclip();
        p.path(
            paint::rect_path(inset(page, -0.5)),
            None,
            Some(stroke(th.page_edge, 1.0)),
        );
        self.draw_origin_badge(p, v, t);

        let Some(Window::Graph(graph)) = self.window(t) else {
            p.unclip();
            return;
        };
        self.draw_object_selection(p, &pl, t, th.accent);
        // Selected axis: a wash along it and square handles at its ends.
        if let Selection::Axis {
            graph: g,
            layer,
            kind,
        } = self.sel
            && g == t
            && let Some(ax) = geom
                .axes
                .iter()
                .find(|a| a.layer == layer && a.kind == kind)
        {
            let (a, b) = (pl.to_screen(ax.a), pl.to_screen(ax.b));
            p.line(a, b, stroke(with_alpha(th.accent, 0.55 * appear), 3.0));
            let held = match self.drag {
                Drag::Handle { end, .. } => Some(end),
                _ => None,
            };
            for (c, end) in [(a, crate::edit::End::From), (b, crate::edit::End::To)] {
                // The held handle, or the one under the pointer, grows to show it can move.
                let grow = if held == Some(end) {
                    1.0
                } else {
                    self.hover_amount(Hover::Handle(v.id, end))
                };
                let k = 4.0 + 1.5 * grow;
                let h = r(c.x - k, c.y - k, 2.0 * k, 2.0 * k);
                p.path(
                    paint::rect_path(inset(h, 0.75)),
                    Some(if held == Some(end) {
                        th.accent
                    } else {
                        th.page
                    }),
                    Some(stroke(th.accent, 1.5)),
                );
            }
        }
        // Selected points: rings.
        p.path(
            selected_rings(
                &self.sel,
                graph,
                geom,
                glide.is_none().then_some(gv.serial),
                pl,
                body,
            ),
            None,
            Some(stroke(with_alpha(th.accent, appear), 1.5)),
        );
        self.draw_marks(p, t, graph, geom, &pl);
        // Hover: a faint hint of what a click would take, fading in and out.
        let mut hints: Vec<(Hit, f64)> = self
            .motion
            .hovers()
            .filter_map(|(k, o)| match k {
                crate::animate::HoverKey::Figure(id, hit) if id == v.id => Some((hit, o)),
                _ => None,
            })
            .collect();
        if let Hover::Figure(id, hit) = self.hover
            && id == v.id
            && !hints.iter().any(|(h, _)| *h == hit)
        {
            hints.push((hit, 1.0));
        }
        if self.drag != Drag::None {
            hints.clear();
        }
        for (hit, o) in hints {
            match hit {
                Hit::Point(i) => {
                    if let Some(q) = geom.points.get(i) {
                        p.circle(
                            pl.to_screen(q.at),
                            6.0,
                            None,
                            Some(stroke(with_alpha(th.accent, 0.6 * o), 1.0)),
                        );
                    }
                }
                Hit::Axis(i) => {
                    if let Some(ax) = geom.axes.get(i) {
                        let sel = matches!(self.sel, Selection::Axis { graph: g, layer, kind } if g == t && layer == ax.layer && kind == ax.kind);
                        if !sel {
                            p.line(
                                pl.to_screen(ax.a),
                                pl.to_screen(ax.b),
                                stroke(with_alpha(th.accent, 0.3 * o), 3.0),
                            );
                        }
                    }
                }
                Hit::Plot(layer, plot) => {
                    if let Some(c) = gv
                        .geom
                        .curves
                        .iter()
                        .find(|c| c.layer == layer && c.plot == plot)
                    {
                        p.path(
                            polyline(c.at.iter().map(|q| pl.to_screen(*q))),
                            None,
                            Some(stroke(with_alpha(th.accent, 0.25 * o), 4.0)),
                        );
                    }
                }
                Hit::Nothing => {}
            }
        }
        // The zoom rectangle: an outline with corner ticks, no wash, so the data under it
        // stays readable.
        if let Drag::Zoom { pane, from, at, .. } = self.drag
            && pane == v.id
        {
            let band = r(
                from.x.min(at.x),
                from.y.min(at.y),
                (at.x - from.x).abs(),
                (at.y - from.y).abs(),
            );
            p.fill(band, with_alpha(th.accent, 0.06));
            p.path(
                paint::rect_path(inset(band, 0.5)),
                None,
                Some(stroke(th.accent, 1.5)),
            );
        }
        if let Drag::Band { pane, from, at, .. } = self.drag
            && pane == v.id
        {
            let band = r(
                from.x.min(at.x),
                from.y.min(at.y),
                (at.x - from.x).abs(),
                (at.y - from.y).abs(),
            );
            p.path(
                paint::rect_path(inset(band, 0.5)),
                Some(th.soft),
                Some(stroke(th.accent, 1.0)),
            );
        }
        // A text being typed into where it is on the page.
        if let Some(e) = self.objs.edit.clone()
            && e.pane == v.id
            && let Some(b) = self.obj_field()
        {
            p.shadow(b);
            self.edit_box(p, b, &e.edit, false);
        }
        // A title being typed into where it is on the page.
        if let Some(e) = self.editing.clone()
            && e.on_figure == Some(v.id)
            && let Some(b) = self.figure_field()
        {
            p.shadow(b);
            let err = self.refusal.as_ref().is_some_and(|r| r.axis == e.axis);
            self.edit_box(p, b, &e.edit, err);
            if let Some(rf) = self.refusal.clone().filter(|r| r.axis == e.axis) {
                let lines = note_lines(&rf.text, b.width.max(260.0));
                let nb = r(
                    b.x,
                    b.y + b.height + 6.0,
                    b.width.max(260.0),
                    lines.len() as f64 * 15.0 + 10.0,
                );
                p.round(nb, 6.0, Some(th.field), Some(th.warn));
                for (i, l) in lines.iter().enumerate() {
                    p.text(
                        nb.x + 9.0,
                        nb.y + 12.0 + i as f64 * 15.0,
                        l,
                        11.0,
                        false,
                        th.warn,
                        HAlign::Left,
                    );
                }
            }
        }
        p.unclip();
    }

    /// A field being typed into: the text, the selection, the caret, an accent ring (a warning
    /// ring while its input is refused).
    pub fn edit_box(
        &self,
        p: &mut Painter<'_>,
        b: Rect,
        e: &crate::textedit::TextEdit,
        refused: bool,
    ) {
        let th = p.th;
        let ring = if refused { th.warn } else { th.accent };
        p.round(inset(b, -3.0), 9.0, None, Some(with_alpha(ring, 0.3)));
        p.round(b, 6.0, Some(th.field), None);
        p.path(
            paint::round_path(inset(b, 0.75), 5.25),
            None,
            Some(stroke(ring, 1.5)),
        );
        let inner = b.width - 18.0;
        let shift = self.edit_scroll(e, inner);
        let x0 = b.x + 9.0 - shift;
        let cy = b.y + b.height / 2.0;
        // An input method's composition is drawn at the caret, underlined, the part it marks
        // (the clause being converted) more heavily.
        let (shown, caret, marked) = e.shown();
        let w_of = |p: &Painter<'_>, n: usize| {
            let s: String = shown.chars().take(n).collect();
            p.text_width(&s, 13.0, false)
        };
        p.clip(inset(b, 2.0));
        if let (Some((a, z)), None) = (e.selection(), &marked) {
            let (xa, xz) = (x0 + w_of(p, a), x0 + w_of(p, z));
            p.fill(r(xa, cy - 9.0, xz - xa, 18.0), with_alpha(th.accent, 0.28));
        }
        p.text(x0, cy, &shown, 13.0, false, th.text, HAlign::Left);
        if let (Some(m), Some((_, sel))) = (&marked, &e.marked) {
            let (xa, xz) = (x0 + w_of(p, m.start), x0 + w_of(p, m.end));
            p.fill(r(xa, cy + 8.0, xz - xa, 1.0), th.text);
            if sel.end > sel.start {
                let (sa, sz) = (
                    x0 + w_of(p, m.start + sel.start),
                    x0 + w_of(p, m.start + sel.end),
                );
                p.fill(r(sa, cy + 7.0, sz - sa, 2.0), th.text);
            }
        }
        if e.selection().is_none() || marked.is_some() {
            let cx = (x0 + w_of(p, caret)).round();
            p.fill(r(cx, cy - 8.0, 1.5, 16.0), th.accent);
        }
        p.unclip();
    }

    /// A note's text, wrapped to the pane and scrolled as far as its pane is.
    fn note(&mut self, p: &mut Painter<'_>, pane: PaneId, b: Rect, t: usize) {
        let th = p.th;
        let Some(Window::Note(n)) = self.window(t) else {
            return;
        };
        let room = (b.width - 2.0 * 24.0).max(40.0);
        let lines = note_wrap(&n.text, room, &|t| p.text_width(t, 13.0, false));
        // Text from 28 below the top, 19 a line, and a line's room below the last.
        let max = (28.0 + lines.len() as f64 * 19.0 - b.height).max(0.0);
        self.note_max.insert(pane, max);
        // A line the search points at: scrolled to once, and marked.
        let found = self.search_note_target(t, &lines);
        let s = self.report_scroll.entry(pane).or_insert(0.0);
        if let Some((k, true)) = found {
            *s = (28.0 + k as f64 * 19.0 - b.height / 3.0).max(0.0);
        }
        *s = s.clamp(0.0, max);
        let s = *s;
        p.clip(b);
        for (i, line) in lines.iter().enumerate() {
            let y = b.y + 28.0 + i as f64 * 19.0 - s;
            if y < b.y {
                continue;
            }
            if y > b.y + b.height {
                break;
            }
            if found.is_some_and(|(k, _)| k == i) {
                p.round(
                    r(b.x + 12.0, y - 10.0, b.width - 24.0, 20.0),
                    5.0,
                    Some(with_alpha(th.accent, 0.2)),
                    None,
                );
            }
            p.text(b.x + 24.0, y, line, 13.0, false, th.text, HAlign::Left);
        }
        p.unclip();
    }

    fn grid(&mut self, p: &mut Painter<'_>, key: GridKey, sheet: usize, g: Grid) {
        let th = p.th;
        let Some(t) = self
            .window(key.book)
            .and_then(|w| table::of_window(w, sheet))
        else {
            return;
        };
        let area = Rect {
            y: g.caption.map_or(g.head.y, |c| c.y),
            height: g.body.y + g.body.height - g.caption.map_or(g.head.y, |c| c.y),
            ..g.body
        };
        p.fill(area, th.panel);
        // Rows selected (in the grid or as points of a graph), counted without copying them.
        let picked_rows = self.sel.rows_of(t.book_id, &t.sheet);
        let n_picked = picked_rows.map_or(0, BTreeSet::len);
        let first_picked = picked_rows.and_then(|r| r.iter().next().copied());
        // Cells selected in this grid: their block, and the cell typed into.
        let cells = match self.cells_sel() {
            Some((b, s, sel)) if b == key.book && s == sheet => Some(sel),
            _ => None,
        };
        let block = cells.map(|s| s.block(t.rows, t.heads.len()));
        // Scroll, clamped, and moved to the selection when it just changed.
        let (mx, my) = g.max_scroll();
        let mut s = self.scroll.get(&key).copied().unwrap_or((0.0, 0.0));
        if self.reveal
            && let Some(first) = first_picked
        {
            s.1 = g.reveal(first, s.1);
        }
        s = (s.0.clamp(0.0, mx), s.1.clamp(0.0, my));
        self.scroll.insert(key, s);
        let (sx, sy) = s;
        let Some(win) = self.window(key.book) else {
            return;
        };

        if let Some(cap) = g.caption {
            let cy = cap.y + cap.height / 2.0;
            let mut x = cap.x + 14.0;
            let book = crate::view::shown_name(&self.project, t.book_id, &t.book);
            p.text(x, cy, &book, 13.0, true, th.text, HAlign::Left);
            x += p.text_width(&book, 13.0, true) + 14.0;
            let sub = format!("{} \u{b7} {}", t.sheet, plural(t.rows, "row", "rows"));
            p.text(x, cy, &sub, 13.0, false, th.muted, HAlign::Left);
            if n_picked > 0 {
                let s = if key.linked {
                    format!("{} selected in the graph", plural(n_picked, "row", "rows"))
                } else {
                    format!("{} selected", plural(n_picked, "row", "rows"))
                };
                p.text(
                    cap.x + cap.width - 14.0,
                    cy,
                    &s,
                    13.0,
                    false,
                    th.muted,
                    HAlign::Right,
                );
            }
            p.hline(cap.x, cap.x + cap.width, cap.y + cap.height - 1.0, th.line);
        }
        let x0 = g.body.x;
        let col_x = |c: usize| x0 + g.num_w + c as f64 * g.col_w - sx;
        let first_col = (sx / g.col_w).floor() as usize;
        let last_col = (((sx + g.body.width) / g.col_w).ceil() as usize + 1).min(g.cols);
        // Body: only the rows and columns on screen are drawn, however long the sheet.
        p.clip(g.body);
        let first = (sy / layout::GRID_ROW).floor() as usize;
        let last = (((sy + g.body.height) / layout::GRID_ROW).ceil() as usize + 1).min(g.rows);
        let marked = |row: usize| picked_rows.is_some_and(|r| r.contains(&row));
        // A selection made with the pointer appears rather than snaps.
        let appear = self.motion.select_amount();
        for row in first..last {
            let y = g.body.y + row as f64 * layout::GRID_ROW - sy;
            let rr = r(x0, y, g.body.width, layout::GRID_ROW);
            let hovered = self.hover_amount(Hover::Row(key.pane, key.linked, row));
            if marked(row) {
                p.fill(rr, with_alpha(th.soft, appear));
            } else if hovered > 0.0 {
                p.fill(rr, with_alpha(th.text, 0.04 * hovered));
            }
            let cy = y + layout::GRID_ROW / 2.0;
            for c in first_col..last_col {
                let (s, text, computed, muted) = self.shown_cell(key.book, win, sheet, c, row);
                let masked = Viewer::cell_masked(win, sheet, c, row);
                let cx = col_x(c);
                if computed {
                    crate::sheetview::draw_computed_mark(p, r(cx, y, g.col_w, layout::GRID_ROW));
                }
                if s.is_empty() {
                    continue;
                }
                // By what the cell holds, not by how its text looks: text in the proportional
                // face on the left, numbers in figures on the right.
                if text {
                    let ink = if masked {
                        th.masked
                    } else if muted {
                        th.muted
                    } else {
                        th.text
                    };
                    let run = p.fit_run(sans(&s, 12.0, false, ink), g.col_w - 24.0);
                    p.runs(cx + 12.0, cy, vec![run], HAlign::Left);
                } else {
                    let ink = if masked { th.masked } else { th.text };
                    let run = p.fit_run(mono(&s, 12.0, ink), g.col_w - 24.0);
                    p.runs(cx + g.col_w - 12.0, cy, vec![run], HAlign::Right);
                }
            }
        }
        // What an undo or redo just changed: tinted, holding, then fading.
        for (c, from, to, o) in self.cell_marks(key.book, sheet) {
            if c < first_col || c >= last_col {
                continue;
            }
            let (a, b) = (from.max(first), to.min(last));
            if a >= b {
                continue;
            }
            let top = g.body.y + a as f64 * layout::GRID_ROW - sy;
            let h = (b - a) as f64 * layout::GRID_ROW;
            p.fill(
                r(col_x(c), top, g.col_w, h),
                with_alpha(th.accent, 0.22 * o),
            );
        }
        // The selected block: a wash, an outline, and the cell typed into ringed.
        if let (Some(b), Some(sel)) = (&block, cells)
            && !b.rows.is_empty()
            && !b.cols.is_empty()
        {
            let top = g.body.y + b.rows.start as f64 * layout::GRID_ROW - sy;
            let bottom = g.body.y + b.rows.end as f64 * layout::GRID_ROW - sy;
            let (left, right) = (col_x(b.cols.start), col_x(b.cols.end));
            let top_c = top.max(g.body.y - 4.0);
            let bot_c = bottom.min(g.body.y + g.body.height + 4.0);
            if bot_c > top_c {
                let band = r(left, top_c, right - left, bot_c - top_c);
                if b.cells() > 1 {
                    p.fill(band, with_alpha(th.soft, appear));
                }
                p.path(
                    paint::rect_path(inset(r(left, top, right - left, bottom - top), 0.5)),
                    None,
                    Some(stroke(with_alpha(th.accent, appear), 1.0)),
                );
            }
            if sel.shape == crate::gridsel::Shape::Cells {
                let c = g.cell_rect(sel.cursor.row, sel.cursor.col, sx, sy);
                p.path(
                    paint::rect_path(inset(c, 1.0)),
                    None,
                    Some(stroke(th.accent, 2.0)),
                );
            }
        }
        // Row numbers stay put when the grid scrolls sideways.
        for row in first..last {
            let y = g.body.y + row as f64 * layout::GRID_ROW - sy;
            let cy = y + layout::GRID_ROW / 2.0;
            // A whole column spans every row: its row numbers stay plain.
            let in_block = block.as_ref().is_some_and(|b| b.rows.contains(&row))
                && cells.is_some_and(|c| c.shape != crate::gridsel::Shape::Columns);
            p.fill(
                r(x0, y, g.num_w, layout::GRID_ROW),
                if marked(row) || in_block {
                    blend(th.panel, th.soft)
                } else {
                    th.panel
                },
            );
            if row >= t.rows {
                // The empty row after the last, to type into.
                p.runs(
                    x0 + g.num_w - 12.0,
                    cy,
                    vec![mono("+", 12.0, with_alpha(th.muted, 0.6))],
                    HAlign::Right,
                );
                continue;
            }
            p.runs(
                x0 + g.num_w - 12.0,
                cy,
                vec![mono(
                    &(row + 1).to_string(),
                    12.0,
                    if in_block { th.accent } else { th.muted },
                )],
                HAlign::Right,
            );
        }
        p.unclip();

        // Header.
        let hd = g.head;
        p.fill(hd, th.panel);
        p.clip(hd);
        let cy = hd.y + hd.height / 2.0;
        for c in first_col..last_col {
            let Some(h) = t.heads.get(c) else { continue };
            let picked = block.as_ref().is_some_and(|b| b.cols.contains(&c));
            if picked {
                let shape_cols = cells.is_some_and(|s| s.shape == crate::gridsel::Shape::Columns);
                p.fill(
                    r(col_x(c), hd.y, g.col_w, hd.height),
                    if shape_cols {
                        th.soft
                    } else {
                        with_alpha(th.text, 0.04)
                    },
                );
            }
            let s = crate::table::head_label(h);
            let col = if picked { th.text } else { th.muted };
            let run = p.fit_run(sans(&s, 12.0, false, col), g.col_w - 24.0);
            // The header sits over its cells: text left, numbers right.
            if self.column_is_text(key.book, win, sheet, c, t.rows) {
                p.runs(col_x(c) + 12.0, cy, vec![run], HAlign::Left);
            } else {
                p.runs(col_x(c) + g.col_w - 12.0, cy, vec![run], HAlign::Right);
            }
        }
        p.unclip();
        p.hline(hd.x, hd.x + hd.width, hd.y + hd.height - 1.0, th.line);
        // More columns to the right: a fade at the edge and a thin bar under the header say so.
        if sx < mx - 0.5 {
            let edge = g.body.x + g.body.width;
            for i in 0..6 {
                let w = 4.0 * (6 - i) as f64;
                let a = 0.035 * (i + 1) as f64;
                let top = g.head.y;
                let h = g.body.y + g.body.height - top;
                p.fill(r(edge - w, top, 4.0, h), with_alpha(th.text, a));
            }
            let track = g.body.width - g.num_w;
            let thumb = (track * track / (track + mx)).max(24.0);
            let tx = g.body.x + g.num_w + (track - thumb) * (sx / mx);
            p.fill(
                r(tx, g.head.y + g.head.height - 4.0, thumb, 3.0),
                with_alpha(th.text, 0.35),
            );
        }
        self.draw_sheet_bar(p, key.book, sheet, &g);
        // A cell being typed into, over everything of the grid.
        self.draw_cell_edit(p, key, sheet, &g);
    }

    // -- drag and drop -----------------------------------------------------------------------

    fn drop_overlay(&mut self, p: &mut Painter<'_>) {
        let th = p.th;
        if matches!(self.drag, Drag::Columns { .. }) {
            self.draw_col_drop(p);
            return;
        }
        let Drag::Moving { src, at } = self.drag else {
            return;
        };
        let Some((_, edge, zone)) = self.drop_target(src, at) else {
            return;
        };
        p.fill(zone, th.soft);
        let b = 2.0;
        let edge_rect = match edge {
            Edge::Right => Some(r(zone.x, zone.y, b, zone.height)),
            Edge::Left => Some(r(zone.x + zone.width - b, zone.y, b, zone.height)),
            Edge::Bottom => Some(r(zone.x, zone.y, zone.width, b)),
            Edge::Top => Some(r(zone.x, zone.y + zone.height - b, zone.width, b)),
            Edge::Center => None,
        };
        match edge_rect {
            Some(e) => p.fill(e, th.accent),
            None => p.path(
                paint::rect_path(inset(zone, 1.0)),
                None,
                Some(stroke(th.accent, 2.0)),
            ),
        }
        let label = self.drag_label(src);
        let what = match edge {
            Edge::Left => "Drop to split left",
            Edge::Right => "Drop to split right",
            Edge::Top => "Drop to split above",
            Edge::Bottom => "Drop to split below",
            Edge::Center => "Drop to open here",
        };
        let cx = zone.x + zone.width / 2.0;
        let cy = zone.y + zone.height / 2.0;
        self.ghost(p, cx, cy - 16.0, &label, true);
        let ww = p.text_width(what, 12.0, true) + 16.0;
        p.round(
            r(cx - ww / 2.0, cy + 4.0, ww, 20.0),
            10.0,
            Some(th.field),
            None,
        );
        p.text(cx, cy + 14.0, what, 12.0, true, th.accent, HAlign::Center);
    }

    /// The pill of a dragged item: centred on (x, y), or with its left edge at x.
    fn ghost(&self, p: &mut Painter<'_>, x: f64, y: f64, label: &str, centred: bool) {
        let th = p.th;
        let w = p.text_width(label, 13.0, true) + 24.0;
        let left = if centred { x - w / 2.0 } else { x };
        let pill = r(left, y - 13.0, w, 26.0);
        p.shadow(pill);
        p.round(pill, 6.0, Some(th.field), Some(th.accent));
        p.text(left + 12.0, y, label, 13.0, true, th.text, HAlign::Left);
    }

    // -- inspector -------------------------------------------------------------------------

    fn inspector_panel(&mut self, p: &mut Painter<'_>, a: Rect) {
        self.style.hits.borrow_mut().clear();
        p.fill(a, p.th.side);
        p.clip(a);
        let mut y = a.y + PAD;
        let x = a.x + PAD;
        let w = a.width - 2.0 * PAD;
        let card = self.fit_card_top(a).is_some();
        match self.sel.clone() {
            Selection::Axis { graph, layer, kind } => {
                self.inspect_axis(p, a, AxisId { graph, layer, kind }, card)
            }
            _ if card => self.draw_card_header(p, a),
            Selection::Rows { book, sheet, rows } => {
                self.inspect_rows(p, x, &mut y, w, book, &sheet, &rows)
            }
            Selection::Cells { .. } => self.inspect_cells(p, a),
            Selection::Object {
                graph,
                layer,
                which,
            } => self.inspect_object(p, a, graph, layer, which),
            // The style tab of a plot; its fit tab is the card above.
            Selection::Plot { .. } => self.draw_plot_style(p, a),
            Selection::None => match self.ws.focused().current() {
                Some(t) => self.inspect_window(p, x, &mut y, w, t),
                None => heading(p, x, &mut y, "PROJECT", &self.file),
            },
        }
        if card {
            if matches!(self.sel, Selection::Plot { .. }) {
                self.draw_plot_tabs(p, a);
            }
            self.draw_fit_card(p, a);
        }
        p.unclip();
    }

    /// The axis inspector: every value can be typed into; a refusal is written under the row
    /// it belongs to.
    fn inspect_axis(&mut self, p: &mut Painter<'_>, ins: Rect, id: AxisId, card: bool) {
        let th = p.th;
        let (x, w) = (
            ins.x + layout::INSPECTOR_PAD,
            ins.width - 2.0 * layout::INSPECTOR_PAD,
        );
        let mut y = ins.y + layout::INSPECTOR_PAD;
        let Some(Window::Graph(g)) = self.window(id.graph) else {
            return;
        };
        let Some(axis) = self.axis_of(id).cloned() else {
            return;
        };
        let side = if id.kind == AxisKind::X {
            "Bottom \u{b7} X"
        } else {
            "Left \u{b7} Y"
        };
        let title = if g.layers.len() > 1 {
            format!("{side} \u{b7} layer {}", id.layer + 1)
        } else {
            side.to_string()
        };
        let data = exodus_plot::ProjectData::from_project(&self.project);
        let resolved = crate::figure::resolve_title(g, id.layer, &axis.title, &data);
        heading(p, x, &mut y, "AXIS", &title);
        let panel = self.axis_panel_rects(ins, id);
        let refusal = self.refusal.clone().filter(|r| r.axis == id);
        let refused = |s: Slot| refusal.as_ref().is_some_and(|r| r.slot == s);
        let editing = self
            .editing
            .clone()
            .filter(|e| e.axis == id && e.on_figure.is_none());
        for (f, label) in [
            (Field::From, "From"),
            (Field::To, "To"),
            (Field::MajorStep, "Major step"),
            (Field::MinorTicks, "Minor ticks"),
            (Field::Title, "Title"),
        ] {
            let b = panel.field(f);
            p.text(b.x, b.y - 10.0, label, 11.0, false, th.muted, HAlign::Left);
            if f == Field::Title && resolved != axis.title {
                // The field shows the title as drawn; its source is named beside the label.
                let src = p.fit_run(mono(&axis.title, 11.0, th.muted), b.width - 60.0);
                p.runs(b.x + b.width, b.y - 10.0, vec![src], HAlign::Right);
            }
            match &editing {
                Some(e) if e.field == f => {
                    self.edit_box(p, b, &e.edit, refused(Slot::Field(f)));
                }
                _ => {
                    let border = if refused(Slot::Field(f)) {
                        th.warn
                    } else {
                        th.line
                    };
                    p.round(b, 6.0, Some(th.field), Some(border));
                    let runs = if f == Field::Title {
                        let style =
                            exodus_plot::Style::new(13.0, exodus_scene::FontFamily::Sans, th.text);
                        // Sizes in the title are the page's; a field shows every run at 13.
                        exodus_plot::parse_rich_text(&resolved, &style)
                            .runs
                            .into_iter()
                            .map(|r| exodus_scene::TextRun {
                                size: 13.0,
                                color: th.text,
                                ..r
                            })
                            .collect()
                    } else {
                        let v = crate::edit::field_text(&axis, f);
                        vec![p.fit_run(sans(&v, 13.0, false, th.text), b.width - 18.0)]
                    };
                    p.clip(inset(b, 2.0));
                    p.runs(b.x + 9.0, b.y + b.height / 2.0, runs, HAlign::Left);
                    p.unclip();
                }
            }
        }
        // Scale: the three common ones as a segmented control, a rarer one as a fourth.
        let opts = Viewer::scale_options(&axis);
        let seg = panel.scale;
        let border = if refused(Slot::Scale) {
            th.warn
        } else {
            th.line
        };
        p.round(seg, 6.0, Some(th.field), Some(border));
        let sw = seg.width / opts.len() as f64;
        for (i, s) in opts.iter().enumerate() {
            let cell = r(seg.x + i as f64 * sw, seg.y, sw, seg.height);
            let on = *s == axis.scale;
            if on {
                let shape = if i == 0 {
                    left_round(cell, 6.0)
                } else if i + 1 == opts.len() {
                    right_round(cell, 6.0)
                } else {
                    paint::rect_path(cell)
                };
                p.path(shape, Some(th.accent), None);
            } else if i > 0 && opts[i - 1] != axis.scale {
                p.vline(cell.x, cell.y + 1.0, cell.y + cell.height - 1.0, th.line);
            }
            let fg = if on { th.on_accent } else { th.text };
            p.text(
                cell.x + sw / 2.0,
                seg.y + seg.height / 2.0,
                scale_name(*s),
                13.0,
                on,
                fg,
                HAlign::Center,
            );
        }
        if let (Some(rf), Some(nb)) = (&refusal, panel.note) {
            for (i, l) in note_lines(&rf.text, nb.width).iter().enumerate() {
                p.text(
                    nb.x,
                    nb.y + 8.0 + i as f64 * layout::NOTE_LINE,
                    l,
                    11.0,
                    false,
                    th.warn,
                    HAlign::Left,
                );
            }
        }
        y = self.draw_axis_format(p, ins, id) + 4.0;
        if id.kind == AxisKind::X && self.linked_x.contains(&id.graph) {
            let n = self.linked_x.len() - 1;
            p.text(
                x,
                y + 6.0,
                &format!(
                    "Range linked with {}",
                    plural(n, "other graph", "other graphs")
                ),
                12.0,
                false,
                th.accent,
                HAlign::Left,
            );
            y += 20.0;
        }
        p.hline(x, x + w, y + 2.0, th.line);
        y += 18.0;
        if card {
            return;
        }
        let hints: &[&str] = if editing.is_some() {
            &["Return applies, Tab moves on, Esc cancels."]
        } else {
            &[
                "Click a value to change it, or drag an axis end.",
                "Double-click a title on the page to type there.",
            ]
        };
        for h in hints {
            p.text(x, y + 6.0, h, 11.0, false, th.muted, HAlign::Left);
            y += 17.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn inspect_rows(
        &self,
        p: &mut Painter<'_>,
        x: f64,
        y: &mut f64,
        w: f64,
        book: exodus_model::WindowId,
        sheet: &str,
        rows: &BTreeSet<usize>,
    ) {
        let th = p.th;
        let name = self
            .row_of(book)
            .and_then(|r| self.window(r))
            .map_or(String::new(), |w| {
                crate::view::shown_name(&self.project, book, w.name())
            });
        heading(p, x, y, "POINTS", &format!("{name} \u{b7} {sheet}"));
        p.text(
            x,
            *y + 2.0,
            &format!("{} selected", plural(rows.len(), "row", "rows")),
            12.0,
            false,
            th.muted,
            HAlign::Left,
        );
        *y += 20.0;
        let Some(brow) = self.row_of(book) else {
            return;
        };
        let Some(win) = self.window(brow) else { return };
        let si = table::sheet_index(win, sheet);
        let Some(t) = table::of_window(win, si) else {
            return;
        };
        let ncols = t.heads.len().min(3);
        let num_w = 40.0;
        let cw = if ncols == 0 {
            0.0
        } else {
            (w - num_w) / ncols as f64
        };
        for (c, head) in t.heads.iter().take(ncols).enumerate() {
            let run = p.fit_run(sans(&head[0], 11.0, true, th.muted), cw - 4.0);
            p.runs(
                x + num_w + (c + 1) as f64 * cw,
                *y + 8.0,
                vec![run],
                HAlign::Right,
            );
        }
        *y += 20.0;
        p.hline(x, x + w, *y - 2.0, th.line);
        let shown = 14;
        for &row in rows.iter().take(shown) {
            let cy = *y + 10.0;
            p.runs(
                x,
                cy,
                vec![mono(&(row + 1).to_string(), 12.0, th.muted)],
                HAlign::Left,
            );
            for c in 0..ncols {
                let s = table::cell(win, si, c, row);
                let run = p.fit_run(mono(&s, 12.0, th.text), cw - 4.0);
                p.runs(
                    x + num_w + (c + 1) as f64 * cw,
                    cy,
                    vec![run],
                    HAlign::Right,
                );
            }
            *y += 20.0;
        }
        if rows.len() > shown {
            p.text(
                x,
                *y + 8.0,
                &format!("and {} more", rows.len() - shown),
                11.0,
                false,
                th.muted,
                HAlign::Left,
            );
            *y += 20.0;
        }
        *y += 10.0;
        p.hline(x, x + w, *y, th.line);
        *y += 16.0;
        p.text(
            x,
            *y,
            "Shift-click adds, drag a box to select several.",
            11.0,
            false,
            th.muted,
            HAlign::Left,
        );
    }

    fn inspect_window(&self, p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64, t: usize) {
        let th = p.th;
        match self.window(t) {
            Some(Window::Graph(g)) => {
                heading_wrapped(p, x, y, w, "GRAPH", &rows::display_name(&g.name, &g.label));
                if let Some(why) = self.not_decoded(g) {
                    kv(p, x, y, w, "Not decoded", &why);
                } else {
                    kv(
                        p,
                        x,
                        y,
                        w,
                        "Page",
                        &format!("{} x {} pt", num(g.width), num(g.height)),
                    );
                    kv(p, x, y, w, "Layers", &g.layers.len().to_string());
                }
                self.inspect_origin(p, x, y, w, t);
                for (li, l) in g.layers.iter().enumerate() {
                    *y += 8.0;
                    p.hline(x, x + w, *y, th.line);
                    *y += 14.0;
                    p.text(
                        x,
                        *y,
                        &format!("LAYER {}", li + 1),
                        11.0,
                        true,
                        th.muted,
                        HAlign::Left,
                    );
                    *y += 18.0;
                    for (name, axis, kind) in [("X", &l.x, AxisKind::X), ("Y", &l.y, AxisKind::Y)] {
                        let top = *y;
                        kv_wrap(p, x, y, w, 92.0, name, &range_text(axis));
                        self.style
                            .hits
                            .borrow_mut()
                            .push((r(x - 6.0, top, w + 12.0, *y - top), InsHit::Axis(li, kind)));
                    }
                    let data = exodus_plot::ProjectData::from_project(&self.project);
                    for (pi, pl) in l.plots.iter().enumerate().take(8) {
                        let row_top = *y;
                        let book = self.ref_label(&pl.y);
                        let src = match &pl.x {
                            Some(xr) => format!("{} vs {} \u{b7} {book}", pl.y.column, xr.column),
                            None => format!("{} \u{b7} {book}", pl.y.column),
                        };
                        kv_wrap(p, x, y, w, 92.0, plot_kind(pl.kind), &src);
                        let (note, ok) = plot_points(&data, pl);
                        let ink = if ok { th.muted } else { th.warn };
                        let nl =
                            paint::wrap_width(&note, w - 92.0, &|t| p.text_width(t, 11.0, false));
                        for (i, l) in nl.iter().enumerate() {
                            p.text(
                                x + 92.0,
                                *y + 2.0 + i as f64 * 15.0,
                                l,
                                11.0,
                                false,
                                ink,
                                HAlign::Left,
                            );
                        }
                        *y += 15.0 * nl.len() as f64 + 4.0;
                        let chosen = matches!(self.sel, Selection::Plot { graph, layer, plot: sp }
                            if graph == t && layer == li && sp == pi)
                            || self.style.group.as_ref().is_some_and(|g| {
                                g.graph == t && g.layer == li && g.others.contains(&pi)
                            });
                        let row = r(x - 6.0, row_top - 2.0, w + 12.0, *y - row_top + 2.0);
                        if chosen {
                            p.round(row, 5.0, Some(with_alpha(th.accent, 0.12)), None);
                        }
                        self.style
                            .hits
                            .borrow_mut()
                            .push((row, InsHit::Plot(li, pi)));
                    }
                    self.draw_hidden_rows(p, x, y, w, t, li);
                    if l.plots.len() > 8 {
                        kv(
                            p,
                            x,
                            y,
                            w,
                            "",
                            &format!("and {} more plots", l.plots.len() - 8),
                        );
                    }
                    if *y > self.size.height {
                        break;
                    }
                }
                *y += 10.0;
                p.text(
                    x,
                    *y,
                    "Click an axis, a plot or points to select them.",
                    11.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
            }
            Some(Window::Workbook(b)) => {
                heading_wrapped(
                    p,
                    x,
                    y,
                    w,
                    "WORKBOOK",
                    &rows::display_name(&b.name, &b.label),
                );
                // Of several sheets, the one shown is marked; a click on another shows it.
                let shown = self.sheet_for(t);
                let geo = self.sheet_row_geometry(t, w);
                for (k, s) in b.sheets.iter().enumerate() {
                    if b.sheets.len() > 1 && k == shown {
                        p.round(
                            r(
                                x - 6.0,
                                *y - 2.0,
                                w + 12.0,
                                geo.get(k).map_or(21.0, |g| g.1),
                            ),
                            4.0,
                            Some(th.soft),
                            None,
                        );
                    }
                    let rows_n = s
                        .columns
                        .iter()
                        .map(|c| match &c.data {
                            exodus_model::ColumnData::Numeric(v) => v.len(),
                            exodus_model::ColumnData::Text(v) => v.len(),
                            exodus_model::ColumnData::Mixed(v) => v.len(),
                        })
                        .max()
                        .unwrap_or(0);
                    kv_wrap(
                        p,
                        x,
                        y,
                        w,
                        crate::sheettabs::SHEET_KEY_W,
                        &s.name,
                        &format!(
                            "{} x {}",
                            plural(rows_n, "row", "rows"),
                            plural(s.columns.len(), "column", "columns")
                        ),
                    );
                }
                let sources = self.source_paths(t, None);
                if !sources.is_empty() {
                    *y += 8.0;
                    p.hline(x, x + w, *y, th.line);
                    *y += 14.0;
                    p.text(x, *y, "SOURCE", 11.0, true, th.muted, HAlign::Left);
                    *y += 18.0;
                    for (path, status) in &sources {
                        kv_wrap(p, x, y, w, 64.0, "File", path);
                        let state = match status {
                            crate::reimport::Status::Fresh => "",
                            crate::reimport::Status::Changed(_) => "changed on disk",
                            crate::reimport::Status::Missing => "missing",
                        };
                        if !state.is_empty() {
                            kv_wrap(p, x, y, w, 64.0, "State", state);
                        }
                    }
                }
                if let Some(s) = b.sheets.get(shown).or(b.sheets.first()) {
                    *y += 8.0;
                    p.hline(x, x + w, *y, th.line);
                    *y += 14.0;
                    let head = if b.sheets.len() > 1 {
                        format!("COLUMNS OF {}", s.name.to_uppercase())
                    } else {
                        "COLUMNS".to_string()
                    };
                    p.text(x, *y, &head, 11.0, true, th.muted, HAlign::Left);
                    *y += 18.0;
                    for c in s.columns.iter().take(16) {
                        let mut d = c.long_name.clone();
                        if !c.units.is_empty() {
                            d = format!("{d} \u{b7} {}", c.units);
                        }
                        kv_wrap(
                            p,
                            x,
                            y,
                            w,
                            92.0,
                            &format!("{} ({})", c.name, tag(c.designation)),
                            &d,
                        );
                    }
                }
            }
            Some(Window::Matrix(m)) => {
                heading(p, x, y, "MATRIX", &m.name);
                let shown = self.sheet_for(t);
                for (k, s) in m.sheets.iter().enumerate() {
                    if m.sheets.len() > 1 && k == shown {
                        p.round(
                            r(x - 6.0, *y - 2.0, w + 12.0, 21.0),
                            4.0,
                            Some(th.soft),
                            None,
                        );
                    }
                    kv(p, x, y, w, &s.name, &format!("{} x {}", s.rows, s.columns));
                }
            }
            Some(Window::Note(n)) => {
                heading(p, x, y, "NOTE", &n.name);
                kv(
                    p,
                    x,
                    y,
                    w,
                    "Length",
                    &plural(n.text.chars().count(), "character", "characters"),
                );
            }
            None => heading(p, x, y, "PROJECT", &self.file),
        }
    }

    // -- warnings ----------------------------------------------------------------------------

    fn warnings_panel(&mut self, p: &mut Painter<'_>, a: Rect) {
        let th = p.th;
        p.fill(a, th.panel);
        let room = (a.width - 48.0).max(60.0);
        let entries = self.warning_entries(room);
        let content = entries
            .iter()
            .map(crate::view::WarnEntry::height)
            .sum::<f64>()
            + 64.0;
        self.warn_scroll = self.warn_scroll.clamp(0.0, (content - a.height).max(0.0));
        p.clip(a);
        let y0 = a.y + 28.0 - self.warn_scroll;
        let head = if entries.is_empty() {
            "No warnings".to_string()
        } else {
            plural(entries.len(), "warning", "warnings")
        };
        p.text(a.x + 24.0, y0, &head, 15.0, true, th.text, HAlign::Left);
        p.text(
            a.x + a.width - 24.0,
            y0,
            "W or Esc closes",
            11.0,
            false,
            th.muted,
            HAlign::Right,
        );
        let mut y = y0 + 32.0;
        let pitch = crate::view::WARN_LINE;
        for e in &entries {
            if y > a.y + a.height {
                break;
            }
            let mut ly = y;
            if !e.subject.is_empty() {
                // A name that is a window is a link: accent, and a click shows it.
                let ink = if e.target.is_some() {
                    th.accent
                } else {
                    th.text
                };
                p.runs(
                    a.x + 24.0,
                    ly,
                    vec![mono(&e.subject, 11.0, ink)],
                    HAlign::Left,
                );
                if e.target.is_some() {
                    let w = p.width(&mono(&e.subject, 11.0, ink));
                    p.hline(a.x + 24.0, a.x + 24.0 + w, ly + 7.0, with_alpha(ink, 0.6));
                }
                ly += pitch;
            }
            for l in &e.body {
                p.runs(a.x + 24.0, ly, vec![mono(l, 11.0, th.text)], HAlign::Left);
                ly += pitch;
            }
            if let Some(o) = &e.offset {
                p.runs(
                    a.x + 24.0,
                    ly,
                    vec![mono(&format!("offset {o}"), 10.0, th.muted)],
                    HAlign::Left,
                );
            }
            y += e.height();
        }
        p.unclip();
    }
}

/// The mark of the folder on show: a faint accent tint and a short accent bar at the left.
fn folder_mark(p: &mut Painter<'_>, row: Rect) {
    let th = p.th;
    p.round(row, 6.0, Some(with_alpha(th.accent, 0.12)), None);
    p.round(
        r(row.x + 1.0, row.y + 6.0, 3.0, row.height - 12.0),
        1.5,
        Some(th.accent),
        None,
    );
}

fn blend(base: Color, over: Color) -> Color {
    let a = f64::from(over.a) / 255.0;
    let mix = |b: u8, o: u8| (f64::from(b) * (1.0 - a) + f64::from(o) * a).round() as u8;
    Color {
        r: mix(base.r, over.r),
        g: mix(base.g, over.g),
        b: mix(base.b, over.b),
        a: base.a,
    }
}

/// A cell of a two-cell control: rounded on its outer side.
pub fn half_round(c: Rect, k: f64, left: bool) -> Vec<exodus_scene::PathCommand> {
    corner_path(c, k, left)
}

fn left_round(c: Rect, k: f64) -> Vec<exodus_scene::PathCommand> {
    corner_path(c, k, true)
}

fn right_round(c: Rect, k: f64) -> Vec<exodus_scene::PathCommand> {
    corner_path(c, k, false)
}

/// A rectangle rounded on its left or right side only, for the ends of a segmented control.
fn corner_path(c: Rect, k: f64, left: bool) -> Vec<exodus_scene::PathCommand> {
    use exodus_scene::PathCommand::{Close, CubicTo, LineTo, MoveTo};
    let q = k * 0.552_284_749_8;
    let (x0, y0, x1, y1) = (c.x, c.y, c.x + c.width, c.y + c.height);
    let p = |x: f64, y: f64| Point { x, y };
    if left {
        vec![
            MoveTo(p(x0 + k, y0)),
            LineTo(p(x1, y0)),
            LineTo(p(x1, y1)),
            LineTo(p(x0 + k, y1)),
            CubicTo(p(x0 + k - q, y1), p(x0, y1 - k + q), p(x0, y1 - k)),
            LineTo(p(x0, y0 + k)),
            CubicTo(p(x0, y0 + k - q), p(x0 + k - q, y0), p(x0 + k, y0)),
            Close,
        ]
    } else {
        vec![
            MoveTo(p(x0, y0)),
            LineTo(p(x1 - k, y0)),
            CubicTo(p(x1 - k + q, y0), p(x1, y0 + k - q), p(x1, y0 + k)),
            LineTo(p(x1, y1 - k)),
            CubicTo(p(x1, y1 - k + q), p(x1 - k + q, y1), p(x1 - k, y1)),
            LineTo(p(x0, y1)),
            Close,
        ]
    }
}

/// What [`selected_rings`] last made, and from what: frames at rest ask again and again.
struct RingCache {
    sel: Selection,
    /// Graph symbol sizes, points (a hash of them), placement and view.
    key: (Vec<u64>, u64, [u64; 7]),
    rings: Vec<PathCommand>,
}

thread_local! {
    static RINGS: std::cell::RefCell<Option<RingCache>> = const { std::cell::RefCell::new(None) };
}

/// Rings around the selected points of `geom` that can show in `view` (screen points). A ring
/// is 7 pt or more across, so one whose centre falls in the same half-point cell as a ring
/// already made, at the same radius, would look the same and is left out; rings wholly outside
/// `view` are clipped away and left out too. A selection of 10^6 rows then gives at most one
/// ring per half point of the pane, not 10^6 rings. The last answer is kept: a frame at rest
/// checks that nothing changed (a hash of the points and a comparison of the selection) and
/// reuses it instead of looking every point up in the selection again.
fn selected_rings(
    sel: &Selection,
    graph: &exodus_model::Graph,
    geom: &crate::figure::FigureGeom,
    geom_serial: Option<u64>,
    pl: crate::figure::Placement,
    view: Rect,
) -> Vec<PathCommand> {
    if !matches!(sel, Selection::Rows { .. } | Selection::Cells { .. }) {
        return Vec::new();
    }
    let sizes: Vec<u64> = graph
        .layers
        .iter()
        .flat_map(|l| l.plots.iter().map(|p| p.style.symbol_size.to_bits()))
        .collect();
    // The points of a layout never change under their serial number, so a frame at rest does
    // not hash a million of them; geometry made on the way (a glide) has none and is hashed.
    let mut h = std::hash::DefaultHasher::new();
    match geom_serial {
        Some(n) => std::hash::Hash::hash(&n, &mut h),
        None => {
            for q in &geom.points {
                use std::hash::Hash;
                (q.layer, q.plot, q.row, q.at.x.to_bits(), q.at.y.to_bits()).hash(&mut h);
            }
        }
    }
    let placed = [
        pl.scale,
        pl.x,
        pl.y,
        view.x,
        view.y,
        view.width,
        view.height,
    ]
    .map(f64::to_bits);
    let key = (sizes, std::hash::Hasher::finish(&h), placed);
    let hit = RINGS.with_borrow(|c| {
        c.as_ref()
            .filter(|c| c.key == key && c.sel == *sel)
            .map(|c| c.rings.clone())
    });
    if let Some(rings) = hit {
        return rings;
    }
    let rings = make_rings(sel, graph, geom, pl, view);
    RINGS.set(Some(RingCache {
        sel: sel.clone(),
        key,
        rings: rings.clone(),
    }));
    rings
}

fn make_rings(
    sel: &Selection,
    graph: &exodus_model::Graph,
    geom: &crate::figure::FigureGeom,
    pl: crate::figure::Placement,
    view: Rect,
) -> Vec<PathCommand> {
    const CELL: f64 = 0.5;
    let mut rings = Vec::new();
    // Cells already ringed, one bitmap per radius over `view` grown by that radius.
    let mut seen: Vec<(f64, usize, Vec<u64>)> = Vec::new();
    for q in &geom.points {
        if !sel.has_point(graph, q.layer, q.plot, q.row) {
            continue;
        }
        // Around the symbol as drawn, whatever the zoom.
        let size = graph.layers[q.layer].plots[q.plot].style.symbol_size;
        let size = if size > 0.0 { size } else { 6.0 };
        let rad = (size * pl.scale / 2.0 + 4.0).max(7.0);
        let c = pl.to_screen(q.at);
        let (x, y) = (c.x - view.x + rad, c.y - view.y + rad);
        let (w, h) = (view.width + 2.0 * rad, view.height + 2.0 * rad);
        if !(x >= 0.0 && y >= 0.0 && x < w && y < h) {
            continue;
        }
        let cols = (w / CELL).ceil() as usize;
        let k = match seen.iter().position(|s| s.0 == rad) {
            Some(k) => k,
            None => {
                let cells = cols * (h / CELL).ceil() as usize;
                seen.push((rad, cols, vec![0; cells.div_ceil(64)]));
                seen.len() - 1
            }
        };
        let (_, cols, bits) = &mut seen[k];
        let i = (y / CELL) as usize * *cols + (x / CELL) as usize;
        let (word, bit) = (i / 64, 1_u64 << (i % 64));
        if bits[word] & bit == 0 {
            bits[word] |= bit;
            rings.extend(paint::circle_path(c, rad));
        }
    }
    rings
}

/// A path through `pts`.
fn polyline(pts: impl Iterator<Item = Point>) -> Vec<PathCommand> {
    pts.enumerate()
        .map(|(i, q)| {
            if i == 0 {
                PathCommand::MoveTo(q)
            } else {
                PathCommand::LineTo(q)
            }
        })
        .collect()
}

/// Small capitals caption and a title under it.
pub(crate) fn heading(p: &mut Painter<'_>, x: f64, y: &mut f64, caption: &str, title: &str) {
    let th = p.th;
    p.text(x, *y + 6.0, caption, 11.0, true, th.muted, HAlign::Left);
    let run = p.fit_run(sans(title, 15.0, true, th.text), 268.0);
    p.runs(x, *y + 25.0, vec![run], HAlign::Left);
    *y += 48.0;
}

/// Caption and a title that wraps to the inspector's width instead of ending in an ellipsis.
fn heading_wrapped(p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64, caption: &str, title: &str) {
    let th = p.th;
    p.text(x, *y + 6.0, caption, 11.0, true, th.muted, HAlign::Left);
    let lines = paint::wrap_width(title, w, &|t| p.text_width(t, 15.0, true));
    for (i, l) in lines.iter().enumerate() {
        p.text(
            x,
            *y + 25.0 + i as f64 * 19.0,
            l,
            15.0,
            true,
            th.text,
            HAlign::Left,
        );
    }
    *y += 48.0 + 19.0 * lines.len().saturating_sub(1) as f64;
}

/// A note's text in lines no wider than `room` as `measure` (13 pt) says: wrapped by measured
/// width, not by a count of characters; tabs become spaces and a stored carriage return is no
/// character.
pub(crate) fn note_wrap(text: &str, room: f64, measure: &dyn Fn(&str) -> f64) -> Vec<String> {
    let text = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ");
    paint::wrap_width(&text, room, measure)
}

/// A key and value that wrap inside their columns (`kw` wide for the key) instead of being cut.
fn kv_wrap(p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64, kw: f64, k: &str, v: &str) {
    let th = p.th;
    let kl = paint::wrap_width(k, kw - 6.0, &|t| p.text_width(t, 12.0, false));
    let vl = paint::wrap_width(v, w - kw, &|t| p.text_width(t, 12.0, false));
    for (i, l) in kl.iter().enumerate() {
        p.text(
            x,
            *y + 8.0 + i as f64 * 16.0,
            l,
            12.0,
            false,
            th.muted,
            HAlign::Left,
        );
    }
    for (i, l) in vl.iter().enumerate() {
        p.text(
            x + kw,
            *y + 8.0 + i as f64 * 16.0,
            l,
            12.0,
            false,
            th.text,
            HAlign::Left,
        );
    }
    *y += wrap_rows_height(kl.len().max(vl.len()));
}

/// The height of a key and value row of `lines` lines.
pub(crate) fn wrap_rows_height(lines: usize) -> f64 {
    16.0 * lines.max(1) as f64 + 5.0
}

/// A line of a graph's range: low to high, with "reversed" when the axis stores it high to low.
pub(crate) fn range_text(a: &exodus_model::Axis) -> String {
    let (lo, hi) = if a.from <= a.to {
        (a.from, a.to)
    } else {
        (a.to, a.from)
    };
    let rev = if a.from > a.to {
        " \u{b7} reversed"
    } else {
        ""
    };
    format!(
        "{} to {} \u{b7} {}{rev}",
        num(lo),
        num(hi),
        scale_name(a.scale)
    )
}

/// How many points a plot draws, or why it draws none; the bool is false for the latter.
pub(crate) fn plot_points(
    data: &exodus_plot::ProjectData<'_>,
    pl: &exodus_model::Plot,
) -> (String, bool) {
    use exodus_model::is_missing;
    use exodus_plot::DataSource;
    if let Some(f) = &pl.function {
        let n =
            f.x.iter()
                .zip(&f.y)
                .filter(|(a, b)| !is_missing(**a) && !is_missing(**b))
                .count();
        return (
            format!("{} drawn (function)", plural(n, "point", "points")),
            n > 0,
        );
    }
    let range = |v: &[f64]| -> Vec<f64> {
        match pl.rows {
            Some((a, b)) => v
                .iter()
                .skip(a)
                .take(b.saturating_sub(a))
                .copied()
                .collect(),
            None => v.to_vec(),
        }
    };
    let why = |c: &exodus_model::ColumnRef, what: &str| -> String {
        if data.texts(c).is_some() {
            format!("{what} column {} is text", c.column)
        } else {
            format!(
                "{what} column {} cannot be found: unresolved link",
                c.column
            )
        }
    };
    let Some(yv) = data.values(&pl.y) else {
        return (format!("nothing drawn: {}", why(&pl.y, "Y")), false);
    };
    let ys = range(&yv);
    let xs = match &pl.x {
        Some(xr) => match data.values(xr) {
            Some(v) => Some(range(&v)),
            None => return (format!("nothing drawn: {}", why(xr, "X")), false),
        },
        None => None,
    };
    let ok = |v: f64| !is_missing(v) && v.is_finite();
    if yv.is_empty() || ys.is_empty() {
        return ("nothing drawn: the column is empty".to_string(), false);
    }
    // A row masked in the x or y column is drawn red and left out of lines: counted apart.
    let start = pl.rows.map_or(0, |(a, _)| a);
    let ymask = data.mask(&pl.y).cloned().unwrap_or_default();
    let xmask =
        pl.x.as_ref()
            .and_then(|r| data.mask(r))
            .cloned()
            .unwrap_or_default();
    let is_masked = |i: usize| ymask.contains(start + i) || xmask.contains(start + i);
    let drawn: Vec<(usize, bool)> = match &xs {
        Some(x) => ys
            .iter()
            .zip(x)
            .enumerate()
            .filter(|(_, (y, x))| ok(**y) && ok(**x))
            .map(|(i, _)| (i, is_masked(i)))
            .collect(),
        None => ys
            .iter()
            .enumerate()
            .filter(|(_, y)| ok(**y))
            .map(|(i, _)| (i, is_masked(i)))
            .collect(),
    };
    let masked = drawn.iter().filter(|(_, m)| *m).count();
    let n = drawn.len() - masked;
    if n == 0 {
        let reason = if masked > 0 {
            "every point is masked"
        } else if ys.iter().all(|y| !ok(*y)) {
            "every Y value is missing"
        } else {
            "no row has both X and Y"
        };
        return (format!("nothing drawn: {reason}"), false);
    }
    let note = if masked > 0 {
        format!(", {masked} masked (red)")
    } else {
        String::new()
    };
    (
        format!("{} drawn{note}", plural(n, "point", "points")),
        true,
    )
}

/// Two chain links on a diagonal, the mockup's link glyph, centred on `c`.
fn link_icon(p: &mut Painter<'_>, c: Point, col: Color) {
    let (sn, cs) = (-45f64).to_radians().sin_cos();
    for off in [-2.4, 2.4] {
        let shape = paint::round_path(r(-4.2 + off, -2.4, 8.4, 4.8), 2.4);
        let turned = shape
            .into_iter()
            .map(|cmd| {
                let t = |q: Point| Point {
                    x: c.x + q.x * cs - q.y * sn,
                    y: c.y + q.x * sn + q.y * cs,
                };
                match cmd {
                    PathCommand::MoveTo(a) => PathCommand::MoveTo(t(a)),
                    PathCommand::LineTo(a) => PathCommand::LineTo(t(a)),
                    PathCommand::CubicTo(a, b, d) => PathCommand::CubicTo(t(a), t(b), t(d)),
                    PathCommand::Close => PathCommand::Close,
                }
            })
            .collect();
        p.path(turned, None, Some(stroke(col, 1.3)));
    }
}

/// A key and value on one line.
pub(crate) fn kv(p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64, k: &str, v: &str) {
    let th = p.th;
    let kw = 92.0;
    let kr = p.fit_run(sans(k, 12.0, false, th.muted), kw - 6.0);
    p.runs(x, *y + 8.0, vec![kr], HAlign::Left);
    let vr = p.fit_run(sans(v, 12.0, false, th.text), w - kw);
    p.runs(x + kw, *y + 8.0, vec![vr], HAlign::Left);
    *y += 21.0;
}

#[cfg(test)]
mod ring_tests {
    use super::*;
    use crate::figure::{FigureGeom, Placement, PointGeom};

    fn rows(rows: impl Iterator<Item = usize>) -> Selection {
        Selection::Rows {
            book: exodus_model::WindowId(1),
            sheet: "Sheet1".into(),
            rows: rows.collect(),
        }
    }

    fn rings(n: usize, sel: &Selection, spread: f64) -> usize {
        let (_, graph) = crate::figure::tests::sample();
        let geom = FigureGeom {
            points: (0..n)
                .map(|i| PointGeom {
                    layer: 0,
                    plot: 0,
                    row: i,
                    at: Point {
                        x: 100.0 + spread * (i % 1000) as f64,
                        y: 50.0 + spread * (i / 1000) as f64,
                    },
                })
                .collect(),
            ..FigureGeom::default()
        };
        let pl = Placement {
            scale: 1.0,
            x: 0.0,
            y: 0.0,
        };
        let cmds = selected_rings(sel, &graph, &geom, None, pl, r(0.0, 0.0, 600.0, 400.0));
        cmds.iter()
            .filter(|c| matches!(c, PathCommand::MoveTo(_)))
            .count()
    }

    #[test]
    fn each_selected_point_gets_a_ring() {
        // Points 1 pt apart: every selected one is ringed, the others are not.
        assert_eq!(rings(300, &rows([3, 7, 250].into_iter()), 1.0), 3);
        assert_eq!(rings(300, &rows(0..300), 1.0), 300);
        assert_eq!(rings(300, &Selection::None, 1.0), 0);
    }

    #[test]
    fn a_million_selected_points_give_no_more_rings_than_the_pane_has_room_for() {
        // 10^6 points in a 100 x 100 pt square (0.1 pt apart): one ring per half-point cell,
        // and none for points whose ring lies wholly outside the 600 x 400 pane.
        let n = rings(1_000_000, &rows(0..1_000_000), 0.1);
        assert!(n <= 201 * 201, "{n}");
        assert!(n >= 199 * 199, "{n}");
        // 10 pt apart in one row from x = 100: rings up to x = 607 (pane edge plus radius 7).
        assert_eq!(rings(1_000, &rows(0..1_000), 10.0), 51);
    }
}
