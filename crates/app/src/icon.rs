//! Render the glass peak into a transparent icon grid or a maskable launcher tile.
//! The source is shared with the welcome artwork in assets/launch.
use crate::brand::Bitmap;
use crate::paint::{round_path, with_alpha};
use crate::platform::render_png;
use exodus_scene::{Color, Item, Rect, Scene};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

const SIDE: f64 = 1024.0;

/// Mask the mark on its original coordinates before scaling to each display
/// size. The source has a few faint pixels outside the rounded glass.
fn glass() -> &'static Bitmap {
    static GLASS: OnceLock<Bitmap> = OnceLock::new();
    GLASS.get_or_init(|| {
        let mut b = Bitmap::from_png(include_bytes!("../../../assets/launch/icon.png"));
        let n = f64::from(b.width);
        let radius = 0.213 * n;
        let pixels = Arc::make_mut(&mut b.rgba);
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i % b.width as usize) as f64 + 0.5;
            let y = (i / b.width as usize) as f64 + 0.5;
            let dx = (0.0772 * n + radius - x)
                .max(x - 0.9031 * n + radius)
                .max(0.0);
            let dy = (0.0895 * n + radius - y)
                .max(y - 0.906 * n + radius)
                .max(0.0);
            let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            p[3] = (f64::from(p[3]) * coverage).round() as u8;
        }
        b
    })
}

fn scene(maskable: bool) -> Scene {
    let edge = if maskable { 684.0 } else { 824.0 };
    let inset = (SIDE - edge) * 0.5;
    let mut items = Vec::new();
    for (grow, dy, opacity) in [(12.0, 18.0, 0.02), (7.0, 11.0, 0.04), (2.0, 5.0, 0.06)] {
        let r = Rect {
            x: inset - grow,
            y: inset - grow + dy,
            width: edge + grow * 2.0,
            height: edge + grow * 2.0,
        };
        items.push(Item::Path {
            commands: round_path(r, edge * 0.258 + grow),
            stroke: None,
            fill: Some(with_alpha(Color::BLACK, opacity)),
        });
    }
    let w = edge / (0.9031 - 0.0772);
    let h = edge / (0.906 - 0.0895);
    items.push(glass().place(Rect {
        x: inset - 0.0772 * w,
        y: inset - 0.0895 * h,
        width: w,
        height: h,
    }));
    Scene {
        width: SIDE,
        height: SIDE,
        background: maskable.then_some(crate::theme::hex(0xe4edff)),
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
        let g = glass();
        assert_eq!(g.width, g.height);
        assert!(g.width >= 1024);
        assert_eq!(g.rgba[3], 0);
        let i = (g.width as usize / 2) * (g.width as usize + 1) * 4;
        assert!(
            g.rgba[i + 3] >= 250,
            "centre of the glass is substantially opaque"
        );
        assert!(scene(false).background.is_none());
        assert!(scene(true).background.is_some());
    }
}
