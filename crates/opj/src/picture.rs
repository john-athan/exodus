//! What an embedded object of a graph holds, by its data block: an enhanced metafile, a device
//! independent bitmap, a pasted image (PNG, JPEG or plain pixels) or a typeset formula (SVG).
//! The same blocks sit on graph pages and on layout pages, in `.opj` and `.opju`.
//! Layout and proof: `docs/format/graph-objects.md`, "Embedded pictures".

use std::sync::Arc;

use exodus_model::Picture;
use exodus_scene::{Color, Scene};

use crate::png::{Image, KEEP_PIXELS};

pub(crate) enum Content {
    Raster(Image),
    /// A vector picture and what of it was left out.
    Vector(Scene, Vec<String>),
}

impl Content {
    /// The picture stretched into the rectangle `from` to `to`, and what it leaves out.
    pub(crate) fn place(self, from: (f64, f64), to: (f64, f64)) -> (Picture, Vec<String>) {
        let mut pic = Picture {
            from,
            to,
            ..Picture::default()
        };
        let missed = match self {
            Content::Raster(img) => {
                (pic.width, pic.height, pic.rgba) = (img.width, img.height, Arc::new(img.rgba));
                Vec::new()
            }
            Content::Vector(scene, missed) => {
                pic.vector = Some(Arc::new(scene));
                missed
            }
        };
        (pic, missed)
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Reads an object's data block.
pub(crate) fn read(b: &[u8]) -> Result<Content, String> {
    if crate::emf::is_emf(b) {
        let played = crate::emf::play(b).map_err(|e| format!("metafile refused: {e}"))?;
        return Ok(Content::Vector(played.scene, played.missed));
    }
    match b.get(..4) {
        Some([40, 0, 0, 0]) => crate::layout::dib(b).map(Content::Raster),
        Some([0x6E, 0x11, 0x11, 0x11]) => pasted(b).map(Content::Raster),
        Some([0x71, 0x11, 0x11, 0x11]) => formula(b),
        _ => Err("its contents are not decoded".into()),
    }
}

/// A `LaTeX` object: the source (its length with the NUL is the u32 at 8), 28 bytes on the
/// angle it is turned by in radians, then MathJax's SVG of it, the u32 before it its length.
fn formula(b: &[u8]) -> Result<Content, String> {
    let at = b
        .windows(5)
        .position(|w| w == b"<svg ")
        .ok_or("only its LaTeX source is stored, not a picture of it")?;
    let len = at
        .checked_sub(4)
        .and_then(|i| b.get(i..at))
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
        .ok_or("its picture has no length")?;
    let svg = b
        .get(at..at.saturating_add(len))
        .ok_or("its picture is cut short")?;
    let angle = b
        .get(8..12)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
        .and_then(|n| b.get(n.saturating_add(40)..n.saturating_add(48)))
        .and_then(|x| x.try_into().ok())
        .map(f64::from_le_bytes)
        .filter(|a| a.is_finite())
        .ok_or("its angle is missing")?;
    let (scene, missed) = crate::svg_in::read(svg, Color::BLACK)?;
    let scene = crate::svg_in::turned(scene, angle);
    Ok(Content::Vector(scene, missed))
}

/// A `CVIMG` object: an image file (PNG or JPEG) somewhere in the record, or the pixels
/// themselves behind a 64 byte header at 0xC0 to 0x100.
fn pasted(b: &[u8]) -> Result<Image, String> {
    if let Some(at) = b.windows(PNG.len()).position(|w| w == PNG) {
        let img = crate::png::decode_png_reduced(&b[at..], KEEP_PIXELS)
            .map_err(|e| format!("PNG refused: {e}"))?;
        return Ok(img);
    }
    let u32_at = |o: usize| {
        b.get(o..o + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
    };
    // Flags 2 are plain pixels, 0x1002 an image file.
    let header = (u32_at(0xDC), u32_at(0xE0));
    if header.1 == Some(0x1002) && b.get(0x100..0x103) == Some(&[0xFF, 0xD8, 0xFF]) {
        let img = crate::jpeg::decode(&b[0x100..]).map_err(|e| format!("JPEG refused: {e}"))?;
        return Ok(crate::png::reduce(img, KEEP_PIXELS));
    }
    if header != (Some(0x40), Some(2)) {
        return Err("no picture of a kind that is read is in its record".into());
    }
    let [h, w, channels, stride] = [0xE4, 0xE8, 0xEC, 0xF0].map(|o| u32_at(o).unwrap_or(0));
    let fits = w > 0
        && h > 0
        && w <= crate::png::MAX_DIMENSION as usize
        && h <= crate::png::MAX_DIMENSION as usize
        && w * h <= crate::png::MAX_PIXELS
        && matches!(channels, 3 | 4)
        && stride >= w * channels
        && stride <= w * channels + 3;
    let rows = fits
        .then(|| b.get(0x100..0x100 + stride * h))
        .flatten()
        .ok_or("its pixels do not fit its record")?;
    // Blue, green, red; a fourth byte is alpha where any pixel has one set, as in a bitmap.
    let alpha = channels == 4
        && rows
            .chunks_exact(stride)
            .any(|r| r[..w * 4].as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in rows.chunks_exact(stride) {
        for p in row[..w * channels].chunks_exact(channels) {
            rgba.extend_from_slice(&[p[2], p[1], p[0], if alpha { p[3] } else { 255 }]);
        }
    }
    Ok(crate::png::reduce(
        Image {
            width: w as u32,
            height: h as u32,
            rgba,
        },
        KEEP_PIXELS,
    ))
}
