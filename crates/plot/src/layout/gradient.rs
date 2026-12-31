//! Origin's one-colour gradient of a filled column or box: the fill colour at the top, the same
//! hue at the plot's lightness at the bottom. Drawn as thin strips of one colour each.

use exodus_scene::{Color, Item};

use super::rect_commands;

const STRIPS: u32 = 48;

/// `c` with its HSL lightness set to `percent`.
fn lightened(c: Color, percent: u8) -> Color {
    let v = [c.r, c.g, c.b].map(|x| f64::from(x) / 255.0);
    let max = v.iter().copied().fold(0.0, f64::max);
    let min = v.iter().copied().fold(1.0, f64::min);
    let was = (max + min) / 2.0;
    let chroma = max - min;
    let saturation = if chroma > 0.0 {
        chroma / (1.0 - (2.0 * was - 1.0).abs())
    } else {
        0.0
    };
    let light = f64::from(percent.min(100)) / 100.0;
    let new = saturation * (1.0 - (2.0 * light - 1.0).abs());
    let [r, g, b] = v.map(|x| {
        let at = if chroma > 0.0 {
            (x - min) / chroma
        } else {
            0.5
        };
        ((light + new * (at - 0.5)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    });
    Color { r, g, b, a: c.a }
}

fn mix(a: Color, b: Color, t: f64) -> Color {
    let m = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    Color {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: a.a,
    }
}

/// Fills the rectangle `(x, y, width, height)`, without an outline.
pub(super) fn fill(
    items: &mut Vec<Item>,
    (x, y, w, h): (f64, f64, f64, f64),
    top: Color,
    lightness: u8,
) {
    let bottom = lightened(top, lightness);
    let step = h / f64::from(STRIPS);
    for i in 0..STRIPS {
        let from = y + step * f64::from(i);
        // An opaque strip reaches to the bottom and the next covers it, so no seam shows;
        // a see-through one must not lie on another.
        let height = if top.a == 255 { y + h - from } else { step };
        items.push(Item::Path {
            commands: rect_commands(x, from, w, height).to_vec(),
            stroke: None,
            fill: Some(mix(top, bottom, f64::from(i) / f64::from(STRIPS - 1))),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lightness_keeps_the_hue() {
        let c = |r, g, b| Color { r, g, b, a: 255 };
        assert_eq!(lightened(c(0, 0, 255), 25), c(0, 0, 128));
        assert_eq!(lightened(c(0, 128, 0), 63), c(66, 255, 66));
        assert_eq!(lightened(c(128, 128, 128), 25), c(64, 64, 64));
        assert_eq!(lightened(c(97, 61, 87), 100), c(255, 255, 255));
    }
}
