//! Colours for lines drawn over a curve (a preview, a fit, a baseline): each stands apart
//! from that curve and from the white page, whatever the appearance.

use crate::theme::hex;
use exodus_scene::Color;

/// The least Lab distance from the curve underneath at which a line reads as another one.
const APART: f64 = 55.0;
/// For the baseline and the components, which also have the curve beside them.
const NEAR: f64 = 35.0;

/// Result lines in order of preference; each has a contrast of 3 or more against white.
const RESULTS: [Color; 4] = [hex(0xD9480F), hex(0x0064D6), hex(0xC2255C), hex(0x2B8A3E)];
const BASES: [Color; 4] = [hex(0x6B6B66), hex(0x0B7285), hex(0x2B8A3E), hex(0x7048E8)];
const PEAKS: [Color; 8] = [
    hex(0x2B8A3E),
    hex(0x7048E8),
    hex(0x0B7285),
    hex(0xC2255C),
    hex(0x9C6500),
    hex(0x1F5FBF),
    hex(0xD9480F),
    hex(0x6B6B66),
];

/// What is drawn over one curve.
#[derive(Clone, Debug, PartialEq)]
pub struct Inks {
    /// The preview, or the sum of a fit.
    pub result: Color,
    pub baseline: Color,
    /// Peak components, taken in turn.
    pub peaks: Vec<Color>,
}

impl Inks {
    pub fn over(curve: Color) -> Inks {
        let result = first_apart(&RESULTS, &[curve], APART);
        let baseline = first_apart(&BASES, &[curve, result], NEAR);
        let mut peaks: Vec<Color> = PEAKS
            .into_iter()
            .filter(|&c| {
                [curve, result, baseline]
                    .iter()
                    .all(|&o| apart(c, o) >= NEAR)
            })
            .collect();
        if peaks.is_empty() {
            peaks.push(baseline);
        }
        Inks {
            result,
            baseline,
            peaks,
        }
    }

    pub fn peak(&self, k: usize) -> Color {
        self.peaks[k % self.peaks.len()]
    }
}

/// The first of `from` at least `least` away from every one of `others`, else the farthest.
fn first_apart(from: &[Color], others: &[Color], least: f64) -> Color {
    let nearest = |c: Color| {
        others
            .iter()
            .map(|&o| apart(c, o))
            .fold(f64::INFINITY, f64::min)
    };
    from.iter()
        .copied()
        .find(|&c| nearest(c) >= least)
        .or_else(|| {
            from.iter()
                .copied()
                .max_by(|&a, &b| nearest(a).total_cmp(&nearest(b)))
        })
        .unwrap_or(Color::BLACK)
}

fn linear(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// CIE L*a*b* under D65.
fn lab(c: Color) -> [f64; 3] {
    let [r, g, b] = [c.r, c.g, c.b].map(linear);
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.9505;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.089;
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    [
        116.0 * f(y) - 16.0,
        500.0 * (f(x) - f(y)),
        200.0 * (f(y) - f(z)),
    ]
}

/// The distance of two colours in Lab (CIE76).
fn apart(a: Color, b: Color) -> f64 {
    let (a, b) = (lab(a), lab(b));
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_white(c: Color) -> f64 {
        let l = 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
        1.05 / (l + 0.05)
    }

    #[test]
    fn lines_stand_apart_from_the_curve_and_the_page() {
        let curves = [
            0x000000, 0x000080, 0x0000FF, 0x1F5FBF, 0xFFFF00, 0xE8A000, 0xFF0000, 0x00AA00,
            0xD9480F, 0x808080,
        ];
        for curve in curves.map(hex) {
            let inks = Inks::over(curve);
            assert!(apart(inks.result, curve) >= APART, "{curve:?} {inks:?}");
            for c in inks.peaks.iter().chain([&inks.baseline, &inks.result]) {
                assert!(on_white(*c) >= 3.0, "{curve:?} {c:?} {}", on_white(*c));
                assert!(apart(*c, curve) >= NEAR, "{curve:?} {c:?}");
            }
            assert!(inks.peaks.len() >= 3, "{curve:?} {inks:?}");
        }
    }
}
