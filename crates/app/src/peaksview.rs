//! The peak workspace (the Peaks tab of a selected plot): the baseline, the found peaks and
//! their fit drawn over the graph and edited there, residuals in a strip below, the numbers
//! in the inspector. Nothing is a step that must be passed: every choice stays for the curve,
//! and Apply writes the present state.

use crate::figure::Placement;
use crate::ink::Inks;
use crate::job::Job;
use crate::layout::INSPECTOR_PAD;
use crate::paint::{Painter, stroke, with_alpha};
use crate::peaks::{self, Computed, SHAPES, TableData, Workspace};
use crate::plotstyleview::PlotTab;
use crate::process::{BaseMethod, OutCol, Place};
use crate::processview::{
    Change, Flow, PageMap, Target, baseline_text, cased, change_baseline, hash, rect, short_number,
    thinned,
};
use crate::textedit::TextEdit;
use crate::view::{Drag, Viewer};
use exodus_model::{Column, ColumnData, Designation, Window, Worksheet};
use exodus_scene::{Color, HAlign, Point, Rect};
use exodus_signal::peakfit::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Height of the residual strip under the page.
pub const STRIP: f64 = 92.0;

/// The threshold slider's range, in units of the noise.
const LEAST: f64 = 2.0;
const MOST: f64 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picked {
    /// The peak whose centre is nearest to this.
    Peak(f64),
    Anchor(usize),
}

/// What a drag of the workspace moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    Anchor(usize),
    Peak(f64),
    Slider(Rect),
}

type Done = (String, Result<Arc<Computed>, String>);

#[derive(Default)]
pub struct Peaks {
    /// One workspace per curve, kept while the project is open.
    pub spaces: HashMap<String, Workspace>,
    pub picked: Option<Picked>,
    pub job: Job<u64, Done>,
    key: u64,
    /// The workspace as it was before the drag, for Escape.
    before_drag: Option<Workspace>,
}

fn nearest(list: &[peaks::Cfg], x: f64) -> Option<usize> {
    (0..list.len()).min_by(|&a, &b| {
        (list[a].center - x)
            .abs()
            .total_cmp(&(list[b].center - x).abs())
    })
}

/// Where the whole curve is drawn over a plot area.
fn overview_rect(clip: Rect) -> Rect {
    let h = (clip.height * 0.42).clamp(90.0_f64.min(clip.height), 220.0);
    rect(clip.x + 8.0, clip.y + 8.0, (clip.width - 16.0).max(0.0), h)
}

impl Viewer {
    /// The plot the workspace is open on, and the key of its state.
    pub fn peaks_target(&self) -> Option<(String, Target)> {
        if self.style.tab != PlotTab::Peaks {
            return None;
        }
        let t = self.plot_target()?;
        let (row, layer, _) = t.graph?;
        let key = format!("{:?} {layer} {:?}", self.window_id(row), t.curve);
        Some((key, t))
    }

    pub fn space(&self) -> Option<&Workspace> {
        self.curves.peaks.spaces.get(&self.peaks_target()?.0)
    }

    fn space_mut(&mut self) -> Option<&mut Workspace> {
        let key = self.peaks_target()?.0;
        Some(self.curves.peaks.spaces.entry(key).or_default())
    }

    pub fn peaks_sync(&mut self) {
        let Some((key, t)) = self.peaks_target() else {
            return;
        };
        let ws = self.curves.peaks.spaces.entry(key.clone()).or_default();
        let input = hash((&key, ws.input(), self.data_rev));
        self.curves.peaks.key = input;
        if self.curves.peaks.job.fresh(&input).is_none() && !self.curves.peaks.job.pending() {
            let ws = ws.clone();
            let src = self.series(&t.curve);
            let n = src.as_ref().map_or(0, |s| s.y.len());
            // A fit that does not converge runs for seconds even on a short curve, so all
            // but the smallest are computed behind the frame.
            let heavy = n > 300;
            let key = key.clone();
            self.curves.peaks.job.get(&input, heavy, move || {
                move || {
                    let done = src.and_then(|s| peaks::compute(&s, &ws)).map(Arc::new);
                    (key, done)
                }
            });
        }
        // The peaks the search found become the handles.
        if let Some((_, Ok(done))) = self.curves.peaks.job.fresh(&input) {
            let list = done.peaks.clone();
            if let Some(ws) = self.curves.peaks.spaces.get_mut(&key) {
                ws.peaks = list;
            }
        }
    }

    /// The newest computed state of the open workspace; `true` when it fits the present
    /// choices.
    pub fn peaks_done(&self) -> Option<(&Result<Arc<Computed>, String>, bool)> {
        let key = self.peaks_target()?.0;
        let (of, done) = self.curves.peaks.job.last()?;
        let fresh = self
            .curves
            .peaks
            .job
            .fresh(&self.curves.peaks.key)
            .is_some();
        (*of == key).then_some((done, fresh))
    }

    // -- the inspector -----------------------------------------------------------------------

