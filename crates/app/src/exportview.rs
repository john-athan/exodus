//! File > Export Graph and Edit > Copy Graph: the sheet drawn over the window where the person
//! picks a format and a journal width, and what happens after: the native save panel, the file,
//! the pasteboard. What a file holds is `figexport.rs`; `docs/mac-app.md` describes the sheet.

use crate::figexport::{self, DPIS, FigFormat, PRESETS, Spec};
use crate::inspector::{property, segment, short};
use crate::paint::{Painter, inset, sans, with_alpha};
use crate::platform::{Event, MouseButton, Redraw, Request};
use crate::rows::Kind;
use crate::saveview::Purpose;
use crate::studio::{mid, rect};
use crate::symbols::Symbol;
use crate::textedit::{KEY_ENTER, KEY_ESC, KEY_RETURN, KEY_TAB, TextEdit};
use crate::view::Viewer;
use exodus_model::Window;
use exodus_scene::{Color, HAlign, Point, Rect, Scene, TextMetrics};
use std::path::{Path, PathBuf};

/// What a chip of the sheet sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chip {
    Format(FigFormat),
    /// A preset width, by index in [`PRESETS`].
    Preset(usize),
    Custom,
    Dpi(u32),
    /// The switch for a background that shows what the graph is put on.
    Transparent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportButton {
    Cancel,
    Export,
}

/// The export sheet of a window: closed (`row` is `None`) or open on the graph at tree `row`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Format,
    Width,
    Field,
    Dpi,
    Transparent,
    Cancel,
    Export,
}

#[derive(Debug)]
pub struct ExportState {
    pub row: Option<usize>,
    pub spec: Spec,
    pub custom: TextEdit,
    pub is_custom: bool,
    pub pending: Option<(usize, Spec)>,
    pub menu: bool,
    option: usize,
    focus: Option<Focus>,
    scroll: f64,
    over: Option<Point>,
}

impl Default for ExportState {
    fn default() -> Self {
        Self {
            row: None,
            spec: Spec {
                format: FigFormat::Png,
                width_mm: PRESETS[1].1,
                dpi: 600,
                transparent: false,
            },
            custom: TextEdit::new("114"),
            is_custom: false,
            pending: None,
            menu: false,
            option: 1,
            focus: None,
            scroll: 0.,
            over: None,
        }
    }
}

