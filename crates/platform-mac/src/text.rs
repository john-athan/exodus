//! Rich text: layout of runs with CoreText fonts, and the `TextMetrics` that matches it.

use crate::Error;
use crate::app::Fonts;
use crate::ffi::{Context, Font, Line, UiFace};
use ordinate_scene::{
    ApproxMetrics, Color, FontFamily, HAlign, Point, Rect, SHIFT_SCALE, Shift, TextMetrics,
    TextRun, VAlign,
};
use std::cell::RefCell;
use std::collections::HashMap;

/// A superscript baseline sits this fraction of the run's (unscaled) size above the line's.
pub(crate) const SUPER_RAISE: f64 = 0.40;
/// A subscript baseline sits this fraction of the run's (unscaled) size below it.
pub(crate) const SUB_DROP: f64 = 0.15;

fn font_name(family: FontFamily, bold: bool, italic: bool) -> &'static str {
    match (family, bold, italic) {
        (FontFamily::Sans, false, false) => "Helvetica",
        (FontFamily::Sans, true, false) => "Helvetica-Bold",
        (FontFamily::Sans, false, true) => "Helvetica-Oblique",
        (FontFamily::Sans, true, true) => "Helvetica-BoldOblique",
        (FontFamily::Serif, false, false) => "Times-Roman",
        (FontFamily::Serif, true, false) => "Times-Bold",
        (FontFamily::Serif, false, true) => "Times-Italic",
        (FontFamily::Serif, true, true) => "Times-BoldItalic",
        (FontFamily::Mono, false, false) => "Menlo-Regular",
        (FontFamily::Mono, true, false) => "Menlo-Bold",
        (FontFamily::Mono, false, true) => "Menlo-Italic",
        (FontFamily::Mono, true, true) => "Menlo-BoldItalic",
        // The Symbol font has one face; bold and italic do not apply.
        (FontFamily::Symbol, _, _) => "Symbol",
    }
}

type FontKey = (bool, u8, bool, bool, u64);

thread_local! {
    /// Fonts made so far. Making a font is far slower than shaping a short line, and the chrome
    /// uses a handful of sizes, so they are kept for the life of the thread.
    static FONTS: RefCell<HashMap<FontKey, Font>> = RefCell::new(HashMap::new());
}

/// The font for `run`'s face at `size` under `fonts`.
fn font_for(fonts: Fonts, run: &TextRun, size: f64) -> Result<Font, Error> {
    let family = match run.family {
        FontFamily::Sans => 0,
        FontFamily::Serif => 1,
        FontFamily::Mono => 2,
        FontFamily::Symbol => 3,
    };
    let key = (
        fonts == Fonts::Interface,
        family,
        run.bold,
        run.italic,
        size.to_bits(),
    );
    if let Some(f) = FONTS.with(|c| c.borrow().get(&key).cloned()) {
        return Ok(f);
    }
    let font = match (fonts, run.family) {
        (Fonts::Interface, FontFamily::Sans | FontFamily::Serif) => {
            Font::interface(UiFace::Text, size, run.bold, run.italic)?
        }
        (Fonts::Interface, FontFamily::Mono) => {
            Font::interface(UiFace::Mono, size, run.bold, run.italic)?
        }
        _ => Font::new(font_name(run.family, run.bold, run.italic), size)?,
    };
    FONTS.with(|c| c.borrow_mut().insert(key, font.clone()));
    Ok(font)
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

struct Part {
    line: Line,
    /// Start of the run along the baseline.
    x: f64,
    dy: f64,
    underline: Option<(f64, f64)>,
    color: Color,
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
        let font = font_for(fonts, run, effective_size(run))?;
        let line = Line::new(&font, &run.text)?;
        let dy = shift_dy(run);
        // The tallest glyph of the run, measured from the line's baseline: a raised run is
        // taller than its own font, a lowered one reaches further down.
        ascent = ascent.max(line.ascent - dy);
        descent = descent.max(line.descent + dy);
        let underline = run
            .underline
            .then(|| (font.underline_position(), font.underline_thickness()));
        let width = line.width;
        parts.push(Part {
            line,
            x,
            dy,
            underline,
            color: run.color,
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

pub(crate) fn draw_text(
    ctx: &Context<'_>,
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
    ctx.save();
    ctx.translate(at.x, at.y);
    if rotation != 0.0 {
        // The scene turns counter-clockwise; with y down that is a negative angle.
        ctx.rotate(-rotation.to_radians());
    }
    ctx.set_text_flip();
    for part in &laid.parts {
        let px = x0 + part.x;
        let py = base + part.dy;
        ctx.set_fill(part.color);
        ctx.set_text_position(px, py);
        part.line.draw(ctx);
        if let Some((pos, thickness)) = part.underline {
            ctx.fill_rect(Rect {
                x: px,
                y: py - pos - thickness / 2.0,
                width: part.line.width,
                height: thickness,
            });
        }
    }
    ctx.restore();
    Ok(())
}

/// Measures with the same CoreText fonts that `draw` uses, so layout and pixels agree.
/// [`CoreTextMetrics::new`] measures document fonts (figures), [`CoreTextMetrics::interface`]
/// the system interface fonts (window chrome).
///
/// `ascent` of a superscript run includes its raise, `descent` of a subscript its drop, both
/// relative to the baseline of the line the run sits in. If CoreText cannot make a font (it
/// substitutes for unknown names, so only out of memory), the call falls back to
/// `ApproxMetrics`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CoreTextMetrics {
    fonts: Fonts,
}

impl CoreTextMetrics {
    pub fn new() -> CoreTextMetrics {
        CoreTextMetrics {
            fonts: Fonts::Document,
        }
    }

    pub fn interface() -> CoreTextMetrics {
        CoreTextMetrics {
            fonts: Fonts::Interface,
        }
    }
}

impl TextMetrics for CoreTextMetrics {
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
