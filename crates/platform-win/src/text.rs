//! Rich text: layout of runs with DirectWrite fonts, and the `TextMetrics` that matches it.
//!
//! The fonts: documents (figures) name Arial for sans, Times New Roman for serif, Consolas for
//! monospace and Times New Roman for Symbol (the scene's Greek is already Unicode), which are
//! the Windows fonts metrically equal to or nearest to the Mac's Helvetica, Times and Menlo.
//! The interface uses Segoe UI Variable and Cascadia Mono, falling back to Segoe UI and
//! Consolas. The first font of each list the system has is taken.

use crate::Error;
use crate::ffi::{self, FontSpec, TextLayout};
use exodus_scene::{
    ApproxMetrics, Color, FontFamily, HAlign, PathCommand, Point, Rect, SHIFT_SCALE, Shift,
    TextMetrics, TextRun, VAlign,
};
use exodus_shell::Fonts;
use std::cell::RefCell;
use std::collections::HashMap;

/// A superscript baseline sits this fraction of the run's (unscaled) size above the line's.
pub(crate) const SUPER_RAISE: f64 = 0.40;
/// A subscript baseline sits this fraction of the run's (unscaled) size below it.
pub(crate) const SUB_DROP: f64 = 0.15;

/// The candidates for a face, best first.
pub(crate) fn candidates(fonts: Fonts, family: FontFamily) -> &'static [&'static str] {
    match (fonts, family) {
        (Fonts::Document, FontFamily::Sans) => &["Arial", "Segoe UI"],
        (Fonts::Document, FontFamily::Serif) => &["Times New Roman", "Cambria", "Georgia"],
        (Fonts::Document, FontFamily::Mono) => &["Consolas", "Courier New"],
        (Fonts::Document, FontFamily::Symbol) => {
            &["Times New Roman", "Cambria Math", "Segoe UI Symbol"]
        }
        (Fonts::Interface, FontFamily::Sans | FontFamily::Serif | FontFamily::Symbol) => {
            &["Segoe UI Variable Text", "Segoe UI"]
        }
        (Fonts::Interface, FontFamily::Mono) => &["Cascadia Mono", "Consolas", "Courier New"],
    }
}

/// The first of `list` the system has (the first when it has none: DirectWrite then
/// substitutes).
pub(crate) fn first_existing(list: &'static [&'static str]) -> &'static str {
    list.iter()
        .copied()
        .find(|n| ffi::font_exists(n))
        .unwrap_or(list[0])
}

fn weight(fonts: Fonts, bold: bool) -> u32 {
    match (bold, fonts) {
        (false, _) => 400,
        // The interface's bold is its semibold, as on the Mac.
        (true, Fonts::Interface) => 600,
        (true, Fonts::Document) => 700,
    }
}

fn effective_size(run: &TextRun) -> f64 {
    match run.shift {
        Shift::None => run.size,
        Shift::Super | Shift::Sub => run.size * SHIFT_SCALE,
    }
}

/// Baseline offset of a run from the line's baseline, positive downward.
fn shift_dy(run: &TextRun) -> f64 {
    match run.shift {
        Shift::None => 0.0,
        Shift::Super => -SUPER_RAISE * run.size,
        Shift::Sub => SUB_DROP * run.size,
    }
}

type Key = (bool, u8, bool, bool, bool, u64, String);

thread_local! {
    /// Layouts made so far, by what makes them. Shaping a short line is cheap, but the chrome
    /// asks for the same few hundred strings every frame.
    /// Never dropped, like the caches in ffi.rs: a Release while the process exits can crash.
    static LAYOUTS: std::mem::ManuallyDrop<RefCell<HashMap<Key, TextLayout>>> =
        std::mem::ManuallyDrop::new(RefCell::new(HashMap::new()));
}

const MAX_CACHED: usize = 4096;

fn run_layout(fonts: Fonts, run: &TextRun, size: f64) -> Result<TextLayout, Error> {
    let key: Key = (
        fonts == Fonts::Interface,
        run.family as u8,
        run.bold,
        run.italic,
        run.underline,
        size.to_bits(),
        run.text.clone(),
    );
    if let Some(l) = LAYOUTS.with(|c| c.borrow().get(&key).cloned()) {
        return Ok(l);
    }
    let family = first_existing(candidates(fonts, run.family));
    let l = ffi::text_layout(
        &FontSpec {
            family,
            size,
            weight: weight(fonts, run.bold),
            italic: run.italic,
            underline: run.underline,
        },
        &run.text,
    )?;
    LAYOUTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= MAX_CACHED {
            c.clear();
        }
        c.insert(key, l.clone());
    });
    Ok(l)
}