pub struct ExportGeom {
    pub panel: Rect,
    close: Rect,
    clip: Rect,
    max: f64,
    scroll: f64,
    preview: Option<Rect>,
    bands: Vec<Rect>,
    choice: Rect,
    menu: Option<Rect>,
    metrics: f64,
    spacing: f64,
    alerts: Vec<Vec<String>>,
    alert_box: Option<Rect>,
    info: Vec<(&'static str, String)>,
    issue: Option<String>,
    pub lines: Vec<String>,
    captions: Vec<(&'static str, f64)>,
    pub chips: Vec<(Chip, String, Rect)>,
    field: Option<Rect>,
    pub buttons: Vec<(ExportButton, Rect)>,
}

impl Viewer {
    /// Whether the export sheet is open.
    pub fn export_open(&self) -> bool {
        self.export.row.is_some()
    }

    /// The page of the graph in the focused pane, with its tree row.
    fn focused_page(&self) -> Option<(usize, &Scene)> {
        let t = self.ws.focused().current()?;
        if self.rows[t].kind != Kind::Graph || self.shows_origin_picture(t) {
            return None;
        }
        Some((t, self.graphs.get(&t)?.scene.as_ref()?))
    }

    pub fn graph_page_ready(&self) -> bool {
        self.focused_page().is_some()
    }

    /// File > Export Graph...: opens the sheet on the focused graph.
    pub fn open_export(&mut self) {
        let Some((row, _)) = self.focused_page() else {
            self.flash = Some(self.export_refusal("Export Graph"));
            return;
        };
        self.export.row = Some(row);
        self.export.menu = false;
        self.export.focus = None;
        self.export.over = None;
        self.export.scroll = 0.;
    }

    /// Edit > Copy Graph: the page as PDF and PNG for the pasteboard.
    pub fn copy_graph(&mut self) -> Vec<(&'static str, Vec<u8>)> {
        let Some((_, scene)) = self.focused_page() else {
            self.flash = Some(self.export_refusal("Copy Graph"));
            return Vec::new();
        };
        match figexport::pasteboard_items(scene) {
            Ok(items) => {
                self.flash = Some(
                    if crate::platform::WEB {
                        "Copied the graph as PNG"
                    } else {
                        "Copied the graph as PDF and PNG"
                    }
                    .into(),
                );
                items
            }
            Err(e) => {
                self.flash = Some(format!("The graph could not be copied: {e}"));
                Vec::new()
            }
        }
    }

    /// The width the sheet currently means, `None` while Custom holds no usable number.
    fn export_width(&self) -> Option<f64> {
        if self.export.is_custom {
            let w: f64 = self
                .export
                .custom
                .text
                .trim()
                .replace(',', ".")
                .parse()
                .ok()?;
            (figexport::WIDTH_RANGE.0..=figexport::WIDTH_RANGE.1)
                .contains(&w)
                .then_some(w)
        } else {
            Some(self.export.spec.width_mm)
        }
    }

    fn export_spec(&self) -> Option<Spec> {
        Some(Spec {
            width_mm: self.export_width()?,
            ..self.export.spec
        })
    }

    fn graph_label(&self, row: usize) -> (String, String) {
        match self.window(row) {
            Some(Window::Graph(g)) => {
                let name = self.row_labels(row).0;
                let label = if g.label.trim().ends_with("- Copy") {
                    String::new()
                } else {
                    g.label.clone()
                };
                (label, name)
            }
            _ => (String::new(), self.rows[row].text.clone()),
        }
    }

    fn formats() -> &'static [FigFormat] {
        if crate::platform::WEB {
            &[FigFormat::Svg, FigFormat::Png]
        } else {
            &FigFormat::ALL
        }
    }

    fn width_choice(&self) -> usize {
        if self.export.is_custom {
            return PRESETS.len();
        }
        PRESETS
            .iter()
            .position(|&(_, w)| (w - self.export.spec.width_mm).abs() < 0.0001)
            .unwrap_or(PRESETS.len())
    }

    fn choice_name(i: usize) -> String {
        PRESETS.get(i).map_or_else(
            || "Custom".to_string(),
            |&(name, mm)| format!("{} · {mm} mm", if i == 1 { "1.5 columns" } else { name }),
        )
    }

    pub fn describe_export(&self) -> String {
        use Focus::*;
        let s = &self.export;
        if s.menu {
            return format!("Print width. {}", Self::choice_name(s.option));
        }
        let active = match s.focus {
            Some(Format) => format!("Format. {}", s.spec.format.label()),
            Some(Width) => format!("Print width. {}", Self::choice_name(self.width_choice())),
            Some(Field) => format!("Custom width. {} mm", s.custom.text),
            Some(Dpi) => format!("Resolution. {} dpi", s.spec.dpi),
            Some(Transparent) => format!(
                "Transparent background. {}",
                if s.spec.transparent { "On" } else { "Off" }
            ),
            Some(Cancel) => "Cancel".into(),
            Some(Export) => format!("Export {}", s.spec.format.label()),
            None => format!(
                "Export {}. {}, {} mm",
                s.row.map_or_else(String::new, |row| self.row_labels(row).0),
                s.spec.format.label(),
                s.spec.width_mm
            ),
        };
        let alert = self.export_issue().or_else(|| {
            let row = s.row?;
            self.graph_issue(row)
                .map(|_| self.assessment(row).summary(true))
        });
        alert.map_or_else(|| active.clone(), |msg| format!("{active}. {msg}"))
    }

    fn export_issue(&self) -> Option<String> {
        let row = self.export.row?;
        let scene = self.graphs.get(&row)?.scene.as_ref()?;
        let Some(spec) = self.export_spec() else {
            return Some(format!(
                "Type a width from {} to {} mm",
                figexport::WIDTH_RANGE.0,
                figexport::WIDTH_RANGE.1
            ));
        };
        if !Self::formats().contains(&spec.format) {
            return Some("Choose an available format.".into());
        }
        if spec.format.raster() {
            let (w, h) = figexport::pixels(scene, &spec);
            if w > 16_384 || h > 16_384 {
                return Some("Over 16,384 px. Reduce the width or resolution.".into());
            }
        }
        None
    }

    pub fn export_geom(&self) -> Option<ExportGeom> {
        let row = self.export.row?;
        let scene = self.graphs.get(&row)?.scene.as_ref()?;
        let (sw, sh) = (self.size.width, self.size.height);
        let narrow = sw < 700.;
        let pad = if sw < 520. { 16. } else { 24. };
        let gap = if narrow { 8. } else { 22. };
        let w = (sw - 2. * gap).clamp(0., if narrow { 478. } else { 912. });
        let h = (sh - 2. * gap).clamp(0., if narrow { 792. } else { 586. });
        let panel = rect((sw - w) * 0.5, (sh - h) * 0.5, w, h);
        let edge = panel.x + w - pad;
        let header = if h < 460. {
            52.
        } else if narrow {
            58.
        } else {
            73.
        };
        let footer = if h < 460. { 56. } else { 72. };
        let content = rect(
            panel.x + pad,
            panel.y + header,
            w - pad * 2.,
            h - header - footer,
        );
        let close = rect(edge - 39., panel.y + header / 2. - 20., 40., 40.);
        let ctl = if narrow {
            content.width
        } else {
            287_f64.min(content.width * 0.46)
        };
        let x = edge - ctl;
        let note = self.assessment(row);
        let warning =
            (note.level != exodus_opj::fidelity::Fidelity::Faithful).then(|| note.summary(true));
        let issue = self.export_issue();
        let small = self
            .export_width()
            .and_then(|mm| figexport::smallest_text_pt(scene, mm))
            .is_some_and(|pt| pt < figexport::SMALL_PT);
        let explain = if let Some(problem) = &issue {
            Some(problem.clone())
        } else if small {
            Some("Small text may be hard to read in print.".into())
        } else {
            None
        };
        let wrap = |s: &str| {
            crate::paint::wrap_width(s, (ctl - 46.).max(40.), &|s| {
                self.ui.width(&sans(s, 12., false, Color::BLACK))
            })
        };
        let alerts: Vec<Vec<String>> = warning
            .as_deref()
            .into_iter()
            .chain(explain.as_deref())
            .map(wrap)
            .collect();
        let alert_h = alerts
            .iter()
            .map(|a| 24. + a.len() as f64 * 16.)
            .sum::<f64>();
        let raster = self.export.spec.format.raster();
        let compact = narrow || content.height < 416.;
        let interval = if compact { 68. } else { 78. };
        let switch_h = 30.;
        let controls_h = interval * if raster { 3. } else { 2. }
            + switch_h
            + if compact { 95. } else { 105. }
            + alert_h;
        let preview_h = if narrow {
            (content.height - controls_h - 12.).clamp(0., 286.)
        } else {
            content.height
        };
        let has_preview = preview_h >= 88.;
        let preview = if has_preview {
            if narrow {
                Some(Rect {
                    height: preview_h,
                    ..content
                })
            } else {
                Some(Rect {
                    width: content.width - ctl - 24.,
                    ..content
                })
            }
        } else {
            None
        };
        let top = content.y
            + if narrow && has_preview {
                preview_h + 12.
            } else {
                0.
            };
        let clip = rect(
            x - 5.,
            top - 3.,
            ctl + 12.,
            content.height - (top - content.y) + 6.,
        );
        // Keep omissions beside the preview in a short landscape window.
        let mut clip = clip;
        let mut preview = preview;
        let bottom = content.y + content.height;
        let alert_box = if alert_h > 0. && alert_h < content.height * 0.52 {
            if !narrow
                && controls_h > content.height
                && let Some(tray) = preview.as_mut()
                && tray.width >= ctl
            {
                tray.height = (tray.height - alert_h - 5.).max(0.);
                Some(rect(tray.x, bottom - alert_h, tray.width, alert_h))
            } else {
                clip.height = (clip.height - alert_h).max(0.);
                let y = (top + controls_h - alert_h).min(bottom - alert_h);
                Some(rect(x, y, ctl, alert_h))
            }
        } else {
            None
        };
        let max = (controls_h - clip.height + 6. - if alert_box.is_some() { alert_h } else { 0. })
            .max(0.);
        let scroll = self.export.scroll.clamp(0., max);
        let start = top - scroll;
        let row_h = if compact { 36. } else { 34. };
        let mut chips = vec![];
        let mut captions = vec![];
        let mut bands = vec![];
        let mut band = |i: usize, cap: &'static str, values: Vec<(Chip, String)>| {
            let y = start + i as f64 * interval;
            captions.push((cap, y + 10.));
            let b = rect(x, y + if compact { 23. } else { 28. }, ctl, row_h);
            bands.push(b);
            let bw = (ctl - 6.).max(0.) / values.len() as f64;
            for (j, (c, s)) in values.into_iter().enumerate() {
                chips.push((
                    c,
                    s,
                    rect(b.x + 3. + j as f64 * bw, b.y + 3., bw, b.height - 6.),
                ))
            }
        };
        band(
            0,
            "Format",
            Self::formats()
                .iter()
                .map(|f| (Chip::Format(*f), f.label().into()))
                .collect(),
        );
        if raster {
            band(
                2,
                "Resolution",
                DPIS.iter()
                    .map(|d| (Chip::Dpi(*d), format!("{d} dpi")))
                    .collect(),
            )
        }
        captions.push(("Print width", start + interval + 10.));
        let choice = rect(
            x,
            start + interval + if compact { 23. } else { 28. },
            if self.export.is_custom {
                ctl * 0.47
            } else {
                ctl
            },
            row_h,
        );
        let field = self
            .export
            .is_custom
            .then(|| rect(x + ctl * 0.47 + 11., choice.y, ctl * 0.53 - 43., row_h));
        let switch = start + if raster { 3. } else { 2. } * interval;
        chips.push((
            Chip::Transparent,
            "Transparent background".into(),
            rect(x, switch + 2., ctl, switch_h - 4.),
        ));
        let metrics = switch + switch_h;
        let mut lines = vec!["Export Graph".to_owned(), self.row_labels(row).0];
        let mut info = vec![];
        if let Some(spec) = self.export_spec() {
            let w = spec.width_mm;
            let mm = figexport::trim(figexport::height_mm(scene, w));
            lines.push(figexport::size_text(scene, &spec));
            info.push(("Page size", format!("{w} × {mm} mm")));
            if spec.transparent {
                lines.push("Transparent background".into());
            }
            if raster {
                let (pw, ph) = figexport::pixels(scene, &spec);
                info.push(("Image size", format!("{pw} × {ph} px")))
            } else {
                info.push(("Output", "Vector".to_string()));
                lines.push("Vector: text stays text".into());
            }
            if let Some((s, _)) = figexport::readability(scene, w) {
                lines.push(s)
            }
            let size = figexport::smallest_text_pt(scene, w)
                .map_or("No text".into(), |pt| format!("{pt:.1} pt"));
            info.push(("Smallest text", size))
        }
        for alert in &alerts {
            lines.push(alert.join(" "))
        }
        let by = panel.y + h - footer / 2.;
        let bh = if narrow { 41. } else { 36. };
        let bw = 122.0_f64.min(ctl * 0.58);
        let buttons = vec![
            (ExportButton::Export, rect(edge - bw, by - bh / 2., bw, bh)),
            (
                ExportButton::Cancel,
                rect(edge - bw - 91., by - bh / 2., 82., bh),
            ),
        ];
        let spacing = if compact { 26. } else { 29. };
        let mut popup = None;
        if self.export.menu {
            let height = 4. * 38. + 12.;
            let menu = rect(
                x,
                (choice.y + choice.height + 5.)
                    .min(panel.y + h - 14. - height)
                    .max(panel.y + 6.),
                ctl,
                height,
            );
            for i in 0..=PRESETS.len() {
                let cmd = if i < PRESETS.len() {
                    Chip::Preset(i)
                } else {
                    Chip::Custom
                };
                chips.push((
                    cmd,
                    Self::choice_name(i),
                    rect(x + 5., menu.y + 6. + i as f64 * 38., ctl - 10., 38.),
                ));
            }
            popup = Some(menu)
        }
        Some(ExportGeom {
            panel,
            close,
            clip,
            max,
            scroll,
            preview,
            bands,
            choice,
            menu: popup,
            metrics,
            spacing,
            alerts,
            alert_box,
            info,
            issue,
            lines,
            captions,
            chips,
            field,
            buttons,
        })
    }

