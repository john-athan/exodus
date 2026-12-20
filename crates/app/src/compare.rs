//! Drawing fidelity travels with the active graph, from its banner through
//! comparison to the export sheet. Only the current drawing can be exported.
use crate::brand::Bitmap;
use crate::inspector::{capsule, property, segment, short};
use crate::layout::{Chrome, contains};
use crate::paint::{Painter, inset, stroke, with_alpha};
use crate::studio::{Page, Tool, mid, rect};
use crate::symbols::Symbol;
use crate::view::{Drag, Hover, PaneView, Viewer};
use exodus_model::WindowId;
use exodus_opj::fidelity::{Assessment, Fidelity, decode_preview};
use exodus_scene::{Color, HAlign, Point, Rect, Scene};

pub struct Compare {
    pub slider: bool,
    pub split: f64,
    pub image: Option<(WindowId, Bitmap)>,
}

impl Default for Compare {
    fn default() -> Self {
        Self {
            slider: false,
            split: 0.5,
            image: None,
        }
    }
}

pub struct Notice {
    pub level: Fidelity,
    pub items: Vec<String>,
}

impl Notice {
    fn from_read(a: &Assessment) -> Self {
        let mut items = Vec::new();
        for issue in &a.issues {
            match issue.label {
                "picture not drawn" => {
                    let n = issue.details.len();
                    items.push(if n <= 1 {
                        "1 picture".into()
                    } else {
                        format!("{n} pictures")
                    })
                }
                "table not drawn" => {
                    for d in &issue.details {
                        if let Some((_, tail)) = d.split_once("table \"")
                            && let Some((name, _)) = tail.split_once('"')
                            && !name.is_empty()
                        {
                            items.push(name.to_owned())
                        } else {
                            items.push("a table".into())
                        }
                    }
                }
                s => items.push(s.to_string()),
            }
        }
        Self {
            level: a.level,
            items,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.level {
            Fidelity::Faithful => "No known omissions",
            Fidelity::Approximate => "Approximate drawing",
            Fidelity::Incomplete => "Missing from export",
            Fidelity::Unsupported => "Preview only",
        }
    }

    pub fn summary(&self, export: bool) -> String {
        let n = self.items.len();
        if self.level == Fidelity::Incomplete
            && n > 0
            && self.items.iter().all(|s| {
                !s.ends_with("not drawn") && !s.ends_with("left out") && !s.contains("approximated")
            })
        {
            let mut list = self.items.clone();
            if list[0] == "1 picture" {
                list[0] = "A picture".into()
            }
            if list[0] == "a table" {
                list[0] = "A table".into()
            }
            let names = if n == 1 {
                list[0].clone()
            } else if n == 2 {
                list.join(" and ")
            } else {
                format!("{}, and {}", list[..n - 1].join(", "), list[n - 1])
            };
            let verb = if n > 1 || names.ends_with(" pictures") {
                "are"
            } else {
                "is"
            };
            let kind = if export { "export" } else { "drawing" };
            return format!("{names} {verb} missing from this {kind}.");
        }
        match self.level {
            Fidelity::Faithful => "No known omissions.".into(),
            Fidelity::Approximate => format!("Approximate drawing · {}", self.items.join(", ")),
            Fidelity::Incomplete => format!("Incomplete drawing · {}", self.items.join(", ")),
            Fidelity::Unsupported => {
                format!("Exodus can’t draw this graph · {}", self.items.join(", "))
            }
        }
    }
}

pub struct Side {
    pub page: Rect,
    pub original: Rect,
    pub switch: Rect,
    pub compact: bool,
    pub divider: Rect,
}

pub fn fit(w: f64, h: f64, area: Rect) -> Rect {
    if w <= 0. || h <= 0. || !w.is_finite() || !h.is_finite() {
        return rect(area.x, area.y, 0., 0.);
    }
    let s = (area.width / w).min(area.height / h);
    rect(
        mid(area).x - w * s / 2.,
        mid(area).y - h * s / 2.,
        w * s,
        h * s,
    )
}

/// Always place the unadorned document onto white paper at its own ratio.
/// Retain the document font ranges for both the screen and preview renderers.
pub fn paper(p: &mut Painter<'_>, scene: &Scene, page: Rect) {
    if page.width <= 0. || page.height <= 0. || scene.width <= 0. {
        return;
    }
    p.lift(page, 5., true);
    p.fill(page, Color::WHITE);
    p.clip(page);
    p.document(&scene.items, page.width / scene.width, page.x, page.y);
    p.unclip();
    p.round(inset(page, -0.5), 2., None, Some(p.th.page_edge));
}

impl Viewer {
    pub fn assessment(&self, row: usize) -> Notice {
        self.graph_issue(row)
            .map(Notice::from_read)
            .unwrap_or(Notice {
                level: Fidelity::Faithful,
                items: vec![],
            })
    }

