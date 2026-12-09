//! Rich text: runs laid out along a baseline, from the widths the page measures with the
//! browser's own fonts. The page owns the fonts (a system stack, no web fonts): `face` below
//! says which, and `exodus.js` turns it into a CSS font.
//!
//! The scene's text anchors, super- and subscripts follow `exodus-platform-win`, so layout and
//! pixels agree on every platform that lays text out this way.

use crate::Error;
use exodus_scene::{Color, FontFamily, HAlign, SHIFT_SCALE, Shift, TextMetrics, TextRun, VAlign};
use exodus_shell::Fonts;

/// A superscript baseline sits this fraction of the run's (unscaled) size above the line's.
const SUPER_RAISE: f64 = 0.40;
/// A subscript baseline sits this fraction of the run's (unscaled) size below it.
const SUB_DROP: f64 = 0.15;

/// What the page needs to pick a font: bit 0 the interface fonts (else the document's), bits
/// 1 and 2 the family (sans, serif, mono, symbol), bit 3 bold, bit 4 italic.
pub fn face(fonts: Fonts, run: &TextRun) -> u32 {
    u32::from(fonts == Fonts::Interface)
        | (match run.family {
            FontFamily::Sans => 0,
            FontFamily::Serif => 1,
            FontFamily::Mono => 2,
            FontFamily::Symbol => 3,
        } << 1)
        | (u32::from(run.bold) << 3)
        | (u32::from(run.italic) << 4)
}

/// Width, ascent and descent of a string in `face` at `size` points, as the page measured.
pub type Measured = (f64, f64, f64);

