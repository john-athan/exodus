//! Point readouts in screen space. They never enter the export scene.
use crate::figure::{Hit, Placement, PointGeom};
use crate::inspector::{plotted_color, short};
use crate::layout::contains;
use crate::paint::{Painter, mono, stroke, with_alpha};
use crate::studio::{Page, rect};
use crate::trace::Key;
use crate::view::{Drag, Hover, PaneView, Viewer};
use exodus_scene::{Color, HAlign, Point, Rect};

fn dot(p: &mut Painter<'_>, at: Point, color: Color) {
    p.circle(
        Point {
            x: at.x,
            y: at.y + 1.,
        },
        8.,
        Some(with_alpha(Color::BLACK, 0.12)),
        None,
    );
    p.circle(
        at,
        6.,
        Some(Color::WHITE),
        Some(stroke(with_alpha(Color::BLACK, 0.15), 1.)),
    );
    p.circle(
        at,
        3.8,
        Some(color),
        Some(stroke(with_alpha(Color::BLACK, 0.25), 0.7)),
    );
}

fn box_by(b: Rect, at: Point, h: f64) -> Rect {
    let width = 202_f64.min((b.width - 12.).max(0.));
    let right = b.x + b.width - width - 6.;
    let bottom = b.y + b.height - h - 6.;
    let x = if at.x + 16. <= right {
        at.x + 16.
    } else {
        at.x - 16. - width
    };
    let y = if at.y - h - 16. >= b.y {
        at.y - h - 16.
    } else {
        at.y + 16.
    };
    rect(
        x.min(right).max(b.x + 6.),
        y.min(bottom).max(b.y + 6.),
        width,
        h,
    )
}

/// Selecting a point may open Source or the inspector before the OS
/// delivers the second press. Keep the plot that was actually hit.
pub struct SampleClick {
    pub at: Point,
    pub window: exodus_model::WindowId,
    pub mode: Page,
    pub key: Key,
    pub serial: u64,
}

impl Viewer {
    pub fn double_sample(&mut self, hit: SampleClick, at: Point, shift: bool) -> bool {
        let Some(row) = self.focused_graph() else {
            return false;
        };
        if self.window_id(row) != hit.window
            || (hit.at.x - at.x).hypot(hit.at.y - at.y) > 8.
            || self.graphs.get(&row).is_none_or(|g| g.serial != hit.serial)
        {
            return false;
        }
        self.studio.page = Some((hit.window, hit.mode));
        self.click_plot(row, hit.key.layer, hit.key.plot, shift);
        self.reveal_trace(hit.key);
        true
    }

    pub fn probe_at(&mut self, row: usize, q: PointGeom) -> bool {
        if !self.single() || self.page_mode() == Page::Compare {
            return false;
        }
        let key = Key::from(&q);
        let Some(t) = self.trace_list(row).iter().find(|t| t.key == key) else {
            return false;
        };
        if let Err(why) = t.pair {
            self.flash = Some(why.into());
            return true;
        }
        self.pick_trace(row, key, Some(q.row), true);
        self.studio.page = Some((self.window_id(row), Page::Source));
        self.reveal_trace(key);
        self.hover = Hover::None;
        true
    }

    pub fn reveal_trace(&mut self, key: Key) {
        let Some(ins) = self.chrome().inspector else {
            return;
        };
        let Some(pn) = self.plot_panel(ins) else {
            return;
        };
        let Some(index) = self.studio.traces.items.iter().position(|t| t.key == key) else {
            return;
        };
        let h = if self.size.width < crate::layout::INSPECTOR_BREAK {
            48.
        } else {
            47.
        };
        let y = pn.first + 54. + index as f64 * h;
        let delta = if y < ins.y {
            ins.y - y
        } else {
            (ins.y + ins.height - y - h).min(0.)
        };
        self.panel_scroll(delta)
    }