    pub fn draw_peaks_tab(&mut self, p: &mut Painter<'_>, ins: Rect) {
        self.draw_card_header(p, ins);
        self.draw_plot_tabs(p, ins);
        let th = p.th;
        let mut f = Flow {
            x: ins.x + INSPECTOR_PAD,
            w: ins.width - 2.0 * INSPECTOR_PAD,
            y: crate::plotstyleview::content_top(ins.y + INSPECTOR_PAD),
        };
        let Some(ws) = self.space().cloned() else {
            self.an_text(p, &mut f, "This plot has no worksheet data.", th.muted);
            return;
        };
        let head = |p: &mut Painter<'_>, f: &mut Flow, s: &str| {
            p.text(f.x, f.y + 7.0, s, 12.0, true, th.muted, HAlign::Left);
            f.y += 18.0;
        };
        if self.axes_exchanged(self.peaks_target().and_then(|t| t.1.graph)) {
            self.an_text(p, &mut f, crate::processview::NOT_OVER_TURNED, th.warn);
        }
        head(p, &mut f, "Baseline");
        let names: Vec<&str> = BaseMethod::ALL.iter().map(|m| m.name()).collect();
        let at = BaseMethod::ALL
            .iter()
            .position(|m| *m == ws.baseline.method);
        self.an_choices(p, &mut f, "base", &names, at, 3);
        self.draw_baseline_params(p, &mut f, &ws.baseline);
        if ws.baseline.method == BaseMethod::Anchors {
            self.an_text(
                p,
                &mut f,
                "Drag an anchor, click the line to add one, Backspace removes it.",
                th.muted,
            );
        }

        head(p, &mut f, "Peaks");
        self.an_number(
            p,
            &mut f,
            "sens",
            "Threshold",
            &format!("{} \u{d7} noise", short_number(ws.sensitivity)),
            true,
        );
        let track = rect(f.x, f.y, f.w, 18.0);
        let share = (ws.sensitivity / LEAST).ln() / (MOST / LEAST).ln();
        let knob = track.x + 7.0 + share.clamp(0.0, 1.0) * (track.width - 14.0);
        p.round(
            rect(track.x, track.y + 6.0, track.width, 6.0),
            3.0,
            Some(th.line),
            None,
        );
        p.circle(
            Point {
                x: knob,
                y: track.y + 9.0,
            },
            7.0,
            Some(th.accent),
            None,
        );
        self.curves.hits.push(("slider".into(), track));
        f.y += 26.0;
        let names: Vec<&str> = SHAPES.iter().map(|s| peaks::shape_name(*s)).collect();
        let at = SHAPES.iter().position(|s| *s == ws.shape);
        self.an_choices(p, &mut f, "shape", &names, at, 2);
        let b = rect(f.x, f.y, f.w, 23.0);
        self.an_button(p, "share", b, "One width for all", (ws.share_width, true));
        f.y += 30.0;