    pub fn prepare_comparison(&mut self, row: usize) -> bool {
        if !self.can_compare_origin(row) {
            self.flash = Some(
                if self.shows_origin_picture(row) {
                    "Only the stored preview is available for this graph."
                } else {
                    "This file has no saved preview for the graph."
                }
                .into(),
            );
            return false;
        }
        if self.shows_origin_picture(row) {
            self.set_origin_compare(row, false);
            self.ensure_graph(row)
        }
        if self.graphs.get(&row).is_none_or(|g| g.scene.is_none()) {
            self.flash = Some("The graph has no drawing to compare.".into());
            return false;
        }
        let id = self.window_id(row);
        if self
            .studio
            .compare
            .image
            .as_ref()
            .is_some_and(|(loaded, _)| *loaded == id)
        {
            return true;
        }
        let Some((width, height, rgba)) = self.origin_png(row).and_then(decode_preview) else {
            self.flash = Some("The saved Origin preview could not be decoded.".into());
            return false;
        };
        let cmp = &mut self.studio.compare;
        cmp.image = Some((
            id,
            Bitmap {
                width,
                height,
                rgba: std::sync::Arc::new(rgba),
            },
        ));
        cmp.split = 0.5;
        true
    }

    pub fn review_image(&self, row: usize) -> Option<&Bitmap> {
        self.studio
            .compare
            .image
            .as_ref()
            .filter(|(id, _)| *id == self.window_id(row))
            .map(|(_, image)| image)
    }

    fn tab_space(&self) -> f64 {
        if self.graph_has_tabs() {
            crate::layout::TAB_H
        } else {
            0.
        }
    }

    pub fn issue_height(&self, area: Rect) -> f64 {
        if !self.single()
            || self.show_warnings
            || self
                .focused_graph()
                .and_then(|row| self.graph_issue(row))
                .is_none()
        {
            return 0.;
        }
        (if area.width < 480. { 62.0_f64 } else { 50. }).min(area.height * 0.22)
    }

    pub fn issue_bar(&self, area: Rect) -> Option<Rect> {
        let h = self.issue_height(area);
        let pad = if area.width < 560. { 9. } else { 20. };
        (h > 10.).then(|| {
            rect(
                area.x + pad,
                area.y + self.tab_space() + 4.,
                area.width - 2. * pad,
                h - 10.,
            )
        })
    }

    pub fn draw_issue(&self, p: &mut Painter<'_>, area: Rect, row: usize) {
        let Some(b) = self.issue_bar(area) else {
            return;
        };
        let t = p.th;
        let note = self.assessment(row);
        let (bg, ink, sym) = if note.level == Fidelity::Approximate {
            (t.inset, t.muted, Symbol::Info)
        } else {
            (t.amber, t.warn, Symbol::Warning)
        };
        p.round(b, 11., Some(bg), None);
        p.symbol(sym, b.x + 21., mid(b).y, 17., ink);
        let label = note.summary(false);
        let line = rect(b.x + 38., b.y, (b.width - 110.).max(0.), b.height);
        let lines = crate::paint::wrap_width(&label, line.width.max(30.), &|s| {
            p.text_width(s, 12.5, false)
        });
        let n = if b.height >= 36. {
            lines.len().clamp(1, 2)
        } else {
            1
        };
        for (i, s) in lines.iter().take(n).enumerate() {
            let y = mid(b).y + (i as f64 - n as f64 / 2.) * 15.;
            short(
                p,
                rect(line.x, y, line.width, 15.),
                s,
                12.5,
                false,
                ink,
                HAlign::Left,
            );
        }
        let over = self.hover == Hover::Tool(Tool::GraphReport);
        p.text(
            b.x + b.width - 16.,
            mid(b).y,
            "Report",
            12.5,
            true,
            ink,
            HAlign::Right,
        );
        if over {
            p.hline(b.x + b.width - 56., b.x + b.width - 16., mid(b).y + 9., ink)
        }
    }