    pub fn draw_probe(&self, p: &mut Painter<'_>, v: &PaneView, row: usize, pl: Placement) {
        if !self.single() || self.page_mode() == Page::Compare || self.context_menu.is_some() {
            return;
        }
        let Some(g) = self.graphs.get(&row) else {
            return;
        };
        let b = v.parts.body;
        if self.page_mode() == Page::Source
            && let Some(n) = self.studio.traces.sample
            && let Some(t) = self.active_trace(row)
            && let Some(plot) = self.plot_at(row, t.key)
        {
            let pts = &g.geom.points[t.points.clone()];
            // Red masked symbols may follow the ordinary series in paint order.
            let q = pts
                .binary_search_by_key(&n, |q| q.row)
                .ok()
                .map(|i| &pts[i])
                .or_else(|| pts.iter().find(|q| q.row == n));
            if let Some(q) = q {
                let at = pl.to_screen(q.at);
                if contains(b, at) {
                    dot(p, at, plotted_color(plot))
                }
            }
        }
        let Hover::Figure(id, Hit::Point(i)) = self.hover else {
            return;
        };
        if id != v.id
            || self.drag != Drag::None
            || self.studio.drawer.is_some()
            || self.field().is_some()
        {
            return;
        }
        let Some(q) = g.geom.points.get(i) else {
            return;
        };
        let at = pl.to_screen(q.at);
        if !contains(b, at) {
            return;
        }
        let key = Key::from(q);
        let Some(t) = self.trace_list(row).iter().find(|t| t.key == key) else {
            return;
        };
        let Some(plot) = self.plot_at(row, key) else {
            return;
        };
        let ink = plotted_color(plot);
        dot(p, at, ink);
        if b.width < 166. || b.height < 145. {
            return;
        }
        let Ok(pair) = t.pair else { return };
        let masked = [pair.x, Some(pair.y)]
            .into_iter()
            .flatten()
            .any(|c| self.column_at(c).is_some_and(|s| s.mask.contains(q.row)));
        let th = p.th;
        let r = box_by(b, at, 126.);
        p.lift(r, 15., false);
        p.round(r, 15., Some(th.raised), Some(th.line));
        let x = r.x + 15.;
        let end = r.x + r.width - 15.;
        p.circle(
            Point {
                x: x + 5.,
                y: r.y + 22.,
            },
            4.75,
            Some(ink),
            Some(stroke(with_alpha(th.text, 0.18), 0.7)),
        );
        let label = format!("Row {}", q.row + 1);
        let rw = p.text_width(&label, 12., false).min(r.width * 0.49);
        short(
            p,
            rect(x + 17., r.y + 9., r.width - rw - 56., 26.),
            &t.label,
            13.,
            true,
            th.text,
            HAlign::Left,
        );
        short(
            p,
            rect(end - rw, r.y + 9., rw, 26.),
            &label,
            12.,
            false,
            th.muted,
            HAlign::Right,
        );
        p.hline(x, end, r.y + 40., th.line);
        for (i, (c, role)) in [(pair.x, "X"), (Some(pair.y), "Y")].into_iter().enumerate() {
            let y = r.y + 57. + i as f64 * 23.;
            let name = c
                .and_then(|a| self.column_at(a))
                .map_or("Row", |c| c.name.as_str());
            let units = c
                .and_then(|a| self.column_at(a))
                .map(|c| c.units.trim())
                .unwrap_or_default();
            let caption = if units.is_empty() {
                format!("{name} · {role}")
            } else {
                format!("{name} · {role} ({units})")
            };
            let mut value = mono(&self.source_value(c, q.row), 12.5, th.text);
            value.bold = true;
            let value = p.fit_run(value, (r.width - 80.).max(0.));
            let w = (end - x - p.width(&value) - 6.).max(0.);
            short(
                p,
                rect(x, y - 11., w, 22.),
                &caption,
                12.,
                false,
                th.muted,
                HAlign::Left,
            );
            p.runs(end, y, vec![value], HAlign::Right);
        }
        let action = if masked {
            "Masked sample"
        } else if self.page_mode() == Page::Source {
            "Click to select row"
        } else {
            "Click for source data"
        };
        short(
            p,
            rect(x, r.y + 94., r.width - 30., 21.),
            action,
            11.8,
            false,
            if masked { th.masked } else { th.muted },
            HAlign::Left,
        );
    }
}