struct Part {
    layout: TextLayout,
    /// Start of the run along the baseline.
    x: f64,
    dy: f64,
    color: Color,
    family: &'static str,
    bold: bool,
    italic: bool,
    underline: bool,
    size: f64,
    text: String,
}

pub(crate) struct Layout {
    parts: Vec<Part>,
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
}

pub(crate) fn layout(runs: &[TextRun], fonts: Fonts) -> Result<Layout, Error> {
    let mut parts = Vec::with_capacity(runs.len());
    let (mut x, mut ascent, mut descent) = (0.0_f64, 0.0_f64, 0.0_f64);
    for run in runs {
        if !run.size.is_finite() || run.size <= 0.0 {
            return Err(Error::NonFinite("text size"));
        }
        let size = effective_size(run);
        let l = run_layout(fonts, run, size)?;
        let dy = shift_dy(run);
        // The tallest glyph of the run, measured from the line's baseline: a raised run is
        // taller than its own font, a lowered one reaches further down.
        ascent = ascent.max(l.ascent - dy);
        descent = descent.max(l.descent + dy);
        let width = l.width;
        parts.push(Part {
            layout: l,
            x,
            dy,
            color: run.color,
            family: first_existing(candidates(fonts, run.family)),
            bold: run.bold,
            italic: run.italic,
            underline: run.underline,
            size,
            text: run.text.clone(),
        });
        x += width;
    }
    Ok(Layout {
        parts,
        width: x,
        ascent,
        descent,
    })
}

struct Anchor {
    x0: f64,
    base: f64,
}

fn anchor(laid: &Layout, h: HAlign, v: VAlign) -> Anchor {
    let x0 = match h {
        HAlign::Left => 0.0,
        HAlign::Center => -laid.width / 2.0,
        HAlign::Right => -laid.width,
    };
    // Baseline relative to the anchor, y down.
    let base = match v {
        VAlign::Baseline => 0.0,
        VAlign::Top => laid.ascent,
        VAlign::Bottom => -laid.descent,
        VAlign::Middle => (laid.ascent - laid.descent) / 2.0,
    };
    Anchor { x0, base }
}

pub(crate) fn draw_text(
    ctx: &ffi::Target,
    at: Point,
    runs: &[TextRun],
    h: HAlign,
    v: VAlign,
    rotation: f64,
    fonts: Fonts,
) -> Result<(), Error> {
    if !(at.x.is_finite() && at.y.is_finite() && rotation.is_finite()) {
        return Err(Error::NonFinite("text position"));
    }
    let laid = layout(runs, fonts)?;
    let a = anchor(&laid, h, v);
    ctx.save();
    ctx.translate(at.x, at.y);
    if rotation != 0.0 {
        // The scene turns counter-clockwise; with y down that is a negative angle.
        ctx.rotate(-rotation.to_radians());
    }
    for part in &laid.parts {
        let px = a.x0 + part.x;
        let py = a.base + part.dy;
        ctx.draw_text(&part.layout, px, py - part.layout.ascent, part.color);
    }
    ctx.restore();
    Ok(())
}

/// The font units of an outline fetched for the PDF.
const OUTLINE_EM: i32 = 2048;

/// The runs as filled paths (one per run) in scene coordinates, for output that has no fonts of
/// its own (the PDF). Each glyph is the outline of its character in the run's font; the run is
/// stretched along its baseline to the width DirectWrite measured, so layout and page agree.
/// A character the font has no outline for is skipped.
pub(crate) fn outline_text(
    at: Point,
    runs: &[TextRun],
    h: HAlign,
    v: VAlign,
    rotation: f64,
    fonts: Fonts,
) -> Result<Vec<(Vec<PathCommand>, Color)>, Error> {
    let laid = layout(runs, fonts)?;
    let a = anchor(&laid, h, v);
    let (sin, cos) = (-rotation.to_radians()).sin_cos();
    let to_scene = |x: f64, y: f64| Point {
        x: at.x + x * cos - y * sin,
        y: at.y + x * sin + y * cos,
    };
    let mut out = Vec::new();
    for part in &laid.parts {
        // First the advances at the outline's own scale, to fit them to the measured width.
        let glyphs: Vec<(Vec<u8>, i32)> = part_chars(part)
            .into_iter()
            .map(|ch| {
                ffi::glyph_outline(part.family, part.bold, part.italic, ch, OUTLINE_EM)
                    .unwrap_or((Vec::new(), 0))
            })
            .collect();
        let units: f64 = glyphs.iter().map(|g| f64::from(g.1)).sum();
        let k = part.size / f64::from(OUTLINE_EM);
        let stretch = if units > 0.0 && part.layout.width > 0.0 {
            part.layout.width / (units * k)
        } else {
            1.0
        };
        let base_x = a.x0 + part.x;
        let base_y = a.base + part.dy;
        let mut commands = Vec::new();
        let mut pen = 0.0;
        for (bytes, adv) in &glyphs {
            let (ox, oy) = (base_x + pen * stretch, base_y);
            let map = |gx: f64, gy: f64| to_scene(ox + gx * k * stretch, oy - gy * k);
            if let Some(mut p) = crate::glyph::outline_to_path(bytes, &map) {
                commands.append(&mut p);
            }
            pen += f64::from(*adv) * k;
        }
        if part.underline && part.layout.width > 0.0 {
            let t = (part.size / 14.0).max(0.5);
            let y = base_y + part.size * 0.12;
            let r = Rect {
                x: base_x,
                y,
                width: part.layout.width,
                height: t,
            };
            commands.extend([
                PathCommand::MoveTo(to_scene(r.x, r.y)),
                PathCommand::LineTo(to_scene(r.x + r.width, r.y)),
                PathCommand::LineTo(to_scene(r.x + r.width, r.y + r.height)),
                PathCommand::LineTo(to_scene(r.x, r.y + r.height)),
                PathCommand::Close,
            ]);
        }
        if !commands.is_empty() {
            out.push((commands, part.color));
        }
    }
    Ok(out)
}