    pub fn side_by_side(&self, area: Rect) -> Option<Side> {
        if self.page_mode() != Page::Compare || self.show_warnings {
            return None;
        }
        let row = self.focused_graph()?;
        let image = self.review_image(row)?;
        let gv = self.graphs.get(&row)?;
        let top = self.issue_height(area) + self.tab_space();
        let compact = area.width < 560.;
        let pad = if compact { 10. } else { 20. };
        let tray = rect(
            area.x + pad,
            area.y + top,
            area.width - 2. * pad,
            area.height - top - 65.,
        );
        let w = 245.0_f64.min(tray.width);
        let switch = rect(
            mid(tray).x - w / 2.,
            area.y + area.height - 56.,
            w,
            if compact { 44. } else { 38. },
        );
        let gap = if compact { 10. } else { 20. };
        let stack = compact && !self.studio.compare.slider;
        let label = if stack { 25. } else { 38. };
        let iw = image.width as f64;
        let ih = image.height as f64;
        let (page, original) = if self.studio.compare.slider {
            let a = rect(tray.x, tray.y + label, tray.width, tray.height - label * 2.);
            let page = fit(gv.width, gv.height, a);
            (page, fit(iw, ih, page))
        } else {
            let (mut a, mut b) = (tray, tray);
            if stack {
                a.height = ((tray.height - gap) / 2.).max(0.);
                b.height = a.height;
                b.y += a.height + gap;
            } else {
                a.width = ((tray.width - gap) / 2.).max(0.);
                b.width = a.width;
                b.x += a.width + gap;
            }
            a.y += label;
            b.y += label;
            a.height = (a.height - 2. * label).max(0.);
            b.height = (b.height - 2. * label).max(0.);
            (fit(gv.width, gv.height, a), fit(iw, ih, b))
        };
        let x = page.x + self.studio.compare.split * page.width;
        let divider = rect(x - 21., page.y, 42., page.height);
        Some(Side {
            page,
            original,
            switch,
            compact,
            divider,
        })
    }

    pub fn compare_tools(&self, ch: &Chrome) -> Vec<(Tool, Rect)> {
        let mut tools = vec![];
        if let Some(b) = self.issue_bar(ch.center) {
            tools.push((Tool::GraphReport, b))
        }
        if let Some(side) = self.side_by_side(ch.center) {
            let b = inset(side.switch, 3.);
            let w = b.width * 0.55;
            tools.push((Tool::SideBySide, rect(b.x, b.y, w, b.height)));
            tools.push((Tool::Slider, rect(b.x + w, b.y, b.width - w, b.height)));
            if let Some(ins) = ch.inspector {
                tools.push((
                    Tool::BackToFigure,
                    self.compare_back(self.detail_contents(ins)),
                ));
            }
        }
        tools
    }

    pub fn adjust_divider(&mut self, p: Point) {
        let Drag::Wipe { page, .. } = self.drag else {
            return;
        };
        self.studio.compare.split = ((p.x - page.x) / page.width.max(1.)).clamp(0., 1.);
    }

    pub fn review_press(&mut self, p: Point, clicks: u32) -> bool {
        let ch = self.chrome();
        if self.page_mode() != Page::Compare || self.show_warnings {
            return false;
        }
        if ch.inspector.is_some_and(|r| contains(r, p)) {
            return true;
        }
        if !contains(ch.center, p) {
            return false;
        }
        if self.studio.compare.slider
            && let Some(side) = self.side_by_side(ch.center)
            && (contains(side.page, p) || contains(side.divider, p))
        {
            if clicks > 1 {
                self.studio.compare.split = 0.5
            } else {
                self.drag = Drag::Wipe {
                    page: side.page,
                    start: self.studio.compare.split,
                };
                self.adjust_divider(p)
            }
        }
        true
    }

    pub fn review_key(&mut self, key: u16, shift: bool) -> bool {
        if self.page_mode() != Page::Compare || self.show_warnings {
            return false;
        }
        let delta = if shift { 0.1 } else { 0.02 };
        let cmp = &mut self.studio.compare;
        match key {
            123 | 124 => {
                cmp.slider = true;
                cmp.split = (cmp.split + if key == 123 { -delta } else { delta }).clamp(0., 1.)
            }
            115 | 119 => {
                cmp.slider = true;
                cmp.split = if key == 115 { 0. } else { 1. }
            }
            53 => self.select_page(Page::Figure),
            _ => return false,
        }
        true
    }