/// The size a run is drawn at (super- and subscripts are smaller).
pub fn effective_size(run: &TextRun) -> f64 {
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

/// One run placed on the line.
pub struct Part {
    /// Start along the baseline.
    pub x: f64,
    /// Baseline offset from the line's.
    pub dy: f64,
    pub width: f64,
    pub text: String,
    pub face: u32,
    pub size: f64,
    pub color: Color,
    pub underline: bool,
}

pub struct Laid {
    pub parts: Vec<Part>,
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
}

pub fn layout(
    runs: &[TextRun],
    fonts: Fonts,
    measure: &mut dyn FnMut(&str, u32, f64) -> Measured,
) -> Result<Laid, Error> {
    let mut parts = Vec::with_capacity(runs.len());
    let (mut x, mut ascent, mut descent) = (0.0_f64, 0.0_f64, 0.0_f64);
    for run in runs {
        if !run.size.is_finite() || run.size <= 0.0 {
            return Err(Error::NonFinite("text size"));
        }
        let size = effective_size(run);
        let f = face(fonts, run);
        let (width, asc, desc) = measure(&run.text, f, size);
        let dy = shift_dy(run);
        // The tallest glyph of the run, measured from the line's baseline: a raised run is
        // taller than its own font, a lowered one reaches further down.
        ascent = ascent.max(asc - dy);
        descent = descent.max(desc + dy);
        parts.push(Part {
            x,
            dy,
            width,
            text: run.text.clone(),
            face: f,
            size,
            color: run.color,
            underline: run.underline,
        });
        x += width;
    }
    Ok(Laid {
        parts,
        width: x,
        ascent,
        descent,
    })
}

/// Where the line starts and sits, relative to the text's anchor, y down.
pub struct Anchor {
    pub x0: f64,
    pub base: f64,
}

pub fn anchor(laid: &Laid, h: HAlign, v: VAlign) -> Anchor {
    let x0 = match h {
        HAlign::Left => 0.0,
        HAlign::Center => -laid.width / 2.0,
        HAlign::Right => -laid.width,
    };
    let base = match v {
        VAlign::Baseline => 0.0,
        VAlign::Top => laid.ascent,
        VAlign::Bottom => -laid.descent,
        VAlign::Middle => (laid.ascent - laid.descent) / 2.0,
    };
    Anchor { x0, base }
}

/// The text metrics layout asks for, over a measuring function (the page's, or a fixed one in
/// tests).
pub struct Metrics<F: Fn(&str, u32, f64) -> Measured> {
    pub fonts: Fonts,
    pub measure: F,
}

impl<F: Fn(&str, u32, f64) -> Measured> Metrics<F> {
    fn one(&self, run: &TextRun) -> (f64, f64, f64) {
        let size = effective_size(run);
        let (w, asc, desc) = (self.measure)(&run.text, face(self.fonts, run), size);
        let dy = shift_dy(run);
        (w, asc - dy, desc + dy)
    }
}

impl<F: Fn(&str, u32, f64) -> Measured> TextMetrics for Metrics<F> {
    fn width(&self, run: &TextRun) -> f64 {
        self.one(run).0
    }
    fn ascent(&self, run: &TextRun) -> f64 {
        self.one(run).1
    }
    fn descent(&self, run: &TextRun) -> f64 {
        self.one(run).2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, shift: Shift) -> TextRun {
        TextRun {
            text: text.into(),
            family: FontFamily::Sans,
            size: 10.0,
            bold: false,
            italic: false,
            underline: false,
            shift,
            color: Color::BLACK,
        }
    }

    /// 6 points a character, ascent 0.8 and descent 0.2 of the size.
    fn fixed(t: &str, _face: u32, size: f64) -> Measured {
        (
            t.chars().count() as f64 * 0.6 * size,
            0.8 * size,
            0.2 * size,
        )
    }

    #[test]
    fn runs_follow_each_other_and_a_raised_run_lifts_the_ascent() {
        let runs = [
            run("H", Shift::None),
            run("2", Shift::Sub),
            run("O", Shift::None),
        ];
        let l = layout(&runs, Fonts::Document, &mut fixed).unwrap();
        assert!((l.parts[1].x - 6.0).abs() < 1e-9);
        assert!((l.parts[2].x - (6.0 + 0.6 * 6.2)).abs() < 1e-9);
        assert!((l.parts[1].dy - 1.5).abs() < 1e-9);
        assert!((l.parts[1].size - 6.2).abs() < 1e-9);
        // The subscript reaches 1.5 + 0.2 * 6.2 below the baseline, more than the 2 points of
        // the others.
        assert!((l.descent - (1.5 + 1.24)).abs() < 1e-9);
        let sup = layout(&[run("x", Shift::Super)], Fonts::Document, &mut fixed).unwrap();
        assert!((sup.ascent - (0.8 * 6.2 + 4.0)).abs() < 1e-9);
    }

    #[test]
    fn anchors_put_the_line_where_the_scene_says() {
        let l = layout(&[run("abcd", Shift::None)], Fonts::Document, &mut fixed).unwrap();
        let a = anchor(&l, HAlign::Center, VAlign::Top);
        assert!((a.x0 + 12.0).abs() < 1e-9 && (a.base - 8.0).abs() < 1e-9);
        let a = anchor(&l, HAlign::Right, VAlign::Bottom);
        assert!((a.x0 + 24.0).abs() < 1e-9 && (a.base + 2.0).abs() < 1e-9);
        let a = anchor(&l, HAlign::Left, VAlign::Middle);
        assert!((a.base - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_face_says_fonts_family_and_weight() {
        let mut r = run("x", Shift::None);
        assert_eq!(face(Fonts::Document, &r), 0);
        r.bold = true;
        r.family = FontFamily::Mono;
        assert_eq!(face(Fonts::Interface, &r), 1 | (2 << 1) | 8);
        assert!(
            layout(
                &[TextRun {
                    size: f64::NAN,
                    ..r
                }],
                Fonts::Document,
                &mut fixed
            )
            .is_err()
        );
    }

    #[test]
    fn metrics_agree_with_layout() {
        let m = Metrics {
            fonts: Fonts::Interface,
            measure: fixed,
        };
        let r = run("ab", Shift::Super);
        assert!((m.width(&r) - 2.0 * 0.6 * 6.2).abs() < 1e-9);
        assert!((m.ascent(&r) - (0.8 * 6.2 + 4.0)).abs() < 1e-9);
    }
}