fn part_chars(part: &Part) -> Vec<char> {
    part.text.chars().collect()
}

/// Measures with the same DirectWrite fonts that `draw` uses, so layout and pixels agree.
/// [`DirectWriteMetrics::new`] measures document fonts (figures),
/// [`DirectWriteMetrics::interface`] the system interface fonts (window chrome).
///
/// `ascent` of a superscript run includes its raise, `descent` of a subscript its drop, both
/// relative to the baseline of the line the run sits in. If DirectWrite cannot make a font the
/// call falls back to `ApproxMetrics`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DirectWriteMetrics {
    fonts: Fonts,
}

impl DirectWriteMetrics {
    pub fn new() -> DirectWriteMetrics {
        DirectWriteMetrics {
            fonts: Fonts::Document,
        }
    }

    pub fn interface() -> DirectWriteMetrics {
        DirectWriteMetrics {
            fonts: Fonts::Interface,
        }
    }
}

impl TextMetrics for DirectWriteMetrics {
    fn width(&self, run: &TextRun) -> f64 {
        layout(std::slice::from_ref(run), self.fonts)
            .map(|l| l.width)
            .unwrap_or_else(|_| ApproxMetrics.width(run))
    }
    fn ascent(&self, run: &TextRun) -> f64 {
        layout(std::slice::from_ref(run), self.fonts)
            .map(|l| l.ascent)
            .unwrap_or_else(|_| ApproxMetrics.ascent(run))
    }
    fn descent(&self, run: &TextRun) -> f64 {
        layout(std::slice::from_ref(run), self.fonts)
            .map(|l| l.descent)
            .unwrap_or_else(|_| ApproxMetrics.descent(run))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_has_candidates_and_the_interface_prefers_segoe() {
        for fonts in [Fonts::Document, Fonts::Interface] {
            for f in [
                FontFamily::Sans,
                FontFamily::Serif,
                FontFamily::Mono,
                FontFamily::Symbol,
            ] {
                assert!(!candidates(fonts, f).is_empty());
            }
        }
        assert_eq!(
            candidates(Fonts::Interface, FontFamily::Sans)[0],
            "Segoe UI Variable Text"
        );
        assert_eq!(candidates(Fonts::Document, FontFamily::Sans)[0], "Arial");
        assert_eq!(
            candidates(Fonts::Interface, FontFamily::Mono)[0],
            "Cascadia Mono"
        );
    }

    #[test]
    fn bold_is_semibold_in_the_interface() {
        assert_eq!(weight(Fonts::Interface, true), 600);
        assert_eq!(weight(Fonts::Document, true), 700);
        assert_eq!(weight(Fonts::Interface, false), 400);
    }

    fn run(shift: Shift) -> TextRun {
        TextRun {
            text: "x".into(),
            family: FontFamily::Sans,
            size: 10.0,
            bold: false,
            italic: false,
            underline: false,
            shift,
            color: Color::BLACK,
        }
    }

    #[test]
    fn shifted_runs_are_smaller_and_move_off_the_baseline() {
        assert_eq!(effective_size(&run(Shift::None)), 10.0);
        assert!((effective_size(&run(Shift::Super)) - 6.2).abs() < 1e-9);
        assert_eq!(shift_dy(&run(Shift::None)), 0.0);
        assert!((shift_dy(&run(Shift::Super)) + 4.0).abs() < 1e-9);
        assert!((shift_dy(&run(Shift::Sub)) - 1.5).abs() < 1e-9);
    }
}