    pub fn compare_cursor(&self, p: Point) -> bool {
        self.studio.compare.slider
            && self
                .side_by_side(self.chrome().center)
                .is_some_and(|s| contains(s.divider, p) || contains(s.page, p))
    }

    pub fn draw_comparison(&self, p: &mut Painter<'_>, v: &PaneView, row: usize) {
        let Some(side) = self.side_by_side(v.rect) else {
            return;
        };
        let Some(scene) = self.graphs.get(&row).and_then(|g| g.scene.as_ref()) else {
            return;
        };
        let Some(img) = self.review_image(row) else {
            return;
        };
        let th = p.th;
        let a = side.page;
        let b = side.original;
        let tag = format!("Saved preview · {} × {} px", img.width, img.height);
        let slider = self.studio.compare.slider;
        if a.width > 0. && a.height > 0. {
            paper(p, scene, a);
            p.keep_page(self.graphs[&row].serial, a);
            let d = mid(side.divider);
            if slider {
                p.clip(rect(d.x, a.y, a.x + a.width - d.x, a.height));
                p.fill(a, Color::WHITE);
            } else {
                p.lift(b, 5., true);
                p.fill(b, Color::WHITE);
            }
            p.items.push(img.place(b));
            if slider {
                p.unclip();
                let x = d.x.clamp(a.x, a.x + a.width);
                p.fill(
                    rect(x - 2., a.y, 4., a.height),
                    with_alpha(Color::WHITE, 0.87),
                );
                p.fill(rect(x - 1., a.y, 2., a.height), th.accent);
                let r = if side.compact { 17. } else { 15. };
                p.circle(
                    Point {
                        x: d.x,
                        y: d.y + 2.,
                    },
                    r + 1.,
                    Some(with_alpha(th.shadow, 0.23)),
                    None,
                );
                p.circle(
                    d,
                    r,
                    Some(Color::WHITE),
                    Some(stroke(with_alpha(th.shadow, 0.15), 1.)),
                );
                p.symbol(Symbol::Back, d.x - 4., d.y, 14., th.accent);
                p.symbol(Symbol::Right, d.x + 4., d.y, 14., th.accent);
                let y = a.y - 23.;
                let step = if a.width < 180. { 45. } else { a.width / 4. };
                p.text(
                    mid(a).x - step,
                    y,
                    "Exodus",
                    14.,
                    true,
                    th.text,
                    HAlign::Center,
                );
                p.text(
                    mid(a).x + step,
                    y,
                    "Origin",
                    14.,
                    true,
                    th.text,
                    HAlign::Center,
                );
                if a.width >= 450. {
                    p.text(
                        a.x,
                        a.y + a.height + 22.,
                        "Drawing for export",
                        12.,
                        false,
                        th.muted,
                        HAlign::Left,
                    );
                    p.text(
                        a.x + a.width,
                        a.y + a.height + 22.,
                        &tag,
                        12.,
                        false,
                        th.muted,
                        HAlign::Right,
                    );
                } else {
                    p.text(
                        mid(a).x,
                        a.y + a.height + 22.,
                        &tag,
                        11.5,
                        false,
                        th.muted,
                        HAlign::Center,
                    )
                }
            } else {
                p.round(inset(b, -0.5), 2., None, Some(th.page_edge));
                let gap = if side.compact { 14. } else { 25. };
                for (page, name, description) in [
                    (a, "Exodus", "Drawing for export"),
                    (b, "Origin", tag.as_str()),
                ] {
                    let m = mid(page);
                    p.text(m.x, page.y - gap, name, 14., true, th.text, HAlign::Center);
                    p.text(
                        m.x,
                        page.y + page.height + gap,
                        description,
                        if side.compact { 11. } else { 12. },
                        false,
                        th.muted,
                        HAlign::Center,
                    );
                }
            }
        }
        let switch = side.switch;
        p.round(
            switch,
            switch.height / 2.,
            Some(th.inset),
            Some(with_alpha(th.line, 0.45)),
        );
        let b = inset(switch, 3.);
        let w = b.width * 0.55;
        for (r, tool, icon, name) in [
            (
                rect(b.x, b.y, w, b.height),
                Tool::SideBySide,
                Symbol::Split,
                "Side by Side",
            ),
            (
                rect(b.x + w, b.y, b.width - w, b.height),
                Tool::Slider,
                Symbol::Compare,
                "Slider",
            ),
        ] {
            let on = (tool == Tool::Slider) == slider;
            let ink = if on { th.text } else { th.muted };
            let m = mid(r);
            let width = p.text_width(name, 12.5, on);
            segment(p, r, on, self.hover == Hover::Tool(tool));
            p.symbol(icon, m.x - width / 2. - 5., m.y, 16., ink);
            p.text(m.x + 11., m.y, name, 12.5, on, ink, HAlign::Center);
        }
    }

