//! The application icon, drawn with the scene like everything else: a sheet of paper with an
//! ordinate axis, a fitted peak and the measured points it runs through. `ordinate --icon
//! <dir.iconset>` writes it at every size `iconutil` wants; `tools/bundle.sh` makes the .icns.

use crate::paint::{circle_path, round_path};
use ordinate_platform_mac::render_png;
use ordinate_scene::{Color, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Stroke};
use std::path::Path;

/// The icon's own units: a 1024 square, with the body on Apple's 824 grid.
const SIDE: f64 = 1024.0;

const INK: Color = Color {
    r: 0x1F,
    g: 0x23,
    b: 0x28,
    a: 255,
};

/// The accent of the window's light palette.
const ACCENT: Color = Color {
    r: 0x24,
    g: 0x58,
    b: 0xE6,
    a: 255,
};

fn alpha(c: Color, a: f64) -> Color {
    Color {
        a: (a * 255.0).round() as u8,
        ..c
    }
}

fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn line(width: f64, color: Color) -> Stroke {
    Stroke {
        color,
        width,
        dash: Vec::new(),
        cap: LineCap::Round,
        join: LineJoin::Round,
    }
}

fn fill(commands: Vec<PathCommand>, color: Color) -> Item {
    Item::Path {
        commands,
        stroke: None,
        fill: Some(color),
    }
}

fn polyline(points: &[Point]) -> Vec<PathCommand> {
    points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            if i == 0 {
                PathCommand::MoveTo(p)
            } else {
                PathCommand::LineTo(p)
            }
        })
        .collect()
}

/// The peak: baseline at `base`, height to `top`, centred at `mid` with width `sigma`.
fn peak(x: f64) -> f64 {
    let (base, top, mid, sigma) = (712.0, 318.0, 548.0, 78.0);
    base - (base - top) * (-((x - mid) / sigma).powi(2) / 2.0).exp()
}

/// The icon as a scene of `SIDE` points.
pub fn scene() -> Scene {
    let body = Rect {
        x: 100.0,
        y: 100.0,
        width: 824.0,
        height: 824.0,
    };
    let radius = 185.0;
    let mut items = Vec::new();
    // A soft shadow under the sheet, as the system draws under its own icons.
    for (grow, drop, a) in [(12.0, 14.0, 0.025), (7.0, 9.0, 0.04), (2.0, 4.0, 0.07)] {
        let r = Rect {
            x: body.x - grow,
            y: body.y - grow + drop,
            width: body.width + 2.0 * grow,
            height: body.height + 2.0 * grow,
        };
        items.push(fill(round_path(r, radius + grow), alpha(Color::BLACK, a)));
    }
    items.push(Item::Path {
        commands: round_path(body, radius),
        stroke: Some(line(3.0, alpha(Color::BLACK, 0.10))),
        fill: Some(Color::WHITE),
    });

    let (x0, x1, y_axis_top, y_base) = (292.0, 772.0, 252.0, 744.0);
    // The area under the peak, a wash of the accent.
    let xs: Vec<f64> = (0..=96).map(|i| x0 + 20.0 + f64::from(i) * 4.6).collect();
    let curve: Vec<Point> = xs.iter().map(|&x| pt(x, peak(x))).collect();
    let mut area = polyline(&curve);
    area.push(PathCommand::LineTo(pt(xs[xs.len() - 1], y_base)));
    area.push(PathCommand::LineTo(pt(xs[0], y_base)));
    area.push(PathCommand::Close);
    items.push(fill(area, alpha(ACCENT, 0.10)));
    items.push(Item::Path {
        commands: polyline(&curve),
        stroke: Some(line(30.0, ACCENT)),
        fill: None,
    });

    // The ordinate with its ticks, and the abscissa, in ink.
    for y in [380.0, 512.0, 644.0] {
        items.push(Item::Path {
            commands: polyline(&[pt(x0 - 40.0, y), pt(x0, y)]),
            stroke: Some(line(18.0, INK)),
            fill: None,
        });
    }
    items.push(Item::Path {
        commands: polyline(&[pt(x0, y_axis_top), pt(x0, y_base), pt(x1, y_base)]),
        stroke: Some(line(30.0, INK)),
        fill: None,
    });

    // The measured points, a little off the curve as measurements are.
    for (x, off) in [
        (392.0, 10.0),
        (470.0, -14.0),
        (548.0, 12.0),
        (626.0, -12.0),
        (704.0, 8.0),
    ] {
        let c = pt(x, peak(x) + off);
        items.push(fill(circle_path(c, 25.0), Color::WHITE));
        items.push(Item::Path {
            commands: circle_path(c, 19.0),
            stroke: Some(line(13.0, INK)),
            fill: None,
        });
    }
    Scene {
        width: SIDE,
        height: SIDE,
        background: None,
        items,
    }
}

/// The sizes of an iconset: each point size at 1x and 2x.
const SIZES: [u32; 5] = [16, 32, 128, 256, 512];

/// Writes the icon into the iconset directory `dir`. Returns the exit code.
pub fn run(dir: &str) -> i32 {
    let dir = Path::new(dir);
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("ordinate: cannot make {}: {e}", dir.display());
        return 1;
    }
    let s = scene();
    for size in SIZES {
        for (k, suffix) in [(1u32, ""), (2, "@2x")] {
            let px = f64::from(size * k);
            let name = format!("icon_{size}x{size}{suffix}.png");
            let png = match render_png(&s, px / SIDE) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("ordinate: {name}: {e}");
                    return 1;
                }
            };
            if let Err(e) = std::fs::write(dir.join(&name), png) {
                eprintln!("ordinate: {name}: {e}");
                return 1;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peak_sits_inside_the_axes() {
        assert!((peak(548.0) - 318.0).abs() < 1e-9);
        assert!(peak(312.0) > 700.0 && peak(312.0) <= 712.0);
        let s = scene();
        assert_eq!((s.width, s.height), (SIDE, SIDE));
        assert!(s.items.len() > 10);
    }
}