    fn chip_selected(&self, chip: Chip) -> bool {
        match chip {
            Chip::Format(f) => self.export.spec.format == f,
            Chip::Preset(i) => {
                !self.export.is_custom && (self.export.spec.width_mm - PRESETS[i].1).abs() < 1e-9
            }
            Chip::Custom => self.export.is_custom,
            Chip::Dpi(d) => self.export.spec.dpi == d,
            Chip::Transparent => self.export.spec.transparent,
        }
    }

    pub fn draw_export_sheet(&self, p: &mut Painter<'_>) {
        let Some(g) = self.export_geom() else { return };
        let Some(row) = self.export.row else { return };
        let th = p.th;
        let over = |b| self.export.over.is_some_and(|at| inside(b, at));
        let b = g.panel;
        let narrow = self.size.width < 700.;
        let pad = if self.size.width < 520. { 16. } else { 24. };
        self.modal(p, b, if narrow { 21. } else { 25. });
        p.clip(b);
        short(
            p,
            rect(b.x + pad, mid(g.close).y - 18., b.width - 73. - pad, 36.),
            &format!("Export {}", self.row_labels(row).0),
            19.,
            true,
            th.text,
            HAlign::Left,
        );
        crate::sheets::close(p, g.close, over(g.close));
        if let Some(tray) = g.preview
            && let Some(scene) = self.graphs.get(&row).and_then(|v| v.scene.as_ref())
        {
            p.round(tray, 16., Some(th.well), Some(with_alpha(th.line, 0.64)));
            let margin = if narrow { 11. } else { 29. };
            let mut area = inset(tray, margin);
            area.height = (area.height - if narrow { 20. } else { 25. }).max(0.);
            let page = crate::compare::fit(scene.width, scene.height, area);
            crate::compare::paper(p, scene, page);
            if self
                .motion
                .overlay_amount(crate::animate::Overlay::Export)
                .is_none()
            {
                p.keep_page(self.graphs[&row].serial, page);
            }
            let name = if self.assessment(row).level == exodus_opj::fidelity::Fidelity::Incomplete {
                "Exodus drawing · Incomplete"
            } else {
                "Exodus drawing · Preview"
            };
            p.text(
                mid(tray).x,
                tray.y + tray.height - if narrow { 14. } else { 28. },
                name,
                12.,
                false,
                th.muted,
                HAlign::Center,
            )
        }
        let x = g.choice.x;
        let w = g.clip.width - 12.;
        let ring = |p: &mut Painter<'_>, r: Rect| p.round(inset(r, -2.), 10., None, Some(th.link));
        p.clip(g.clip);
        for &(s, y) in &g.captions {
            p.text(x, y, s, 13., true, th.text, HAlign::Left)
        }
        for (i, &track) in g.bands.iter().enumerate() {
            p.round(track, 10., Some(th.inset), Some(with_alpha(th.line, 0.6)));
            if self.export.focus == Some(if i == 0 { Focus::Format } else { Focus::Dpi }) {
                ring(p, track)
            }
        }
        for (chip, label, r) in &g.chips {
            if matches!(chip, Chip::Preset(_) | Chip::Custom) {
                continue;
            }
            if *chip == Chip::Transparent {
                let on = self.chip_selected(*chip);
                let b = rect(r.x, mid(*r).y - 9., 18., 18.);
                let fill = if on { th.accent } else { th.field };
                p.round(b, 5., Some(fill), Some(th.line));
                if on {
                    p.symbol(Symbol::Check, mid(b).x, mid(b).y, 13., Color::WHITE)
                }
                if self.export.focus == Some(Focus::Transparent) {
                    ring(p, b)
                }
                short(
                    p,
                    rect(r.x + 27., r.y, r.width - 27., r.height),
                    label,
                    13.,
                    false,
                    th.text,
                    HAlign::Left,
                );
                continue;
            }
            let chosen = self.chip_selected(*chip);
            segment(p, *r, chosen, over(*r));
            short(p, *r, label, 13., chosen, th.text, HAlign::Center);
        }
        let choice = g.choice;
        p.round(
            choice,
            10.,
            Some(if over(choice) { th.selected } else { th.well }),
            Some(th.line),
        );
        if self.export.focus == Some(Focus::Width) {
            ring(p, choice)
        }
        short(
            p,
            rect(x + 13., choice.y, choice.width - 42., choice.height),
            &Self::choice_name(self.width_choice()),
            13.,
            false,
            th.text,
            HAlign::Left,
        );
        p.symbol(
            Symbol::Down,
            x + choice.width - 16.,
            mid(choice).y,
            15.,
            th.text,
        );
        if let Some(r) = g.field {
            if self.export.focus == Some(Focus::Field) {
                self.edit_box(p, r, &self.export.custom, self.export_width().is_none())
            } else {
                p.round(r, 8., Some(th.field), Some(th.line));
                short(
                    p,
                    inset(r, 7.),
                    &self.export.custom.text,
                    13.,
                    false,
                    th.text,
                    HAlign::Left,
                )
            }
            p.text(x + w, mid(r).y, "mm", 12., false, th.muted, HAlign::Right)
        }
        p.hline(x, x + w, g.metrics + 1., th.line);
        let mut y = g.metrics + 12.;
        for &(name, ref value) in &g.info {
            property(p, rect(x, y, w, g.spacing), name, value);
            y += g.spacing;
        }
        let (ax, aw) = if let Some(b) = g.alert_box {
            p.unclip();
            p.clip(b);
            y = b.y;
            (b.x, b.width)
        } else {
            (x, w)
        };
        for alert in &g.alerts {
            y += 6.;
            let h = 18. + alert.len() as f64 * 16.;
            p.round(rect(ax, y, aw, h), 10., Some(th.amber), None);
            p.symbol(Symbol::Warning, ax + 18., y + 17., 16., th.warn);
            for (i, line) in alert.iter().enumerate() {
                p.text(
                    ax + 33.,
                    y + 17. + i as f64 * 16.,
                    line,
                    12.,
                    false,
                    th.warn,
                    HAlign::Left,
                );
            }
            y += h;
        }
        p.unclip();
        if g.max > 0. {
            let h = (g.clip.height.powi(2) / (g.clip.height + g.max)).max(25.);
            p.round(
                rect(
                    x + w + 7.,
                    g.clip.y + (g.clip.height - h) * g.scroll / g.max,
                    4.,
                    h,
                ),
                2.,
                Some(with_alpha(th.muted, 0.4)),
                None,
            );
        }
        for &(cmd, b) in &g.buttons {
            let primary = cmd == ExportButton::Export;
            let name = if primary {
                format!("Export {}…", self.export.spec.format.label())
            } else {
                "Cancel".to_string()
            };
            let ink = if primary && g.issue.is_none() {
                p.primary(b, over(b));
                Color::WHITE
            } else {
                p.round(
                    b,
                    b.height / 2.,
                    Some(if over(b) && !primary {
                        th.selected
                    } else {
                        th.inset
                    }),
                    None,
                );
                if primary { th.muted } else { th.text }
            };
            if self.export.focus
                == Some(if primary {
                    Focus::Export
                } else {
                    Focus::Cancel
                })
            {
                p.round(inset(b, -3.), b.height * 0.5 + 3., None, Some(th.link))
            }
            short(p, b, &name, 13., primary, ink, HAlign::Center);
        }
        if let Some(menu) = g.menu {
            p.lift(menu, 13., false);
            p.round(menu, 13., Some(th.raised), Some(th.line));
            for (chip, name, r) in &g.chips {
                let i = match *chip {
                    Chip::Preset(i) => i,
                    Chip::Custom => PRESETS.len(),
                    _ => continue,
                };
                let active = i == self.export.option;
                if active {
                    p.round(*r, 8., Some(th.selected), None)
                }
                if self.chip_selected(*chip) {
                    p.symbol(Symbol::Check, r.x + 15., mid(*r).y, 15., th.link)
                }
                short(
                    p,
                    rect(r.x + 30., r.y, r.width - 42., r.height),
                    name,
                    13.,
                    active,
                    th.text,
                    HAlign::Left,
                );
            }
        }
        p.unclip();
    }

