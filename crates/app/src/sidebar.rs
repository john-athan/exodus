//! Project navigation. Names are for display. Every thumbnail, warning,
//! click and search hit refers to a tree row and its stable window ID.
use crate::brand::Bitmap;
use crate::layout::{self, Chrome, Drawer};
use crate::paint::{Painter, inset, sans, with_alpha};
use crate::rows::Kind;
use crate::studio::{Filter, Tool, mid, rect};
use crate::symbols::Symbol;
use crate::theme::hex;
use crate::view::{Hover, Viewer, shown_name};
use exodus_model::Window;
use exodus_scene::{Color, FontFamily, HAlign, Point, Rect};

pub struct Thumbnail {
    serial: Option<u64>,
    revision: u64,
    image: Option<Bitmap>,
}

fn miniature(scene: &exodus_scene::Scene) -> Option<Bitmap> {
    // Limit both the once-per-layout work and the memory held by a row.
    // Large graphs can still use their original embedded previews.
    if scene.width <= 0. || scene.height <= 0. || scene.items.len() > 1800 {
        return None;
    }
    let mut budget = 65_000_usize;
    for item in &scene.items {
        let cost = match item {
            exodus_scene::Item::Path { commands, .. } => commands.len(),
            exodus_scene::Item::Image { rgba, .. } => rgba.len() / 64,
            _ => 1,
        };
        budget = budget.checked_sub(cost)?;
    }
    let scale = 144. / scene.width.max(scene.height);
    // Hairlines in large drawings can disappear entirely inside a 48 pt
    // thumbnail. Set an optical minimum on this small working copy only.
    let mut tile = scene.clone();
    for item in &mut tile.items {
        if let exodus_scene::Item::Path {
            stroke: Some(s), ..
        } = item
            && s.width > 0.
        {
            s.width = s.width.max(0.65 / scale);
        }
    }
    let out = crate::platform::render_rgba(&tile, scale).ok()?;
    Some(Bitmap {
        width: out.width as u32,
        height: out.height as u32,
        rgba: std::sync::Arc::new(out.rgba),
    })
}

