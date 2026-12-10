//! File > Export Graph and Edit > Copy Graph: the sheet drawn over the window where the person
//! picks a format and a journal width, and what happens after: the native save panel, the file,
//! the pasteboard. What a file holds is `figexport.rs`; `docs/mac-app.md` describes the sheet.

use crate::figexport::{self, DPIS, FigFormat, PRESETS, Spec};
use crate::paint::{Painter, sans, with_alpha};
use crate::platform::{Event, MouseButton, Redraw, Request};
use crate::rows::Kind;
use crate::saveview::Purpose;
use crate::textedit::{KEY_BACKSPACE, KEY_ENTER, KEY_ESC, KEY_RETURN};
use crate::view::Viewer;
use exodus_model::Window;
use exodus_scene::{Color, HAlign, Point, Rect, Scene, TextMetrics};
use std::path::{Path, PathBuf};

const WIDTH: f64 = 520.0;
const LINE: f64 = 17.0;
const CHIP_H: f64 = 26.0;

/// What a chip of the sheet sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chip {
    Format(FigFormat),
    /// A preset width, by index in [`PRESETS`].
    Preset(usize),
    Custom,
    Dpi(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportButton {
    Cancel,
    Export,
}

/// The export sheet of a window: closed (`row` is `None`) or open on the graph at tree `row`.
#[derive(Debug, Default)]
pub struct ExportState {
    pub row: Option<usize>,
    pub spec: Spec,
    /// The width typed under Custom, as typed.
    pub custom: String,
    pub is_custom: bool,
    /// The graph and settings the open save panel is for.
    pub pending: Option<(usize, Spec)>,
}

pub struct ExportGeom {
    pub panel: Rect,
    pub lines: Vec<(String, bool, bool, f64)>,
    /// Row captions: text, y of the row's centre.
    pub captions: Vec<(&'static str, f64)>,
    pub chips: Vec<(Chip, String, Rect)>,
    pub field: Option<Rect>,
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
    }

    /// Edit > Copy Graph: the page as PDF and PNG for the pasteboard.
    pub fn copy_graph(&mut self) -> Vec<(&'static str, Vec<u8>)> {
        let Some((_, scene)) = self.focused_page() else {
            self.flash = Some(self.export_refusal("Copy Graph"));
            return Vec::new();
        };
        match figexport::pasteboard_items(scene) {
            Ok(items) => {
                self.flash = Some("Copied the graph as PDF and PNG".into());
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
            let w: f64 = self.export.custom.trim().replace(',', ".").parse().ok()?;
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
            Some(Window::Graph(g)) => (g.label.clone(), g.name.clone()),
            _ => (String::new(), self.rows[row].text.clone()),
        }
    }

    pub fn export_geom(&self) -> Option<ExportGeom> {
        let row = self.export.row?;
        let scene = self.graphs.get(&row)?.scene.as_ref()?;
        let c = self.chrome();
        let top = c.title.y + c.title.height;
        let ui = self.ui;
        let text_w = |s: &str, size: f64, bold: bool| ui.width(&sans(s, size, bold, Color::BLACK));
        let (label, name) = self.graph_label(row);
        let lines: Vec<(String, bool, bool)> = vec![
            ("Export Graph".into(), true, false),
            (figexport::file_stem(&label, &name), false, true),
        ];
        // Rows: captions at the left, chips right of them.
        let x0 = (self.size.width - WIDTH) / 2.0;
        let chip_x = x0 + 112.0;
        let mut y = top + 22.0 + lines.len() as f64 * LINE + 10.0;
        let mut chips = Vec::new();
        let mut captions = Vec::new();
        let mut row_of = |cap: &'static str, items: Vec<(Chip, String)>, y: f64| {
            captions.push((cap, y + CHIP_H / 2.0));
            let mut x = chip_x;
            for (chip, text) in items {
                let w = (text_w(&text, 12.0, false) + 22.0).max(52.0);
                chips.push((
                    chip,
                    text,
                    Rect {
                        x,
                        y,
                        width: w,
                        height: CHIP_H,
                    },
                ));
                x += w + 8.0;
            }
            x
        };
        row_of(
            "Format",
            FigFormat::ALL
                .iter()
                .map(|f| (Chip::Format(*f), f.label().to_string()))
                .collect(),
            y,
        );
        y += CHIP_H + 10.0;
        let mut widths: Vec<(Chip, String)> = PRESETS
            .iter()
            .enumerate()
            .map(|(i, (n, mm))| (Chip::Preset(i), format!("{n} {mm} mm")))
            .collect();
        widths.push((Chip::Custom, "Custom".into()));
        // Three presets and Custom do not fit one row at this width: two rows.
        let (first, second) = widths.split_at(2);
        row_of("Width", first.to_vec(), y);
        y += CHIP_H + 8.0;
        let end = row_of("", second.to_vec(), y);
        let field = self.export.is_custom.then_some(Rect {
            x: end,
            y,
            width: 92.0,
            height: CHIP_H,
        });
        y += CHIP_H + 10.0;
        if self.export.spec.format.raster() {
            row_of(
                "Resolution",
                DPIS.iter()
                    .map(|d| (Chip::Dpi(*d), format!("{d} dpi")))
                    .collect(),
                y,
            );
        }
        y += CHIP_H + 14.0;
        // Text below the rows.
        let mut below: Vec<(String, bool, bool)> = Vec::new();
        match self.export_spec() {
            Some(spec) => {
                below.push((figexport::size_text(scene, &spec), false, false));
                if !spec.format.raster() {
                    below.push((
                        "Vector: text stays text, fonts are embedded".into(),
                        false,
                        true,
                    ));
                }
                match figexport::readability(scene, spec.width_mm) {
                    Some((t, small)) => below.push((t, small, !small)),
                    None => below.push(("The page has no text".into(), false, true)),
                }
            }
            None => below.push((
                format!(
                    "Type a width from {} to {} mm",
                    figexport::WIDTH_RANGE.0,
                    figexport::WIDTH_RANGE.1
                ),
                false,
                true,
            )),
        }
        // Lines 0 and 1 sit at the panel's top; `below` after the rows.
        let head_y = top + 22.0;
        let mut out: Vec<(String, bool, bool, f64)> = Vec::new();
        for (i, (s, b, m)) in lines.into_iter().take(2).enumerate() {
            out.push((s, b, m, head_y + i as f64 * LINE));
        }
        for (i, (s, b, m)) in below.iter().enumerate() {
            out.push((s.clone(), *b, *m, y + i as f64 * LINE));
        }
        let panel_bottom = y + below.len() as f64 * LINE + 14.0 + 28.0 + 16.0;
        let panel = Rect {
            x: x0,
            y: top,
            width: WIDTH,
            height: panel_bottom - top,
        };
        let by = panel.y + panel.height - 16.0 - 28.0;
        let bw = |t: &str| (text_w(t, 13.0, false) + 28.0).max(84.0);
        let export_w = bw("Export\u{2026}");
        let cancel_w = bw("Cancel");
        let right = panel.x + panel.width - 20.0;
        let buttons = vec![
            (
                ExportButton::Export,
                Rect {
                    x: right - export_w,
                    y: by,
                    width: export_w,
                    height: 28.0,
                },
            ),
            (
                ExportButton::Cancel,
                Rect {
                    x: right - export_w - 10.0 - cancel_w,
                    y: by,
                    width: cancel_w,
                    height: 28.0,
                },
            ),
        ];
        Some(ExportGeom {
            panel,
            lines: out,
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
        }
    }

    pub fn draw_export_sheet(&self, p: &mut Painter<'_>) {
        let Some(g) = self.export_geom() else {
            return;
        };
        let th = p.th;
        p.fill(
            Rect {
                x: 0.0,
                y: g.panel.y,
                width: self.size.width,
                height: (self.size.height - g.panel.y).max(0.0),
            },
            with_alpha(Color::BLACK, if th.text.r > 128 { 0.35 } else { 0.18 }),
        );
        p.shadow(g.panel);
        p.round(g.panel, 10.0, Some(th.side), Some(th.line));
        let x = g.panel.x + 24.0;
        for (s, bold, muted, y) in &g.lines {
            let warn = *bold && s.starts_with("Smallest");
            let col = if warn {
                th.warn
            } else if *muted {
                th.muted
            } else {
                th.text
            };
            let size = if *bold { 13.0 } else { 12.0 };
            p.text(x, y + LINE / 2.0, s, size, *bold, col, HAlign::Left);
        }
        for (cap, y) in &g.captions {
            p.text(x, *y, cap, 12.0, false, th.muted, HAlign::Left);
        }
        for (chip, text, r) in &g.chips {
            let on = self.chip_selected(*chip);
            let (bg, fg, edge) = if on {
                (th.accent, th.on_accent, None)
            } else {
                (th.field, th.text, Some(th.line))
            };
            p.round(*r, 6.0, Some(bg), edge);
            p.text(
                r.x + r.width / 2.0,
                r.y + r.height / 2.0,
                text,
                12.0,
                false,
                fg,
                HAlign::Center,
            );
        }
        if let Some(f) = g.field {
            let ok = self.export_width().is_some() || self.export.custom.is_empty();
            p.round(
                f,
                6.0,
                Some(th.field),
                Some(if ok { th.accent } else { th.warn }),
            );
            let shown = format!("{}\u{2502}", self.export.custom);
            p.text(
                f.x + 9.0,
                f.y + f.height / 2.0,
                &shown,
                12.0,
                false,
                th.text,
                HAlign::Left,
            );
            p.text(
                f.x + f.width + 8.0,
                f.y + f.height / 2.0,
                "mm",
                12.0,
                false,
                th.muted,
                HAlign::Left,
            );
        }
        let can = self.export_spec().is_some();
        for (b, r) in &g.buttons {
            let primary = *b == ExportButton::Export;
            let (bg, fg, edge) = match (primary, can) {
                (true, true) => (th.accent, th.on_accent, None),
                (true, false) => (th.field, th.muted, Some(th.line)),
                _ => (th.field, th.text, Some(th.line)),
            };
            p.round(*r, 6.0, Some(bg), edge);
            p.text(
                r.x + r.width / 2.0,
                r.y + r.height / 2.0,
                if primary { "Export\u{2026}" } else { "Cancel" },
                13.0,
                false,
                fg,
                HAlign::Center,
            );
        }
    }

    /// While the sheet is open it takes every key and click; the window behind waits.
    pub fn export_sheet_event(&mut self, e: &Event) -> Option<Redraw> {
        self.export.row?;
        match e {
            Event::KeyDown {
                text, key, mods, ..
            } => {
                match *key {
                    KEY_RETURN | KEY_ENTER => self.press_export(ExportButton::Export),
                    KEY_ESC => self.press_export(ExportButton::Cancel),
                    KEY_BACKSPACE if self.export.is_custom => {
                        self.export.custom.pop();
                    }
                    _ if mods.cmd => {}
                    _ if self.export.is_custom => {
                        for c in text.chars() {
                            if (c.is_ascii_digit() || c == '.' || c == ',')
                                && self.export.custom.len() < 7
                            {
                                self.export.custom.push(c);
                            }
                        }
                    }
                    _ => {}
                }
                Some(Redraw::Yes)
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(g) = self.export_geom() {
                    if let Some((b, _)) = g.buttons.iter().find(|(_, r)| inside(*r, *pos)) {
                        self.press_export(*b);
                    } else if let Some((c, _, _)) =
                        g.chips.iter().find(|(_, _, r)| inside(*r, *pos))
                    {
                        self.press_chip(*c);
                    }
                }
                Some(Redraw::Yes)
            }
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => None,
            _ => Some(Redraw::No),
        }
    }

    pub fn press_chip(&mut self, chip: Chip) {
        match chip {
            Chip::Format(f) => self.export.spec.format = f,
            Chip::Preset(i) => {
                self.export.is_custom = false;
                self.export.spec.width_mm = PRESETS[i].1;
            }
            Chip::Custom => {
                if !self.export.is_custom {
                    self.export.custom = figexport::trim(self.export.spec.width_mm);
                }
                self.export.is_custom = true;
            }
            Chip::Dpi(d) => self.export.spec.dpi = d,
        }
    }

    pub fn press_export(&mut self, b: ExportButton) {
        match b {
            ExportButton::Cancel => self.export.row = None,
            ExportButton::Export => {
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
                "{what} is off while the graph shows Origin's picture, because Exodus cannot draw it. Script `export` writes that picture as PNG."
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