    fn width_menu(&mut self, open: bool) {
        self.export.menu = open;
        self.export.focus = Some(Focus::Width);
        self.export.option = self.width_choice();
    }

    fn option_at(g: &ExportGeom, pos: Point) -> Option<usize> {
        g.chips.iter().find_map(|(c, _, b)| {
            if !inside(*b, pos) {
                return None;
            }
            match c {
                Chip::Preset(i) => Some(*i),
                Chip::Custom => Some(PRESETS.len()),
                _ => None,
            }
        })
    }

    fn pick_width(&mut self, i: usize) {
        self.export.menu = false;
        self.press_chip(if i < PRESETS.len() {
            Chip::Preset(i)
        } else {
            Chip::Custom
        })
    }

    fn export_key(&mut self, key: u16, text: &str, mods: crate::platform::Modifiers) {
        use Focus::*;
        let n = PRESETS.len() + 1;
        if self.export.menu {
            match key {
                KEY_ESC => self.width_menu(false),
                KEY_ENTER | KEY_RETURN | 49 => self.pick_width(self.export.option),
                KEY_TAB => self.width_menu(false),
                123 | 126 => self.export.option = (self.export.option + n - 1) % n,
                124 | 125 => self.export.option = (self.export.option + 1) % n,
                _ => {}
            }
            return;
        }
        let focus = self.export.focus;
        match key {
            KEY_ESC => self.press_export(ExportButton::Cancel),
            KEY_TAB => {
                let mut all = vec![Format, Width];
                if self.export.is_custom {
                    all.push(Field)
                }
                if self.export.spec.format.raster() {
                    all.push(Dpi)
                }
                all.extend([Transparent, Cancel, Export]);
                let len = all.len();
                let next = all.iter().position(|f| Some(*f) == focus).map_or(
                    if mods.shift { len - 1 } else { 0 },
                    |i| {
                        if mods.shift {
                            (i + len - 1) % len
                        } else {
                            (i + 1) % len
                        }
                    },
                );
                self.export.focus = Some(all[next]);
                if self.export.focus == Some(Field) {
                    self.export.custom = TextEdit::new(&self.export.custom.text)
                }
                self.export.scroll = match self.export.focus {
                    Some(Format) => 0.,
                    Some(Cancel | Export) => f64::MAX,
                    _ => self.export.scroll,
                };
                if let Some(g) = self.export_geom() {
                    let r = if self.export.focus == Some(Dpi) {
                        g.bands.last().copied()
                    } else if matches!(self.export.focus, Some(Field | Width)) {
                        Some(g.choice)
                    } else {
                        None
                    };
                    if let Some(r) = r {
                        let top = r.y - 29. - g.clip.y;
                        let bottom = r.y + r.height - g.clip.y - g.clip.height + 4.;
                        self.export.scroll =
                            (g.scroll + top.min(0.) + bottom.max(0.)).clamp(0., g.max)
                    }
                }
            }
            KEY_RETURN | KEY_ENTER | 49 if focus == Some(Cancel) => {
                self.press_export(ExportButton::Cancel)
            }
            KEY_RETURN | KEY_ENTER | 49 if focus == Some(Width) => self.width_menu(true),
            49 if focus == Some(Transparent) => self.press_chip(Chip::Transparent),
            KEY_RETURN | KEY_ENTER | 49 if focus != Some(Field) || key != 49 => {
                self.press_export(ExportButton::Export)
            }
            _ if focus == Some(Field) && self.export.is_custom => {
                if mods.cmd && key == crate::view::KEY_Z {
                    self.export.custom.revert();
                    return;
                }
                let mut edit = self.export.custom.clone();
                edit.key(text, key, mods.shift, mods.cmd);
                if edit.text.len() <= 10
                    && edit
                        .text
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == ',' || c == '.')
                {
                    self.export.custom = edit
                }
            }
            123..=126 => {
                let forward = matches!(key, 124 | 125);
                let next = |i: usize, n: usize| {
                    if forward {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    }
                };
                match focus.unwrap_or(Format) {
                    Format => {
                        let formats = Self::formats();
                        let i = formats
                            .iter()
                            .position(|&f| f == self.export.spec.format)
                            .unwrap_or(0);
                        self.press_chip(Chip::Format(formats[next(i, formats.len())]));
                    }
                    Width => self.width_menu(true),
                    Dpi => {
                        let i = DPIS
                            .iter()
                            .position(|&d| d == self.export.spec.dpi)
                            .unwrap_or(0);
                        self.press_chip(Chip::Dpi(DPIS[next(i, DPIS.len())]));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub fn export_sheet_event(&mut self, e: &Event) -> Option<Redraw> {
        self.export.row?;
        match e {
            Event::KeyDown {
                text, key, mods, ..
            } => self.export_key(*key, text, *mods),
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                let g = self.export_geom()?;
                if inside(g.close, *pos) {
                    self.press_export(ExportButton::Cancel)
                } else if self.export.menu {
                    if let Some(i) = Self::option_at(&g, *pos) {
                        self.pick_width(i)
                    } else {
                        self.width_menu(false)
                    }
                } else if let Some(&(b, _)) = g.buttons.iter().find(|(_, r)| inside(*r, *pos)) {
                    self.press_export(b)
                } else if inside(g.clip, *pos) {
                    if inside(g.choice, *pos) {
                        self.width_menu(true)
                    } else if let Some((c, _, _)) =
                        g.chips.iter().find(|(_, _, r)| inside(*r, *pos))
                    {
                        self.press_chip(*c)
                    } else if let Some(b) = g.field
                        && inside(b, *pos)
                    {
                        self.export.focus = Some(Focus::Field);
                        let ui = self.ui;
                        self.export.custom.place(pos.x - b.x - 9., &|s| {
                            ui.width(&sans(s, 13., false, Color::BLACK))
                        })
                    }
                }
            }
            Event::MouseMove { pos, .. } => {
                let g = self.export_geom()?;
                let hit = Self::option_at(&g, *pos);
                if let Some(i) = hit {
                    self.export.option = i
                }
                self.export.over = Some(*pos);
                use crate::platform::Cursor;
                self.cursor = if inside(g.close, *pos)
                    || hit.is_some()
                    || g.buttons.iter().any(|(_, b)| inside(*b, *pos))
                    || (!self.export.menu
                        && (inside(g.choice, *pos)
                            || g.chips.iter().any(|(_, _, b)| inside(*b, *pos))))
                {
                    Cursor::PointingHand
                } else if g.field.is_some_and(|b| inside(b, *pos)) {
                    Cursor::IBeam
                } else {
                    Cursor::Arrow
                };
            }
            Event::Scroll { dy, .. } => {
                if let Some(g) = self.export_geom() {
                    self.export.scroll = (g.scroll - dy).clamp(0., g.max)
                }
            }
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => return None,
            _ => return Some(Redraw::No),
        }
        Some(Redraw::Yes)
    }

    pub fn press_chip(&mut self, chip: Chip) {
        self.export.menu = false;
        self.export.focus = Some(match chip {
            Chip::Format(f) => {
                if !Self::formats().contains(&f) {
                    return;
                }
                self.export.spec.format = f;
                Focus::Format
            }
            Chip::Preset(i) => {
                self.export.is_custom = false;
                self.export.spec.width_mm = PRESETS[i].1;
                Focus::Width
            }
            Chip::Custom => {
                let w = self.export_width().unwrap_or(self.export.spec.width_mm);
                self.export.custom = TextEdit::new(&w.to_string());
                self.export.is_custom = true;
                Focus::Field
            }
            Chip::Dpi(d) => {
                self.export.spec.dpi = d;
                Focus::Dpi
            }
            Chip::Transparent => {
                self.export.spec.transparent = !self.export.spec.transparent;
                Focus::Transparent
            }
        })
    }

    pub fn press_export(&mut self, b: ExportButton) {
        match b {
            ExportButton::Cancel => self.export.row = None,
            ExportButton::Export => {
                if self.export_issue().is_some() {
                    self.export.scroll = f64::MAX;
                    return;
                }
                let (Some(row), Some(spec)) = (self.export.row, self.export_spec()) else {
                    return;
                };
                self.export.spec = spec;
                self.export.is_custom = false;
                self.export.row = None;
                let (label, name) = self.graph_label(row);
                self.export.pending = Some((row, spec));
                self.save.requests.push(Request::SavePanel {
                    directory: self
                        .save
                        .doc
                        .as_ref()
                        .and_then(|d| d.path.parent().map(Path::to_path_buf)),
                    name: format!(
                        "{}.{}",
                        figexport::file_stem(&label, &name),
                        spec.format.ext()
                    ),
                    extension: spec.format.ext().to_string(),
                });
                self.save.panel = Some(Purpose::Export);
            }
        }
    }

    /// The save panel of an export closed with `chosen` (or was cancelled).
    pub fn export_panel_done(&mut self, chosen: Option<PathBuf>) {
        let Some((row, spec)) = self.export.pending.take() else {
            return;
        };
        let Some(chosen) = chosen else { return };
        let target = crate::save::target_path(&chosen, spec.format.ext());
        match self.export_to(row, &spec, &target) {
            Ok(note) => self.flash = Some(note),
            Err(e) => self.flash = Some(format!("Nothing was exported: {e}")),
        }
    }

    /// Why `what` (Export Graph or Copy Graph) does nothing now.
    fn export_refusal(&self, what: &str) -> String {
        match self.ws.focused().current() {
            Some(t) if self.shows_origin_picture(t) => format!(
                "{what} is unavailable for a stored preview. Only an Exodus drawing can be exported."
            ),
            _ => format!("{what} needs a graph in focus"),
        }
    }

    /// Writes graph `row` as `spec` says to `target`; the note says what was written. A graph
    /// that shows Origin's picture exports that picture, as PNG only.
    pub fn export_to(&mut self, row: usize, spec: &Spec, target: &Path) -> Result<String, String> {
        if self.shows_origin_picture(row) {
            if spec.format != FigFormat::Png {
                return Err(
                    "Exodus cannot draw this graph; only Origin's picture of it exports, as PNG"
                        .into(),
                );
            }
            let png = self
                .origin_png(row)
                .ok_or("the file holds no picture of this graph")?
                .to_vec();
            crate::save::write_atomic(target, &png)
                .map_err(|e| format!("{}: {e}", target.display()))?;
            return Ok(format!(
                "Exported Origin's own picture of the graph (not drawn by Exodus) as PNG to {}",
                target.display()
            ));
        }
        let scene = self
            .graphs
            .get(&row)
            .and_then(|g| g.scene.as_ref())
            .ok_or("the graph has no page")?;
        let bytes = figexport::export(scene, spec)?;
        crate::save::write_atomic(target, &bytes)
            .map_err(|e| format!("{}: {e}", target.display()))?;
        Ok(format!(
            "Exported {} ({}) to {}",
            spec.format.label(),
            figexport::size_text(scene, spec),
            target.display()
        ))
    }

    /// Exports the graph in focus (a script's `export`).
    pub fn export_focused(&mut self, spec: &Spec, target: &Path) -> Result<String, String> {
        let row = match self.focused_page() {
            Some((row, _)) => row,
            None => match self.ws.focused().current() {
                Some(t) if self.shows_origin_picture(t) => t,
                _ => return Err("no graph in focus".into()),
            },
        };
        self.export_to(row, spec, target)
    }
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}
