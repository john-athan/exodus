//! Offscreen rendering: a scene into pixels, a PNG, a TIFF or a PDF, with no window.

use crate::Error;
use crate::ffi::{Container, End, Target, WicBitmap};
use crate::gfx::{LayerCache, draw_frame, draw_frame_layers, draw_items};
use exodus_scene::{Item, Scene};
use exodus_shell::{Fonts, Frame, Layer, Size};

/// Pixels of a rendered scene: RGBA, 8 bits per channel, sRGB, alpha premultiplied, rows packed
/// top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Image {
    /// The pixel at column `x`, row `y` (row 0 is the top) as `[r, g, b, a]`.
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

pub(crate) const MAX_SIDE: f64 = 16384.0;

type DrawFn<'a> = dyn Fn(&Target, Size) -> Result<(), Error> + 'a;

/// The size in pixels of `scene` at `scale`, if it is a size at all.
fn pixel_size(scene: &Scene, scale: f64) -> Result<(usize, usize), Error> {
    let w = (scene.width * scale).ceil();
    let h = (scene.height * scale).ceil();
    let valid = scale.is_finite()
        && scale > 0.0
        && w.is_finite()
        && h.is_finite()
        && (1.0..=MAX_SIDE).contains(&w)
        && (1.0..=MAX_SIDE).contains(&h);
    if valid {
        Ok((w as usize, h as usize))
    } else {
        Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale,
        })
    }
}

/// Draws into a new bitmap of `w` by `h` pixels at `scale` pixels per point.
fn render_into(
    w: usize,
    h: usize,
    scale: f64,
    bounds: Size,
    draw: &DrawFn<'_>,
) -> Result<WicBitmap, Error> {
    let bitmap = WicBitmap::new(w, h)?;
    let target = Target::for_bitmap(&bitmap, scale)?;
    target.begin();
    // The bitmap starts transparent; the scene's own background covers it when it has one.
    let drawn = draw(&target, bounds);
    let ended = target.end();
    drawn?;
    if ended != End::Done {
        return Err(Error::Platform("EndDraw"));
    }
    Ok(bitmap)
}

fn render(scene: &Scene, scale: f64, draw: &DrawFn<'_>) -> Result<WicBitmap, Error> {
    let (w, h) = pixel_size(scene, scale)?;
    // The background covers every pixel, including the partial one at a fractional edge.
    let bounds = Size {
        width: w as f64 / scale,
        height: h as f64 / scale,
    };
    render_into(w, h, scale, bounds, draw)
}

/// Renders `scene` at `scale` pixels per point (2.0 for a dense display) and returns the pixels.
pub fn render_rgba(scene: &Scene, scale: f64) -> Result<Image, Error> {
    let bitmap = render(scene, scale, &|t, size| draw_items(scene, t, size))?;
    Ok(Image {
        width: bitmap.width,
        height: bitmap.height,
        rgba: bitmap.pixels()?,
    })
}

/// Renders `scene` at `scale` pixels per point and returns a PNG file.
pub fn render_png(scene: &Scene, scale: f64) -> Result<Vec<u8>, Error> {
    render(scene, scale, &|t, size| draw_items(scene, t, size))?.encode(Container::Png, None)
}

/// Renders a window frame (interface and document fonts as it names them) at `scale` pixels
/// per point and returns a PNG file.
pub fn render_frame_png(frame: &Frame, scale: f64) -> Result<Vec<u8>, Error> {
    render(&frame.scene, scale, &|t, size| draw_frame(frame, t, size))?.encode(Container::Png, None)
}

/// Renders a window frame as a window draws it, with the parts `layers` names drawn into or from
/// the bitmaps in `cache`, and returns the pixels.
pub fn render_layers_rgba(
    frame: &Frame,
    layers: &[Layer],
    cache: &mut LayerCache,
    scale: f64,
) -> Result<Image, Error> {
    let cache = std::cell::RefCell::new(cache);
    let bitmap = render(&frame.scene, scale, &|t, size| {
        draw_frame_layers(frame, layers, &mut cache.borrow_mut(), t, size)
    })?;
    Ok(Image {
        width: bitmap.width,
        height: bitmap.height,
        rgba: bitmap.pixels()?,
    })
}

/// A raster file format for [`render_raster`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raster {
    Png,
    Tiff,
}

/// Renders `scene` into a bitmap of exactly `width` by `height` pixels and returns it as a file
/// of the given format that records `dpi`.
pub fn render_raster(
    scene: &Scene,
    width: usize,
    height: usize,
    dpi: f64,
    format: Raster,
) -> Result<Vec<u8>, Error> {
    let valid = scene.width > 0.0
        && scene.height > 0.0
        && scene.width.is_finite()
        && scene.height.is_finite()
        && (1..=MAX_SIDE as usize).contains(&width)
        && (1..=MAX_SIDE as usize).contains(&height)
        && dpi.is_finite()
        && dpi > 0.0;
    if !valid {
        return Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale: dpi,
        });
    }
    let bitmap = WicBitmap::new(width, height)?;
    // Direct2D draws at one density only: scale the scene to the bitmap by a transform and
    // leave the target at 96 DPI, so one scene point is one device independent pixel.
    let target = Target::for_bitmap(&bitmap, 1.0)?;
    target.begin();
    target.scale(width as f64 / scene.width, height as f64 / scene.height);
    let drawn = draw_items(
        scene,
        &target,
        Size {
            width: scene.width,
            height: scene.height,
        },
    );
    let ended = target.end();
    drawn?;
    if ended != End::Done {
        return Err(Error::Platform("EndDraw"));
    }
    bitmap.encode(
        match format {
            Raster::Png => Container::Png,
            Raster::Tiff => Container::Tiff,
        },
        Some(dpi),
    )
}

/// The scene with every text item replaced by the outlines of its glyphs, filled.
fn outlined(scene: &Scene) -> Result<Scene, Error> {
    let mut items = Vec::with_capacity(scene.items.len());
    for item in &scene.items {
        match item {
            Item::Text {
                at,
                runs,
                h,
                v,
                rotation,
            } => {
                for (commands, color) in
                    crate::text::outline_text(*at, runs, *h, *v, *rotation, Fonts::Document)?
                {
                    items.push(Item::Path {
                        commands,
                        stroke: None,
                        fill: Some(color),
                    });
                }
            }
            other => items.push(other.clone()),
        }
    }
    Ok(Scene {
        items,
        ..scene.clone()
    })
}

/// Renders `scene` as a one-page PDF of `width` by `height` points. Paths stay vectors and
/// text becomes the outlines of its glyphs (a PDF writer of our own carries no fonts, see
/// `docs/windows.md`): it looks the same everywhere and cannot be selected as text.
pub fn render_pdf(scene: &Scene, width: f64, height: f64) -> Result<Vec<u8>, Error> {
    let valid = scene.width > 0.0
        && scene.height > 0.0
        && scene.width.is_finite()
        && scene.height.is_finite()
        && width.is_finite()
        && height.is_finite()
        && width > 0.0
        && height > 0.0;
    if !valid {
        return Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale: width,
        });
    }
    // The same checks the screen draws with: a scene Direct2D would refuse is refused here.
    crate::gfx::check_scene(scene)?;
    Ok(crate::pdf::write_page(&outlined(scene)?, width, height))
}