        let done = self.peaks_done().map(|(d, fresh)| (d.clone(), fresh));
        let (computed, fresh) = match done {
            None => {
                self.an_text(p, &mut f, "Computing\u{2026}", th.muted);
                (None, false)
            }
            Some((Err(e), _)) => {
                self.an_text(p, &mut f, &e, th.warn);
                (None, false)
            }
            Some((Ok(c), fresh)) => (Some(c), fresh),
        };
        let mut apply = false;
        if let Some(c) = &computed {
            let count = |n: usize| format!("{n} peak{}", if n == 1 { "" } else { "s" });
            let status = match (&c.fit, fresh) {
                (_, false) => "Computing\u{2026}".to_string(),
                (Some(Ok(fit)), true) if fit.converged => {
                    format!("{}, fit converged", count(fit.peaks.len()))
                }
                _ => count(c.peaks.len()),
            };
            self.an_text(p, &mut f, &status, th.muted);
            match c.blocked() {
                Some(why) => self.an_text(p, &mut f, &why, th.warn),
                None => apply = fresh,
            }
            for w in c.warnings() {
                self.an_text(p, &mut f, &w, th.warn);
            }
        }
        if let Some(why) = self.curves.refusal.clone() {
            self.an_text(p, &mut f, &why, th.warn);
        }
        let warned = computed.as_ref().is_some_and(|c| !c.warnings().is_empty());
        let label = if warned && apply {
            "Apply with these warnings"
        } else {
            "Apply"
        };
        let wide = f.w * 0.68;
        let b = rect(f.x, f.y, wide, 28.0);
        self.an_button(p, "apply", b, label, (apply, apply));
        let b = rect(f.x + wide + 6.0, f.y, f.w - wide - 6.0, 28.0);
        self.an_button(p, "reset", b, "Reset", (false, true));
        f.y += 36.0;
        if let Some(c) = computed {
            self.draw_peak_table(p, &mut f, &ws, &c);
        }
    }

    fn draw_peak_table(&mut self, p: &mut Painter<'_>, f: &mut Flow, ws: &Workspace, c: &Computed) {
        let th = p.th;
        let inks = match self.peaks_target().and_then(|(_, t)| t.graph) {
            Some((row, layer, plot)) => self.inks(row, layer, plot),
            None => Inks::over(Color::BLACK),
        };
        let fit = match &c.fit {
            Some(Ok(fit)) if fit.converged && fit.peaks.len() == ws.peaks.len() => Some(fit),
            _ => None,
        };
        let chosen = match self.curves.peaks.picked {
            Some(Picked::Peak(x)) => nearest(&ws.peaks, x),
            _ => None,
        };
        let pm = |v: Value| match v.error {
            Some(e) if e > 0.0 => match crate::numfmt::with_error(v.value, Some(e)) {
                (value, Some(e)) => format!("{value} \u{b1} {e}"),
                (value, None) => value,
            },
            _ => short_number(v.value),
        };
        for (k, cfg) in ws.peaks.iter().enumerate() {
            let top = f.y;
            let on = chosen == Some(k);
            let lines: Vec<(&str, String)> = match fit.map(|fit| &fit.peaks[k]) {
                Some(q) => vec![
                    ("Position", pm(q.center)),
                    ("Height", pm(q.height)),
                    ("Area", pm(q.area)),
                    ("FWHM", pm(q.fwhm)),
                ],
                None => vec![("Position", short_number(cfg.center))],
            };
            let away = self.centre_of(k).zip(self.shown_range());
            let away = away.is_some_and(|(x, (a, b))| x < a || x > b);
            let h = 20.0 + (lines.len() + usize::from(away)) as f64 * 16.0;
            let b = rect(f.x - 6.0, top, f.w + 12.0, h);
            if on {
                p.round(b, 8.0, Some(th.inset), None);
            }
            self.curves.hits.push((format!("row:{k}"), b));
            p.circle(
                Point {
                    x: f.x + 4.0,
                    y: top + 10.0,
                },
                4.0,
                Some(inks.peak(k)),
                None,
            );
            let shape = peaks::shape_name(cfg.shape.unwrap_or(ws.shape));
            p.text(
                f.x + 14.0,
                top + 10.0,
                &format!("Peak {} \u{b7} {shape}", k + 1),
                12.0,
                true,
                th.text,
                HAlign::Left,
            );
            f.y += 20.0;
            if away {
                let note = if on {
                    "Outside the shown range (on the graph)"
                } else {
                    "Outside the shown range: click to see it"
                };
                p.text(
                    f.x + 14.0,
                    f.y + 7.0,
                    note,
                    11.5,
                    false,
                    th.warn,
                    HAlign::Left,
                );
                f.y += 16.0;
            }
            for (name, value) in lines {
                p.text(
                    f.x + 14.0,
                    f.y + 7.0,
                    name,
                    11.5,
                    false,
                    th.muted,
                    HAlign::Left,
                );
                p.text(
                    f.x + f.w,
                    f.y + 7.0,
                    &value,
                    11.5,
                    false,
                    th.text,
                    HAlign::Right,
                );
                f.y += 16.0;
            }
            f.y += 4.0;
            if on {
                self.draw_peak_editor(p, f, ws, k);
            }
        }
    }

    fn draw_peak_editor(&mut self, p: &mut Painter<'_>, f: &mut Flow, ws: &Workspace, k: usize) {
        let th = p.th;
        let cfg = &ws.peaks[k];
        let names: Vec<&str> = SHAPES.iter().map(|s| peaks::shape_name(*s)).collect();
        let shape = cfg.shape.unwrap_or(ws.shape);
        let at = SHAPES.iter().position(|s| *s == shape);
        self.an_choices(p, f, "pshape", &names, at, 2);
        let text = |v: Option<f64>, none: &str| v.map_or(none.to_string(), short_number);
        self.an_number(
            p,
            f,
            "pos",
            "Hold position",
            &text(cfg.fix_center, "fitted"),
            false,
        );
        self.an_number(
            p,
            f,
            "width",
            "Hold width",
            &text(cfg.fix_width, "fitted"),
            false,
        );
        p.text(
            f.x,
            f.y + 7.0,
            "Bounds (empty: none)",
            11.5,
            false,
            th.muted,
            HAlign::Left,
        );
        f.y += 17.0;
        for (name, label, v) in [
            ("pos_lo", "Position from", cfg.center_bounds.0),
            ("pos_hi", "Position to", cfg.center_bounds.1),
            ("w_lo", "Width from", cfg.width_bounds.0),
            ("w_hi", "Width to", cfg.width_bounds.1),
        ] {
            self.an_number(p, f, name, label, &text(v, ""), false);
        }
        let b = rect(f.x, f.y, f.w, 23.0);
        self.an_button(p, "remove", b, "Remove this peak", (false, true));
        f.y += 30.0;
    }

    // -- input -------------------------------------------------------------------------------

    fn picked_peak(&self) -> Option<usize> {
        match self.curves.peaks.picked {
            Some(Picked::Peak(x)) => nearest(&self.space()?.peaks, x),
            _ => None,
        }
    }

    /// The X range the peak plot's axis shows.
    fn shown_range(&self) -> Option<(f64, f64)> {
        let (row, layer, _) = self.peaks_target()?.1.graph?;
        let Some(Window::Graph(g)) = self.window(row) else {
            return None;
        };
        let x = &g.layers.get(layer)?.x;
        Some((x.from.min(x.to), x.from.max(x.to)))
    }

    /// Where peak `k` is: its fitted position, else where it was found or put.
    fn centre_of(&self, k: usize) -> Option<f64> {
        let ws = self.space()?;
        let fitted = match self.peaks_done() {
            Some((Ok(c), _)) => match &c.fit {
                Some(Ok(f)) if f.converged && f.peaks.len() == ws.peaks.len() => {
                    Some(f.peaks[k].center.value)
                }
                _ => None,
            },
            _ => None,
        };
        fitted.or_else(|| ws.peaks.get(k).map(|p| p.center))
    }

    /// The chosen peak and its position, when the axis does not show it.
    pub fn chosen_outside(&self) -> Option<(usize, f64)> {
        let k = self.picked_peak()?;
        let x = self.centre_of(k)?;
        let (a, b) = self.shown_range()?;
        (x < a || x > b).then_some((k, x))
    }

    /// The whole curve with its baseline and fit, the shown range shaded and peak `k`
    /// marked. The graph's axis stays as it is.
    fn draw_overview(
        &self,
        p: &mut Painter<'_>,
        b: Rect,
        c: &Computed,
        inks: &Inks,
        k: usize,
        centre: f64,
    ) {
        let th = p.th;
        let (xs, ys) = (c.curve.x(), c.curve.y());
        p.round(b, 8.0, Some(Color::WHITE), Some(th.line));
        let ink = Color {
            r: 0x1D,
            g: 0x1D,
            b: 0x20,
            a: 255,
        };
        let title = format!(
            "Whole curve: peak {} at {} is outside the shown range",
            k + 1,
            short_number(centre)
        );
        p.text(b.x + 8.0, b.y + 11.0, &title, 11.0, true, ink, HAlign::Left);
        let area = rect(b.x + 8.0, b.y + 22.0, b.width - 16.0, b.height - 28.0);
        let (first, last) = (xs[0], xs[xs.len() - 1]);
        let (lo, hi) = ys.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |r, &y| {
            (r.0.min(y), r.1.max(y))
        });
        let span = |a: f64, b: f64| if b > a { b - a } else { 1.0 };
        let at_x = |x: f64| area.x + (x - first) / span(first, last) * area.width;
        let at = |x: f64, y: f64| Point {
            x: at_x(x),
            y: area.y + area.height - (y - lo) / span(lo, hi) * area.height,
        };
        p.clip(area);
        if let Some((from, to)) = self.shown_range() {
            let left = at_x(from).max(area.x);
            let right = at_x(to).min(area.x + area.width);
            let shade = rect(left, area.y, (right - left).max(0.0), area.height);
            p.round(shade, 0.0, Some(with_alpha(inks.baseline, 0.12)), None);
        }
        let line = |v: &[f64]| thinned(xs.iter().zip(v).map(|(&x, &y)| Some(at(x, y))));
        p.path(line(ys), None, Some(stroke(ink, 1.0)));
        p.path(line(&c.base), None, Some(stroke(inks.baseline, 1.0)));
        if let Some(Ok(f)) = &c.fit
            && f.converged
        {
            let sum: Vec<f64> = c.base.iter().zip(&f.fitted).map(|(b, f)| b + f).collect();
            p.path(line(&sum), None, Some(stroke(inks.result, 1.4)));
        }
        p.vline(at_x(centre), area.y, area.y + area.height, inks.peak(k));
        p.unclip();
    }

    pub fn peaks_click(&mut self, name: &str) {
        self.curves.refusal = None;
        let (head, arg) = name.split_once(':').unwrap_or((name, ""));
        let k: Option<usize> = arg.parse().ok();
        let chosen = self.picked_peak();
        match head {
            "base" => {
                if let Some(&m) = k.and_then(|k| BaseMethod::ALL.get(k)) {
                    self.choose_baseline(m);
                }
            }
            "shape" => {
                if let (Some(ws), Some(&s)) = (self.space_mut(), k.and_then(|k| SHAPES.get(k))) {
                    ws.shape = s;
                    ws.peaks.iter_mut().for_each(|p| p.shape = None);
                }
            }
            "share" => {
                if let Some(ws) = self.space_mut() {
                    ws.share_width = !ws.share_width;
                }
            }
            "pshape" => {
                if let (Some(ws), Some(i), Some(&s)) =
                    (self.space_mut(), chosen, k.and_then(|k| SHAPES.get(k)))
                {
                    ws.peaks[i].shape = Some(s);
                }
            }
            "row" => {
                let x = k.and_then(|k| self.space()?.peaks.get(k).map(|p| p.center));
                if let Some(x) = x {
                    let same = chosen == k;
                    self.curves.peaks.picked = (!same).then_some(Picked::Peak(x));
                }
            }
            "remove" => {
                if let (Some(ws), Some(i)) = (self.space_mut(), chosen) {
                    ws.remove(i);
                    self.curves.peaks.picked = None;
                }
            }
            "reset" => {
                if let Some((key, _)) = self.peaks_target() {
                    self.curves.peaks.spaces.remove(&key);
                    self.curves.peaks.picked = None;
                }
            }
            "apply" => self.apply_peaks(),
            "slider" => {}
            "sens+" => self.set_sensitivity(|s| s * 1.25),
            "sens-" => self.set_sensitivity(|s| s / 1.25),
            _ if head.ends_with(['+', '-']) => {
                let step = if head.ends_with('+') { 1 } else { -1 };
                let key = head.trim_end_matches(['+', '-']);
                if let Some(ws) = self.space_mut() {
                    change_baseline(&mut ws.baseline, key, Change::Step(step));
                }
            }
            field => {
                let text = self.peaks_field(field);
                self.curves.edit = Some((field.into(), TextEdit::new(&text)));
            }
        }
    }

    fn peaks_field(&self, field: &str) -> String {
        let Some(ws) = self.space() else {
            return String::new();
        };
        let cfg = self.picked_peak().map(|k| &ws.peaks[k]);
        let v = match field {
            "sens" => Some(ws.sensitivity),
            "pos" => cfg.and_then(|c| c.fix_center.or(Some(c.center))),
            "width" => cfg.and_then(|c| c.fix_width),
            "pos_lo" => cfg.and_then(|c| c.center_bounds.0),
            "pos_hi" => cfg.and_then(|c| c.center_bounds.1),
            "w_lo" => cfg.and_then(|c| c.width_bounds.0),
            "w_hi" => cfg.and_then(|c| c.width_bounds.1),
            _ => return baseline_text(&ws.baseline, field),
        };
        v.map_or_else(String::new, |v| v.to_string())
    }

    /// A typed number; `None` empties an optional field.
    pub fn peaks_typed(&mut self, field: &str, value: Option<f64>) {
        let chosen = self.picked_peak();
        let near = self
            .peaks_done()
            .and_then(|d| d.0.as_ref().ok().map(|c| peaks::near(c.curve.x())))
            .unwrap_or(0.0);
        let Some(ws) = self.space_mut() else { return };
        match (field, chosen) {
            ("sens", _) => {
                if let Some(v) = value {
                    ws.sensitivity = v.max(0.1);
                }
            }
            ("pos", Some(k)) => {
                ws.peaks[k].fix_center = value;
                if let Some(v) = value {
                    ws.place(k, v, near);
                    self.curves.peaks.picked = Some(Picked::Peak(v));
                }
            }
            ("width", Some(k)) => ws.peaks[k].fix_width = value.filter(|v| *v > 0.0),
            ("pos_lo", Some(k)) => ws.peaks[k].center_bounds.0 = value,
            ("pos_hi", Some(k)) => ws.peaks[k].center_bounds.1 = value,
            ("w_lo", Some(k)) => ws.peaks[k].width_bounds.0 = value,
            ("w_hi", Some(k)) => ws.peaks[k].width_bounds.1 = value,
            (key, _) => {
                if let Some(v) = value {
                    change_baseline(&mut ws.baseline, key, Change::Typed(v));
                }
            }
        }
    }

    fn set_sensitivity(&mut self, f: impl Fn(f64) -> f64) {
        if let Some(ws) = self.space_mut() {
            ws.sensitivity = f(ws.sensitivity).clamp(LEAST, MOST);
        }
    }

    pub fn slide_sensitivity(&mut self, track: Rect, x: f64) {
        let share = ((x - track.x - 7.0) / (track.width - 14.0).max(1.0)).clamp(0.0, 1.0);
        // Two digits: the steps of the slider are coarse enough to compute in between.
        let v = LEAST * (MOST / LEAST).powf(share);
        let unit = 10f64.powf(v.log10().floor() - 1.0);
        let v = (v / unit).round() * unit;
        self.set_sensitivity(|_| v);
    }

    /// A new method; anchors start on the curve's present baseline.
    fn choose_baseline(&mut self, m: BaseMethod) {
        // Anchors go where the axis shows the data: what is off the page cannot be dragged.
        let seen = self.peaks_target().and_then(|(_, t)| {
            let (row, layer, _) = t.graph?;
            let exodus_model::Window::Graph(g) = self.window(row)? else {
                return None;
            };
            let x = &g.layers.get(layer)?.x;
            Some((x.from.min(x.to), x.from.max(x.to)))
        });
        let seed = (m == BaseMethod::Anchors)
            .then(|| {
                let c = self.peaks_done()?.0.as_ref().ok()?.clone();
                let xs = c.curve.x();
                let n = xs.len();
                let flat = (0..n).all(|i| c.base_at(i) == 0.0);
                let (lo, hi) = seen.unwrap_or((xs[0], xs[n - 1]));
                let first = xs.partition_point(|&v| v < lo).min(n - 1);
                let last = xs.partition_point(|&v| v <= hi).saturating_sub(1);
                let (first, last) = if last > first {
                    (first, last)
                } else {
                    (0, n - 1)
                };
                let span = last - first;
                Some(
                    (0..6)
                        .map(|k| {
                            let i = first + k * span / 5;
                            // Without a baseline yet: the lowest point near the place.
                            let i = if flat {
                                let near = span / 20;
                                (i.saturating_sub(near).max(first)..=(i + near).min(last))
                                    .min_by(|&a, &b| c.curve.y()[a].total_cmp(&c.curve.y()[b]))
                                    .unwrap_or(i)
                            } else {
                                i
                            };
                            let y = if flat { c.curve.y()[i] } else { c.base_at(i) };
                            (xs[i], y)
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .flatten();
        let Some(ws) = self.space_mut() else { return };
        if let Some(mut seed) = seed
            && ws.baseline.method != BaseMethod::Anchors
        {
            seed.dedup_by(|a, b| a.0 == b.0);
            ws.baseline.anchors = seed;
        }
        ws.baseline.method = m;
        self.curves.peaks.picked = None;
    }

    pub fn peaks_key(&mut self, key: u16) -> bool {
        match key {
            crate::view::KEY_ESC => {
                if self.curves.peaks.picked.take().is_none() {
                    self.style.tab = PlotTab::Style;
                }
                true
            }
            51 => {
                match self.curves.peaks.picked {
                    Some(Picked::Anchor(k)) => {
                        if let Some(ws) = self.space_mut() {
                            if ws.baseline.anchors.len() > 2 && k < ws.baseline.anchors.len() {
                                ws.baseline.anchors.remove(k);
                            } else {
                                self.curves.refusal =
                                    Some("A baseline keeps two anchors at least".into());
                            }
                        }
                    }
                    Some(Picked::Peak(_)) => {
                        if let (Some(k), Some(ws)) = (self.picked_peak(), self.space_mut()) {
                            ws.remove(k);
                        }
                    }
                    None => return true,
                }
                self.curves.peaks.picked = None;
                true
            }
            _ => false,
        }
    }

    // -- the graph ---------------------------------------------------------------------------

    /// Room the residual strip takes under the page of graph `row`.
    pub fn strip_height(&self, row: usize) -> f64 {
        let open = self
            .peaks_target()
            .is_some_and(|(_, t)| t.graph.is_some_and(|g| g.0 == row));
        if open { STRIP } else { 0.0 }
    }

    /// Where the anchors and the peak handles sit on screen, each peak with its number: a peak
    /// the axis has no place for has no handle. A handle floats just above its peak's top.
    fn handles(&self, map: &PageMap) -> (Vec<Point>, Vec<(usize, Point)>) {
        let Some(ws) = self.space() else {
            return Default::default();
        };
        let anchors = if ws.baseline.method == BaseMethod::Anchors {
            ws.baseline
                .anchors
                .iter()
                .filter_map(|&(x, y)| map.at(x, y))
                .collect()
        } else {
            Vec::new()
        };
        let done = self.peaks_done().and_then(|d| d.0.as_ref().ok().cloned());
        let Some(c) = done else {
            return (anchors, Vec::new());
        };
        // A held peak is under the pointer; let go, it moves to where the fit puts it.
        let held = match self.drag {
            Drag::Curves(Held::Peak(x)) => nearest(&ws.peaks, x),
            _ => None,
        };
        let peaks = (0..ws.peaks.len())
            .filter_map(|k| {
                let (x, y) = if held == Some(k) {
                    let (x, xs) = (ws.peaks[k].center, c.curve.x());
                    (
                        x,
                        c.curve.y()[xs.partition_point(|&v| v < x).min(xs.len() - 1)],
                    )
                } else {
                    c.top_of(k, &ws.peaks)
                };
                let at = map.at(x, y)?;
                Some((
                    k,
                    Point {
                        x: at.x,
                        y: at.y - 9.0,
                    },
                ))
            })
            .collect();
        (anchors, peaks)
    }

    /// A press on the graph the workspace is open on. False when it is not for it.
    pub fn press_peaks(&mut self, row: usize, pos: Point, pl: Placement) -> bool {
        let Some((_, t)) = self.peaks_target() else {
            return false;
        };
        let Some((g_row, layer, plot)) = t.graph else {
            return false;
        };
        if g_row != row {
            return false;
        }
        let Some(map) = self.page_map(row, layer, plot, pl) else {
            return false;
        };
        let Some(before) = self.space().cloned() else {
            return false;
        };
        // The panel with the whole curve lies over the graph: a press on it is not for the data.
        if self.chosen_outside().is_some() && crate::layout::contains(overview_rect(map.clip), pos)
        {
            return true;
        }
        let close = |a: &Point| (a.x - pos.x).hypot(a.y - pos.y) <= 9.0;
        let (anchors, handles) = self.handles(&map);
        self.curves.peaks.before_drag = Some(before.clone());
        if let Some(k) = anchors.iter().position(close) {
            self.curves.peaks.picked = Some(Picked::Anchor(k));
            self.drag = Drag::Curves(Held::Anchor(k));
            return true;
        }
        if let Some(&(k, _)) = handles.iter().find(|(_, at)| close(at)) {
            let x = before.peaks[k].center;
            self.curves.peaks.picked = Some(Picked::Peak(x));
            self.drag = Drag::Curves(Held::Peak(x));
            return true;
        }
        if !crate::layout::contains(map.clip, pos) {
            return false;
        }
        let Some((x, y)) = map.data(pos) else {
            return false;
        };
        let done = self.peaks_done().and_then(|d| d.0.as_ref().ok().cloned());
        let on_baseline = before.baseline.method == BaseMethod::Anchors
            && done.as_ref().is_some_and(|c| {
                let xs = c.curve.x();
                let i = xs.partition_point(|&v| v < x).min(xs.len() - 1);
                map.at(x, c.base_at(i))
                    .is_some_and(|q| (q.y - pos.y).abs() <= 7.0)
            });
        if on_baseline {
            if let Some(ws) = self.space_mut() {
                ws.baseline.anchors.push((x, y));
                let k = ws.baseline.anchors.len() - 1;
                self.curves.peaks.picked = Some(Picked::Anchor(k));
                self.drag = Drag::Curves(Held::Anchor(k));
            }
        } else if let Some(c) = done {
            let near = peaks::near(c.curve.x());
            if let Some(ws) = self.space_mut() {
                ws.add(x, near);
                self.curves.peaks.picked = Some(Picked::Peak(x));
            }
        }
        true
    }

    /// The held anchor, peak or slider follows the pointer.
    pub fn drag_curves(&mut self, held: Held, pos: Point) {
        if let Held::Slider(track) = held {
            self.slide_sensitivity(track, pos.x);
            return;
        }
        let Some((_, t)) = self.peaks_target() else {
            return;
        };
        let Some((row, layer, plot)) = t.graph else {
            return;
        };
        let Some(pane) = self.ws.focused().current().map(|_| self.ws.focus) else {
            return;
        };
        let body = self.pane_views().into_iter().find(|v| v.id == pane);
        let Some(map) = body
            .and_then(|v| self.placement(pane, row, v.parts.body))
            .and_then(|pl| self.page_map(row, layer, plot, pl))
        else {
            return;
        };
        let Some((x, y)) = map.data(pos) else { return };
        let done = self.peaks_done().and_then(|d| d.0.as_ref().ok().cloned());
        let near = done.map_or(0.0, |c| peaks::near(c.curve.x()));
        let Some(ws) = self.space_mut() else { return };
        match held {
            Held::Anchor(k) => {
                // Two anchors cannot share an X.
                let taken = ws
                    .baseline
                    .anchors
                    .iter()
                    .enumerate()
                    .any(|(i, a)| i != k && a.0 == x);
                if let Some(a) = ws.baseline.anchors.get_mut(k)
                    && !taken
                {
                    *a = (x, y);
                }
            }
            Held::Peak(from) => {
                let Some(k) = nearest(&ws.peaks, from) else {
                    return;
                };
                let p = &mut ws.peaks[k];
                if (map.at(x, 0.0).map_or(0.0, |q| q.x)
                    - map.at(p.center, 0.0).map_or(0.0, |q| q.x))
                .abs()
                    < 2.0
                {
                    return;
                }
                ws.place(k, x, near);
                let p = &mut ws.peaks[k];
                if p.fix_center.is_some() {
                    p.fix_center = Some(x);
                }
                self.drag = Drag::Curves(Held::Peak(x));
                self.curves.peaks.picked = Some(Picked::Peak(x));
            }
            Held::Slider(_) => {}
        }
    }

    pub fn cancel_curves_drag(&mut self) {
        if let Some(before) = self.curves.peaks.before_drag.take()
            && let Some(ws) = self.space_mut()
        {
            *ws = before;
        }
    }

    /// Baseline, peaks, their sum and the residuals over the graph of tree row `row`.
    pub fn draw_peaks_overlay(&self, p: &mut Painter<'_>, row: usize, pl: Placement, body: Rect) {
        let Some((_, t)) = self.peaks_target() else {
            return;
        };
        let Some((g_row, layer, plot)) = t.graph else {
            return;
        };
        if g_row != row {
            return;
        }
        let Some(map) = self.page_map(row, layer, plot, pl) else {
            return;
        };
        let Some(ws) = self.space() else { return };
        let Some((Ok(c), _)) = self.peaks_done() else {
            return;
        };
        let th = p.th;
        let xs = c.curve.x();
        let (first, last) = (xs[0], xs[xs.len() - 1]);
        let base = |x: f64| c.base_between(x);
        let steps = (map.clip.width as usize).clamp(100, 1500);
        let fine: Vec<f64> = (0..=steps)
            .map(|i| first + (last - first) * i as f64 / steps as f64)
            .collect();
        p.clip(map.clip);
        let inks = self.inks(row, layer, plot);
        let fit = match &c.fit {
            Some(Ok(f)) => Some(f),
            _ => None,
        };
        // A fit that did not converge is shown faint: it is where it stopped, not a result.
        let faint = |color: Color| match fit {
            Some(f) if f.converged => color,
            _ => with_alpha(color, 0.35),
        };
        if ws.baseline.method != BaseMethod::Zero {
            cased(
                p,
                map.line(fine.iter().map(|&x| (x, base(x)))),
                inks.baseline,
                1.4,
            );
        }
        if let Some(fit) = fit {
            for k in 0..fit.peaks.len() {
                cased(
                    p,
                    map.line(fine.iter().map(|&x| (x, base(x) + fit.peak_at(k, x)))),
                    faint(inks.peak(k)),
                    1.2,
                );
            }
            let sum =
                |x: f64| base(x) + (0..fit.peaks.len()).map(|k| fit.peak_at(k, x)).sum::<f64>();
            cased(
                p,
                map.line(fine.iter().map(|&x| (x, sum(x)))),
                faint(inks.result),
                2.0,
            );
        }
        p.unclip();
        let (anchors, handles) = self.handles(&map);
        let chosen = self.curves.peaks.picked;
        let white = Color::WHITE;
        let on_page =
            |at: &Point| at.x >= map.clip.x - 1.0 && at.x <= map.clip.x + map.clip.width + 1.0;
        for (k, at) in anchors.iter().enumerate().filter(|a| on_page(a.1)) {
            let on = chosen == Some(Picked::Anchor(k));
            p.circle(
                *at,
                if on { 7.0 } else { 5.0 },
                Some(if on { th.accent } else { white }),
                Some(stroke(inks.baseline, 1.6)),
            );
        }
        let at_pick = self.picked_peak();
        for (k, tip) in handles.into_iter().filter(|a| on_page(&a.1)) {
            let color = inks.peak(k);
            if at_pick == Some(k) {
                p.circle(tip, 10.0, None, Some(stroke(th.accent, 2.0)));
            }
            p.circle(tip, 5.5, Some(color), Some(stroke(white, 1.5)));
        }

        if let Some((k, centre)) = self.chosen_outside() {
            self.draw_overview(p, overview_rect(map.clip), c, &inks, k, centre);
        }

        // Residuals, under the page, on the graph's own X.
        let strip = rect(
            map.clip.x,
            body.y + body.height + 6.0,
            map.clip.width,
            STRIP - 14.0,
        );
        p.round(strip, 6.0, Some(th.field), Some(th.line));
        let residuals: Vec<f64> = match fit {
            Some(f) if f.converged => (0..xs.len())
                .map(|i| c.curve.y()[i] - c.base[i] - f.fitted[i])
                .collect(),
            _ => Vec::new(),
        };
        let most = residuals.iter().fold(0.0f64, |a, v| a.max(v.abs()));
        let label = if residuals.is_empty() {
            "Residuals: no converged fit".to_string()
        } else {
            let most = crate::numfmt::sig(most, 3);
            format!("Residuals (data minus fit), strip spans \u{b1} {most}")
        };
        p.text(
            strip.x + 6.0,
            strip.y + 10.0,
            &label,
            11.0,
            false,
            th.muted,
            HAlign::Left,
        );
        let mid = strip.y + strip.height / 2.0 + 5.0;
        p.hline(strip.x, strip.x + strip.width, mid, th.line);
        if most > 0.0 {
            p.clip(strip);
            let line = thinned(xs.iter().zip(&residuals).map(|(&x, &r)| {
                map.at(x, 0.0).map(|q| Point {
                    x: q.x,
                    y: mid - r / most * (strip.height / 2.0 - 10.0),
                })
            }));
            p.path(line, None, Some(stroke(th.accent, 1.0)));
            p.unclip();
        }
    }

    // -- apply -------------------------------------------------------------------------------

    fn apply_peaks(&mut self) {
        self.curves_sync();
        let (Some((_, t)), Some(ws)) = (self.peaks_target(), self.space().cloned()) else {
            return;
        };
        let done = match self.peaks_done() {
            Some((Ok(c), true)) => Ok(c.clone()),
            Some((Err(e), true)) => Err(e.clone()),
            _ => Err("Still computing: Apply again when the fit shows".to_string()),
        };
        let written = done.and_then(|c| {
            let src = self.series(&t.curve)?;
            let applied = peaks::apply(&src, &ws, &c)?;
            let sheet = self.peak_sheet(&t, applied.table);
            let ys: Vec<(OutCol, Designation)> = applied
                .columns
                .into_iter()
                .map(|c| (c, Designation::Y))
                .collect();
            let draw = (0..ys.len()).collect();
            let label = format!("Peaks of column {}", t.curve.y.column);
            self.write_results(&t, &label, None, ys, (Place::Overlay, draw), sheet)
        });
        match written {
            Ok(()) => {
                self.curves.refusal = None;
                // The written curves take the place of the preview.
                self.style.tab = PlotTab::Style;
            }
            Err(e) => self.curves.refusal = Some(e),
        }
    }

    /// The table as a sheet with a name the book does not use.
    fn peak_sheet(&self, t: &Target, table: Vec<(String, String, TableData)>) -> Option<Worksheet> {
        let row = self.ref_row(&t.curve.y)?;
        let taken = crate::sheettabs::sheet_names(self.window(row));
        let name = (1..)
            .map(|k| match k {
                1 => "Peaks".to_string(),
                k => format!("Peaks{k}"),
            })
            .find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n)))?;
        let mut used = std::collections::BTreeSet::new();
        let columns = table
            .into_iter()
            .enumerate()
            .map(|(i, (long_name, units, data))| {
                let name = crate::sheetedit::next_name(&used);
                used.insert(name.clone());
                Column {
                    name,
                    long_name,
                    units,
                    comments: format!("Peak fit of column {}", t.curve.y.column),
                    designation: match (&data, i) {
                        (_, 0) => Designation::X,
                        (TableData::Text(_), _) => Designation::Label,
                        _ => Designation::Y,
                    },
                    data: match data {
                        TableData::Numbers(v) => ColumnData::Numeric(v),
                        TableData::Text(v) => ColumnData::Text(v),
                    },
                    ..Column::default()
                }
            })
            .collect();
        Some(Worksheet { name, columns })
    }
}

pub fn tip(head: &str) -> &'static str {
    match head {
        "base" => "How the baseline is found",
        "shape" => "Line shape of every peak",
        "pshape" => "Line shape of this peak",
        "share" => "Fit one width per shape instead of one per peak",
        "sens" | "slider" => "Smallest prominence of a found peak, in units of the noise",
        "row" => "Show what can be set for this peak",
        "pos" => "Type a position to hold it there; empty to fit it",
        "width" => "Type a full width to hold it; empty to fit it",
        "pos_lo" | "pos_hi" => "Bounds of the fitted position",
        "w_lo" | "w_hi" => "Bounds of the fitted width",
        "remove" => "Remove this peak (Backspace)",
        "reset" => "Forget every change made to this curve's workspace",
        _ => "Setting of the baseline",
    }
}
