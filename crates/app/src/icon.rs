//! Cut the glass peaks into a rounded tile on the icon grid, or fill a launcher's own mask.
//! The picture is rendered by assets/launch/icon.py from the motif of the welcome artwork.
use crate::brand::Bitmap;
use crate::paint::{round_path, with_alpha};
use crate::platform::render_png;
use exodus_scene::{Color, Item, Rect, Scene};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

const SIDE: f64 = 1024.0;

fn picture() -> Bitmap {
    Bitmap::from_png(include_bytes!("../../../assets/launch/icon.png"))
}

/// The picture with its corners rounded and a bright rim, as if the tile were cut from
/// glass too. The corners start turning early, like those of the system's own icons.
fn tile() -> &'static Bitmap {
    static TILE: OnceLock<Bitmap> = OnceLock::new();
    TILE.get_or_init(|| {
        const BEND: f64 = 2.4;
        let mut b = picture();
        let half = f64::from(b.width) * 0.5;
        let corner = 0.54 * half;
        let pixels = Arc::make_mut(&mut b.rgba);
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = ((i % b.width as usize) as f64 + 0.5 - half).abs();
            let row = (i / b.width as usize) as f64 + 0.5;
            let y = (row - half).abs();
            let (dx, dy) = (x - half + corner, y - half + corner);
            let depth = if dx > 0.0 && dy > 0.0 {
                corner - (dx.powf(BEND) + dy.powf(BEND)).powf(1.0 / BEND)
            } else {
                half - x.max(y)
            };
            let from_rim = (depth / half - 0.009) / 0.006;
            let rim = (0.85 - 0.4 * row / (2.0 * half)) * (-0.5 * from_rim * from_rim).exp();
            for c in &mut p[..3] {
                *c = (f64::from(*c) + (255.0 - f64::from(*c)) * rim).round() as u8;
            }
            p[3] = ((depth + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        b
    })
}

/// A launcher that cuts its own shape gets the picture edge to edge.
fn scene(maskable: bool) -> Scene {
    let mut items = Vec::new();
    if maskable {
        items.push(picture().place(Rect {
            x: 0.0,
            y: 0.0,
            width: SIDE,
            height: SIDE,
        }));
    } else {
        let edge = 824.0;
        let inset = (SIDE - edge) * 0.5;
        for (grow, dy, opacity) in [(12.0, 18.0, 0.02), (7.0, 11.0, 0.04), (2.0, 5.0, 0.06)] {
            let r = Rect {
                x: inset - grow,
                y: inset - grow + dy,
                width: edge + grow * 2.0,
                height: edge + grow * 2.0,
            };
            items.push(Item::Path {
                commands: round_path(r, edge * 0.23 + grow),
                stroke: None,
                fill: Some(with_alpha(Color::BLACK, opacity)),
            });
        }
        items.push(tile().place(Rect {
            x: inset,
            y: inset,
            width: edge,
            height: edge,
        }));
    }
    Scene {
        width: SIDE,
        height: SIDE,
        background: maskable.then_some(Color::WHITE),
        items,
    }
}

/// Generate the web app icons from the same artwork as the native app.
pub fn web(dir: &str) -> i32 {
    for (name, px, opaque) in [
        ("icon-192.png", 192.0, false),
        ("icon-512.png", 512.0, false),
        ("icon-maskable-512.png", 512.0, true),
        ("apple-touch-icon.png", 180.0, true),
    ] {
        let file = Path::new(dir).join(name);
        let result = render_png(&scene(opaque), px / SIDE)
            .map_err(|e| e.to_string())
            .and_then(|b| std::fs::write(&file, b).map_err(|e| e.to_string()));
        if let Err(e) = result {
            eprintln!("exodus: {}: {e}", file.display());
            return 1;
        }
    }
    0
}

/// Windows accepts PNG frames in an ICO. Zero in an 8-bit dimension
/// represents 256. Include sizes used in taskbars with display scaling.
fn ico() -> Result<Vec<u8>, String> {
    let source = scene(false);
    const PIXELS: [u16; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut icon = vec![0, 0, 1, 0, PIXELS.len() as u8, 0];
    let mut data = Vec::new();
    for px in PIXELS {
        let png = render_png(&source, f64::from(px) / SIDE).map_err(|e| e.to_string())?;
        let offset = 6 + 16 * PIXELS.len() + data.len();
        icon.extend_from_slice(&[px as u8, px as u8, 0, 0, 1, 0, 32, 0]);
        icon.extend_from_slice(&(png.len() as u32).to_le_bytes());
        icon.extend_from_slice(&(offset as u32).to_le_bytes());
        data.extend_from_slice(&png);
    }
    icon.extend(data);
    Ok(icon)
}

pub fn windows(path: &str) -> i32 {
    if let Err(e) = ico().and_then(|icon| std::fs::write(path, icon).map_err(|e| e.to_string())) {
        eprintln!("exodus: {path}: {e}");
        return 1;
    }
    0
}

/// The sizes of an iconset: each point size at 1x and 2x.
const SIZES: [u32; 5] = [16, 32, 128, 256, 512];

/// Writes the icon into the iconset directory `dir`. Returns the exit code.
pub fn run(dir: &str) -> i32 {
    let dir = Path::new(dir);
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("exodus: cannot make {}: {e}", dir.display());
        return 1;
    }
    let s = scene(false);
    for size in SIZES {
        for (k, suffix) in [(1u32, ""), (2, "@2x")] {
            let px = f64::from(size * k);
            let name = format!("icon_{size}x{size}{suffix}.png");
            let png = match render_png(&s, px / SIDE) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("exodus: {name}: {e}");
                    return 1;
                }
            };
            if let Err(e) = std::fs::write(dir.join(&name), png) {
                eprintln!("exodus: {name}: {e}");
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
    fn launcher_art_fits_the_icon_grid() {
        let g = tile();
        assert_eq!(g.width, g.height);
        assert!(g.width >= 1024);
        let alpha = |x: u32, y: u32| g.rgba[(y * g.width + x) as usize * 4 + 3];
        let (mid, end) = (g.width / 2, g.width - 1);
        assert!(
            [(0, 0), (end, 0), (0, end), (end, end)]
                .iter()
                .all(|&(x, y)| alpha(x, y) == 0)
        );
        assert!(
            [(mid, mid), (mid, 0), (0, mid), (end, mid), (mid, end)]
                .iter()
                .all(|&(x, y)| alpha(x, y) == 255)
        );
        assert!(
            picture()
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        );
        assert!(scene(false).background.is_none());
        assert!(scene(true).background.is_some());
    }
}