    fn compare_back(&self, ins: Rect) -> Rect {
        let n = self
            .focused_graph()
            .map_or(0, |row| self.assessment(row).items.len());
        let y = ins.y + 121. + 24. * n.min(5) as f64;
        rect(ins.x + 23., y, ins.width - 46., 35.)
    }

    pub fn draw_review_info(&self, p: &mut Painter<'_>, ins: Rect) {
        let Some(row) = self.focused_graph() else {
            return;
        };
        let Some(image) = self.review_image(row) else {
            return;
        };
        let th = p.th;
        let note = self.assessment(row);
        let x = ins.x + 23.;
        let w = (ins.width - 46.).max(0.);
        let y = ins.y + 35.;
        p.text(x, y, "Drawing", 15.5, true, th.text, HAlign::Left);
        let (icon, ink) = match note.level {
            Fidelity::Faithful => (Symbol::Done, th.ok_fg),
            Fidelity::Approximate => (Symbol::Info, th.muted),
            _ => (Symbol::Warning, th.warn),
        };
        p.symbol(icon, x + 9., y + 34., 18., ink);
        short(
            p,
            rect(x + 25., y + 20., w - 25., 28.),
            note.title(),
            13.,
            true,
            ink,
            HAlign::Left,
        );
        for (i, s) in note.items.iter().take(5).enumerate() {
            let line = if i == 4 && note.items.len() > 5 {
                format!("{} more in Project Report", note.items.len() - 4)
            } else {
                s.to_owned()
            };
            short(
                p,
                rect(x + 24., y + 52. + i as f64 * 24., w - 24., 24.),
                &format!("•  {line}"),
                12.,
                false,
                th.text,
                HAlign::Left,
            )
        }
        let back = self.compare_back(ins);
        capsule(p, back, self.hover == Hover::Tool(Tool::BackToFigure));
        p.text(
            mid(back).x,
            mid(back).y,
            "Back to Figure",
            12.5,
            true,
            th.text,
            HAlign::Center,
        );
        let y = back.y + back.height + 20.;
        p.hline(x, x + w, y, th.line);
        p.text(
            x,
            y + 33.,
            "Origin preview",
            15.5,
            true,
            th.text,
            HAlign::Left,
        );
        let mut y = y + 62.;
        for s in crate::paint::wrap_width(
            "This is a snapshot from the project file. It won’t reflect recent edits.",
            w.max(10.),
            &|s| p.text_width(s, 12.5, false),
        ) {
            p.text(x, y, &s, 12.5, false, th.muted, HAlign::Left);
            y += 18.;
        }
        property(
            p,
            rect(x, y + 4., w, 27.),
            "Preview size",
            &format!("{} × {} px", image.width, image.height),
        );
        property(p, rect(x, y + 31., w, 27.), "Export", "Exodus drawing");
        if self.studio.compare.slider {
            let help = "Drag the divider or use the arrow keys. Double-click to center it.";
            y += 83.;
            for s in crate::paint::wrap_width(help, w.max(10.), &|s| p.text_width(s, 12., false)) {
                p.text(x, y, &s, 12., false, th.muted, HAlign::Left);
                y += 17.;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_opj::fidelity::Issue;

    #[test]
    fn report_names_stored_objects_without_inventing_a_table() {
        let mut a = Assessment {
            level: Fidelity::Incomplete,
            issues: vec![
                Issue {
                    level: Fidelity::Incomplete,
                    label: "picture not drawn",
                    details: vec!["embedded picture \"DIB\" not drawn".into()],
                },
                Issue {
                    level: Fidelity::Incomplete,
                    label: "table not drawn",
                    details: vec!["table \"Measured\" not drawn".into()],
                },
            ],
        };
        assert_eq!(
            Notice::from_read(&a).summary(true),
            "A picture and Measured are missing from this export."
        );
        a.issues.remove(0);
        assert_eq!(
            Notice::from_read(&a).summary(false),
            "Measured is missing from this drawing."
        );
        a.issues[0].details = vec!["table not drawn".into()];
        assert_eq!(
            Notice::from_read(&a).summary(false),
            "A table is missing from this drawing."
        );
    }
}