pub fn title_text(title: &str) -> String {
    let style = exodus_plot::Style::new(12., FontFamily::Sans, Color::BLACK);
    let rich = exodus_plot::parse_rich_text(title, &style);
    let plain: String = rich.runs.into_iter().map(|r| r.text).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A small caption should name the quantity even when the file's long
/// label is a chain of automatically generated “Copy” suffixes.
fn quantity(s: &str) -> String {
    let label = title_text(s);
    let short = label
        .rfind(" (")
        .filter(|_| label.ends_with(')'))
        .map_or(label.as_str(), |i| &label[..i]);
    short.trim().to_owned()
}

/// The long name somebody gave a window: not its short name again, and not the chain Origin
/// makes when a window is duplicated ("Graph1 - Copy - Copy").
fn given_name(label: &str, name: &str) -> Option<String> {
    let label = title_text(label);
    let made = label
        .split(" - Copy")
        .skip(1)
        .last()
        .is_some_and(|rest| rest.is_empty() || rest.trim().starts_with('('));
    (!label.is_empty() && label != name && !made).then_some(label)
}

impl Viewer {
    pub fn row_labels(&self, row: usize) -> (String, String) {
        let Some(window) = self.window(row) else {
            return (self.rows[row].text.clone(), String::new());
        };
        let name = shown_name(&self.project, window.id(), window.name());
        let sub = match window {
            Window::Graph(g) if g.layout.is_some() => {
                given_name(&g.label, &g.name).unwrap_or_else(|| "Layout page".into())
            }
            Window::Workbook(b) => {
                let sheets = crate::draw::plural(b.sheets.len(), "sheet", "sheets");
                match given_name(&b.label, &b.name) {
                    Some(given) => format!("{given}, {sheets}"),
                    None => sheets,
                }
            }
            Window::Matrix(m) => given_name(&m.label, &m.name).unwrap_or_else(|| "Matrix".into()),
            Window::Note(_) => if self.report_of(row).is_some() {
                "Report"
            } else {
                "Note"
            }
            .into(),
            Window::Graph(g) => {
                if let Some(given) = given_name(&g.label, &g.name) {
                    return (name, given);
                }
                let (x, y) = g
                    .layers
                    .first()
                    .map(|l| {
                        let resolve = |title: &str| {
                            if title.contains("%(?") {
                                let d = exodus_plot::ProjectData::from_project(&self.project);
                                let label = crate::figure::resolve_title(g, 0, title, &d);
                                if label.contains("%(?") {
                                    String::new()
                                } else {
                                    quantity(&label)
                                }
                            } else {
                                quantity(title)
                            }
                        };
                        (resolve(&l.x.title), resolve(&l.y.title))
                    })
                    .unwrap_or_default();
                if !x.is_empty()
                    && !y.is_empty()
                    && g.layers.len() == 1
                    && g.layers[0].plots.len() > 1
                    && x.chars().count() > 4
                    && y.chars().count() < 12
                {
                    let mut chars = x.chars();
                    let start = chars.next().unwrap().to_lowercase();
                    format!("{y} by {start}{}", chars.as_str())
                } else if !y.is_empty() {
                    y
                } else if !g.label.is_empty() && g.name != g.label {
                    g.label.clone()
                } else if g.layers.is_empty() {
                    "Origin preview".into()
                } else {
                    crate::draw::plural(g.layers.len(), "layer", "layers")
                }
            }
        };
        (name, sub)
    }

    /// Keep a window's original long name available alongside the short
    /// caption derived from the axes. Include its folder for namesakes.
    pub fn window_tip(&self, row: usize) -> String {
        let (name, caption) = self.row_labels(row);
        let mut lines = vec![name];
        if let Some(window) = self.window(row) {
            let label = match window {
                Window::Workbook(b) => &b.label,
                Window::Graph(g) => &g.label,
                Window::Matrix(m) => &m.label,
                Window::Note(n) => &n.name,
            };
            let long = label.trim();
            if !long.is_empty() && long != window.name() && !caption.starts_with(long) {
                lines.push(long.chars().take(400).collect())
            }
        }
        if !caption.is_empty() {
            lines.push(caption)
        }
        if let Some((_, path)) = self.rows[row].path.split_last()
            && let Some(folders) = self.folder_names(path)
            && !folders.is_empty()
        {
            lines.push(folders.join(" › "));
        }
        lines.join("\n")
    }

    pub fn sidebar_tools(&self, ch: &Chrome) -> Vec<(Tool, Rect)> {
        let Some(side) = ch.sidebar else {
            return Vec::new();
        };
        let mut tools = Vec::new();
        let top = rect(
            side.x + 8.,
            side.y + 5.,
            side.width - 16.,
            ch.search.y - side.y - 8.,
        );
        let mut right = top.x + top.width;
        for (on, tool) in [
            (ch.drawer == Some(Drawer::Project), Tool::CloseDrawer),
            (crate::platform::WEB, Tool::Menu),
        ] {
            if on {
                right -= 36.;
                tools.push((tool, rect(right, mid(top).y - 18., 36., 36.)))
            }
        }
        tools.push((
            Tool::Root,
            Rect {
                width: (right - top.x).max(0.),
                ..top
            },
        ));
        tools.push((Tool::Overview, layout::tree_header(ch.tree)));
        if self.size.height < 560. {
            let b = ch.status;
            let right = b.x + b.width;
            tools.push((Tool::Report, rect(b.x, b.y, b.width - 76., b.height)));
            tools.push((Tool::Help, rect(right - 76., b.y, 38., b.height)));
            tools.push((Tool::Appearance, rect(right - 38., b.y, 38., b.height)));
        } else {
            tools.push((Tool::Report, ch.status));
            let last = side.y + side.height - 25.;
            tools.push((
                Tool::Help,
                rect(side.x + 8., last - 18., side.width - 60., 36.),
            ));
            tools.push((
                Tool::Appearance,
                rect(side.x + side.width - 44., last - 18., 36., 36.),
            ));
        }
        tools
    }

    fn sidebar_image(&self, row: usize) -> Option<Bitmap> {
        let view = self.graphs.get(&row);
        if !self.shows_origin_picture(row)
            && let Some(bitmap) = view.and_then(|v| v.scene.as_ref()).and_then(miniature)
        {
            return Some(bitmap);
        }
        if let Some((width, height, rgba)) = self
            .origin_png(row)
            .and_then(exodus_opj::fidelity::decode_preview)
            && rgba.len() <= 1024 * 1024
        {
            return Some(Bitmap {
                width,
                height,
                rgba: std::sync::Arc::new(rgba),
            });
        }
        if view.is_some() || self.shows_origin_picture(row) {
            return None;
        }
        // Older projects often have no embedded previews. Draw a small
        // visible graph on demand, without warming the full geometry cache
        // or scheduling a layout for every graph in the project.
        let Window::Graph(g) = self.window(row)? else {
            return None;
        };
        let mut budget = 12_000_usize;
        let placed =
            g.layout
                .iter()
                .flatten()
                .filter_map(|p| match self.window(self.row_of(p.window?)?) {
                    Some(Window::Graph(g)) => Some(g),
                    _ => None,
                });
        for layer in std::iter::once(g).chain(placed).flat_map(|g| &g.layers) {
            budget = budget.checked_sub(250)?;
            if !layer.pictures.is_empty() || layer.plots.len() > 40 {
                return None;
            }
            for p in &layer.plots {
                let pair = self.source_pair(p).ok()?;
                budget = budget.checked_sub(self.source_extent(pair).max(64))?;
            }
        }
        let data = exodus_plot::ProjectData::from_project(&self.project);
        miniature(&exodus_plot::layout(g, &data, &self.metrics).ok()?)
    }

    /// Keep only thumbnails of visible and recently visited rows. Reuse
    /// the bitmap until this graph or its underlying data changes.
    fn thumbnail(&mut self, p: &mut Painter<'_>, row: usize, r: Rect) {
        let t = p.th;
        p.lift(r, 5., false);
        p.round(r, 5., Some(Color::WHITE), Some(t.line));
        let id = self.window_id(row);
        let b = inset(r, 3.);
        let serial = self.graphs.get(&row).map(|v| v.serial);
        let revision = self.data_rev;
        if self
            .studio
            .thumbnails
            .get(&id)
            .is_none_or(|t| t.serial != serial || t.revision != revision)
        {
            if self.studio.thumbnails.len() >= 48 {
                self.studio.thumbnails.clear()
            }
            let image = self.sidebar_image(row);
            self.studio.thumbnails.insert(
                id,
                Thumbnail {
                    serial,
                    revision,
                    image,
                },
            );
        }
        if let Some(image) = self
            .studio
            .thumbnails
            .get(&id)
            .and_then(|t| t.image.as_ref())
        {
            let w = f64::from(image.width);
            let h = f64::from(image.height);
            let k = (b.width / w).min(b.height / h);
            p.items.push(image.place(rect(
                mid(b).x - w * k / 2.,
                mid(b).y - h * k / 2.,
                w * k,
                h * k,
            )));
        } else {
            p.symbol(Symbol::Graph, mid(b).x, mid(b).y, 24., hex(0x075bcc));
        }
    }

    pub fn sidebar(&mut self, p: &mut Painter<'_>, ch: &Chrome) {
        let Some(side) = ch.sidebar else { return };
        let t = p.th;
        let drawer = ch.drawer == Some(Drawer::Project);
        if drawer {
            p.fill(
                rect(0., 0., self.size.width, self.size.height),
                with_alpha(
                    hex(0x0d1528),
                    0.29 * ((side.x + side.width) / (side.width + 10.)).clamp(0., 1.),
                ),
            );
        }
        p.lift(side, 21., drawer);
        p.round(side, 21., Some(t.side), Some(t.line));
        let tint = if t.dark { hex(0x2c3038) } else { hex(0xf6f8fc) };
        // Paint each band once. Stacking fourteen translucent sheets
        // over every row is particularly costly on Retina screens.
        if !t.opaque {
            let b = inset(side, 1.);
            let mut end = side.y;
            for step in 0..14 {
                let start = end;
                end = (side.y + side.height * (f64::from(step) + 0.5) / 14.).round();
                let color = crate::animview::mix(t.side, tint, 1. - 0.9f64.powi(14 - step));
                if start < side.y + 22. || end > side.y + side.height - 22. {
                    p.clip(rect(side.x, start, side.width, end - start));
                    p.round(b, 20., Some(color), None);
                    p.unclip();
                } else {
                    p.fill(rect(b.x, start, b.width, end - start), color);
                }
            }
        }
        self.paint_search(p, ch);
        for (tool, r) in self.sidebar_tools(ch) {
            let cy = mid(r).y;
            let tx = r.x + 38.;
            let selected = match tool {
                Tool::Overview => self.overview() && !self.show_warnings,
                Tool::Report => self.show_warnings,
                _ => false,
            };
            if selected {
                p.round(r, 10., Some(t.selected), None);
            }
            self.control_wash(p, tool, r, 10.);
            match tool {
                Tool::Root => {
                    let small = r.width < 170.;
                    let edge = if small { 42. } else { 52. };
                    let mark = rect(r.x + 1., cy - edge / 2., edge, edge);
                    p.lift(inset(mark, edge * 0.10), edge * 0.21, false);
                    p.items.push(crate::brand::mark(mark));
                    let x = mark.x + edge + 7.;
                    let w = (r.x + r.width - x - 5.).max(0.);
                    let dirty = self.edited();
                    let file = p.fit_run(
                        sans(&self.file, if small { 13. } else { 15. }, true, t.text),
                        w - if dirty { 11. } else { 0. },
                    );
                    let right = x + p.width(&file);
                    p.runs(x, cy - 8., vec![file], HAlign::Left);
                    if dirty {
                        p.circle(
                            Point {
                                x: right + 7.,
                                y: cy - 8.,
                            },
                            3.,
                            Some(t.link),
                            None,
                        )
                    }
                    let sub = if self.saving() {
                        "Saving…"
                    } else if dirty {
                        "Unsaved changes"
                    } else if self.session_only() {
                        "Session changes"
                    } else if self.save.example {
                        "Example project"
                    } else {
                        "Origin project"
                    };
                    p.runs(
                        x,
                        cy + 10.,
                        vec![p.fit_run(sans(sub, 12., false, t.muted), w)],
                        HAlign::Left,
                    );
                }
                Tool::Menu | Tool::CloseDrawer => p.symbol(
                    if tool == Tool::Menu {
                        Symbol::Menu
                    } else {
                        Symbol::Close
                    },
                    mid(r).x,
                    cy,
                    19.,
                    t.text,
                ),
                Tool::Overview => {
                    let (icon, ..) = crate::deskview::switch_look(self.view);
                    p.symbol(icon, r.x + 20., cy, 18., t.link);
                    p.text(tx, cy, "Overview", 13., true, t.text, HAlign::Left);
                }
                Tool::Help => {
                    p.symbol(Symbol::Help, r.x + 17., cy, 17., t.muted);
                    if r.width > 60. {
                        p.hline(side.x + 15., side.x + side.width - 15., r.y - 7., t.line);
                        p.text(r.x + 35., cy, "Guide", 12., false, t.muted, HAlign::Left);
                    }
                }
                Tool::Appearance => p.symbol(
                    if t.dark { Symbol::Sun } else { Symbol::Moon },
                    mid(r).x,
                    cy,
                    19.,
                    t.muted,
                ),
                Tool::Report => {
                    p.symbol(Symbol::Report, r.x + 20., cy, 17., t.muted);
                    let label = if r.width >= 194. {
                        "Project Report"
                    } else {
                        "Report"
                    };
                    p.text(tx, cy, label, 13., true, t.text, HAlign::Left);
                    if r.width < 136. {
                        continue;
                    }
                    let n = self.warning_count();
                    let label = n.to_string();
                    let w = p.text_width(&label, 11., true) + 14.;
                    let b = rect(r.x + r.width - w - 8., cy - 10., w, 20.);
                    p.round(b, 10., Some(with_alpha(t.text, 0.06)), None);
                    p.text(mid(b).x, cy, &label, 11., true, t.muted, HAlign::Center);
                }
                _ => {}
            }
        }
        if self.studio.reveal
            && let Some(row) = self.ws.focused().current()
        {
            self.reveal_project_row(row);
            self.studio.reveal = false;
        }
        let nav = self.navigator(ch.tree);
        self.tree_scroll = nav.scroll;
        p.clip(nav.clip);
        if nav.items.is_empty() {
            let msg = if self.search_filtering() || self.studio.filter != Filter::All {
                "No matching windows"
            } else {
                "No windows"
            };
            p.text(
                mid(nav.clip).x,
                nav.clip.y + 27.,
                msg,
                13.,
                false,
                t.muted,
                HAlign::Center,
            )
        }
        let current = self.ws.focused().current();
        let mut last = None;
        let mut drawn = std::collections::BTreeSet::new();
        for (i, r) in nav.items {
            if r.y > nav.clip.y + nav.clip.height {
                break;
            }
            if r.y + r.height < nav.clip.y {
                continue;
            }
            let kind = self.rows[i].kind;
            let cy = mid(r).y;
            let nested = self.rows[i].depth.saturating_sub(1);
            let shown = !self.overview() || self.ws.desk_on();
            let active = current == Some(i) && shown && !self.show_warnings;
            if last == Some(Kind::Graph) && matches!(kind, Kind::Workbook | Kind::Matrix) {
                p.hline(r.x + 11., r.x + r.width - 11., r.y - 7., t.line);
            }
            last = Some(kind);
            if active {
                // On the desk the overview is what is selected, and this its front window.
                let a = if self.overview() { 0.5 } else { 1. };
                p.round(r, 12., Some(with_alpha(t.selected, a)), None)
            } else if self.menu_subject() == Some(i) {
                p.round(r, 12., Some(with_alpha(t.text, 0.11)), None)
            } else {
                let a = self.hover_amount(Hover::Tree(i));
                if a > 0. {
                    p.round(r, 12., Some(with_alpha(t.text, 0.065 * a)), None)
                }
            }
            let left = r.x + (nested.saturating_sub(1).min(5) as f64) * layout::TREE_INDENT;
            if kind == Kind::Folder {
                let glyph = layout::tree_glyph(r, nested);
                let closed = self.collapsed.contains(&i) && !self.search_filtering();
                let x = mid(glyph).x.min(r.x + 86.);
                let shown = self.rows[i].path == self.folder;
                p.symbol(
                    if closed { Symbol::Right } else { Symbol::Down },
                    x - 3.,
                    cy,
                    14.,
                    t.muted,
                );
                let folder = rect(x + 9., cy - 6., 17., 13.);
                p.round(
                    rect(x + 9., cy - 8., 8., 5.),
                    1.8,
                    Some(hex(0x4ab6f8)),
                    None,
                );
                p.round(folder, 2.4, Some(hex(0x1497ea)), None);
                p.round(
                    rect(x + 9., cy - 3., 17., 10.),
                    2.,
                    Some(hex(0x42b1fd)),
                    None,
                );
                p.runs(
                    x + 33.,
                    cy,
                    vec![p.fit_run(
                        sans(&self.rows[i].text, 13., shown, t.text),
                        r.x + r.width - x - 80.,
                    )],
                    HAlign::Left,
                );
                let n = self
                    .rows
                    .iter()
                    .skip(i + 1)
                    .take_while(|row| row.depth > self.rows[i].depth)
                    .filter(|row| row.is_window && row.depth == self.rows[i].depth + 1)
                    .count();
                p.text(
                    r.x + r.width - 12.,
                    cy,
                    &n.to_string(),
                    12.,
                    false,
                    t.muted,
                    HAlign::Right,
                );
                continue;
            }
            let labels = self.row_labels(i);
            let x = if kind == Kind::Graph {
                drawn.insert(self.window_id(i));
                self.thumbnail(p, i, rect(left + 10., cy - 21., 54., 42.));
                left + 75.
            } else {
                let b = rect(left + 24., cy - 12.5, 25., 25.);
                self.book_mark(p, b, kind);
                left + 65.
            };
            let issue = self.graph_issue(i).is_some();
            let open =
                current != Some(i) && self.ws.panes.values().any(|pane| pane.tabs.contains(&i));
            let right = if self.made_here(i) {
                layout::TREE_DOT_ZONE + layout::TREE_RING_ZONE
            } else if open || issue {
                layout::TREE_DOT_ZONE + 5.
            } else {
                10.
            };
            let taken = self.search_badge(p, r, i, active, right);
            let room = (r.x + r.width - x - right - taken).max(0.);
            p.runs(
                x,
                cy - 8.,
                vec![p.fit_run(sans(&labels.0, 13.5, true, t.text), room)],
                HAlign::Left,
            );
            let muted = if active { t.selected_text } else { t.muted };
            p.runs(
                x,
                cy + 9.,
                vec![p.fit_run(sans(&labels.1, 11.8, false, muted), room)],
                HAlign::Left,
            );
            self.tree_marker(p, r, i, active);
            let dot = Point {
                x: r.x + r.width - 13.,
                y: cy,
            };
            if issue {
                p.circle(
                    dot,
                    3.8,
                    Some(t.notice),
                    Some(crate::paint::stroke(t.panel, 1.3)),
                )
            } else if open && self.ws.maximized.is_none() {
                p.circle(dot, 2.5, Some(t.link), None)
            }
        }
        if nav.max_scroll > 0. && (matches!(self.hover, Hover::Tree(_)) || self.search.open) {
            let h = nav.clip.height;
            let l = (h * h / (h + nav.max_scroll)).max(28.).min(h);
            let thumb = rect(
                nav.clip.x + nav.clip.width - 5.,
                nav.clip.y + (h - l) * nav.scroll / nav.max_scroll,
                3.5,
                l,
            );
            p.round(thumb, 1.75, Some(with_alpha(t.muted, 0.42)), None);
        }
        if self.studio.thumbnails.len() > 32 {
            self.studio.thumbnails.retain(|id, _| drawn.contains(id));
        }
        p.unclip();
    }

    pub fn book_mark(&self, p: &mut Painter<'_>, b: Rect, kind: Kind) {
        let small = kind == Kind::Note;
        let color = match kind {
            Kind::Note => hex(0xd1951a),
            Kind::Matrix => hex(0x655ad4),
            _ => hex(0x0aaa64),
        };
        p.round(
            b,
            b.width * 0.20,
            Some(color),
            Some(with_alpha(Color::BLACK, 0.10)),
        );
        p.symbol(
            if small { Symbol::Report } else { Symbol::Book },
            mid(b).x,
            mid(b).y,
            b.width * 0.94,
            Color::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::tests::sample;

    #[test]
    fn small_graphs_without_previews_get_a_thumbnail_without_opening_the_page() {
        let (project, graph) = sample();
        let v = Viewer::from_project(project, "Older.opj");
        let row = v.row_of(graph.id).unwrap();
        assert!(v.graphs.is_empty());
        let img = v.sidebar_image(row).unwrap();
        assert_eq!((img.width, img.height), (144, 96));
        assert!(
            img.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 180 && p[3] != 0)
        );
        assert!(v.graphs.is_empty());
    }

    #[test]
    fn oversized_previews_do_not_schedule_a_full_layout_for_a_sidebar_row() {
        let (mut project, graph) = sample();
        let Window::Workbook(book) = &mut project.root.windows[0] else {
            panic!()
        };
        book.sheets[0].columns[0].data = exodus_model::ColumnData::Numeric(vec![0.; 12_001]);
        let v = Viewer::from_project(project, "Large.opj");
        assert!(v.sidebar_image(v.row_of(graph.id).unwrap()).is_none());
        assert!(v.graphs.is_empty());
    }
}

#[cfg(test)]
mod name_tests {
    use super::given_name;

    #[test]
    fn a_name_somebody_gave_is_shown_and_a_chain_of_copies_is_not() {
        let some = |l: &str| given_name(l, "Graph1");
        assert_eq!(some("My own name").as_deref(), Some("My own name"));
        assert_eq!(
            some("Doses (2 mg) - final").as_deref(),
            Some("Doses (2 mg) - final")
        );
        assert_eq!(some(""), None);
        assert_eq!(some("Graph1"), None);
        assert_eq!(some("Graph1 - Copy - Copy"), None);
        assert_eq!(some("Graph1 - Copy (2)"), None);
        assert_eq!(
            some("Dry run - Copy of March").as_deref(),
            Some("Dry run - Copy of March")
        );
    }
}
