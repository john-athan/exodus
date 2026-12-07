//! Offscreen rendering: a scene into pixels or a PNG, with no window and no screen.

use crate::Error;
use crate::app::{Frame, Layer, Size};
use crate::draw::{LayerCache, draw_frame, draw_frame_layers, draw_items};
use crate::ffi::Bitmap;
use ordinate_scene::Scene;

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

const MAX_SIDE: f64 = 16384.0;

fn render(scene: &Scene, scale: f64) -> Result<Bitmap, Error> {
    render_with(scene, scale, &|scene, ctx, size| {
        draw_items(scene, ctx, size)
    })
}

type DrawFn<'a> = dyn Fn(&Scene, &crate::ffi::Context<'_>, Size) -> Result<(), Error> + 'a;

fn render_with(scene: &Scene, scale: f64, draw: &DrawFn<'_>) -> Result<Bitmap, Error> {
    let w = (scene.width * scale).ceil();
    let h = (scene.height * scale).ceil();
    let valid = scale.is_finite()
        && scale > 0.0
        && w.is_finite()
        && h.is_finite()
        && (1.0..=MAX_SIDE).contains(&w)
        && (1.0..=MAX_SIDE).contains(&h);
    if !valid {
        return Err(Error::InvalidSize {
            width: scene.width,
            height: scene.height,
            scale,
        });
    }
    let bitmap = Bitmap::new(w as usize, h as usize)?;
    let ctx = bitmap.context();
    // Scene space is points, origin top-left, y down. Flip once, here: the bitmap's own origin
    // is bottom-left, so move it to the top edge and mirror y while scaling to pixels.
    ctx.translate(0.0, h);
    ctx.scale(scale, -scale);
    draw(
        scene,
        &ctx,
        // The background covers every pixel, including the partial one at a fractional edge.
        Size {
            width: w / scale,
            height: h / scale,
        },
    )?;
    Ok(bitmap)
}

/// Renders `scene` at `scale` pixels per point (2.0 for Retina) and returns the pixels.
pub fn render_rgba(scene: &Scene, scale: f64) -> Result<Image, Error> {
    let bitmap = render(scene, scale)?;
    Ok(Image {
        width: bitmap.width,
        height: bitmap.height,
        rgba: bitmap.pixels()?,
    })
}

/// Renders `scene` at `scale` pixels per point and returns a PNG file.
pub fn render_png(scene: &Scene, scale: f64) -> Result<Vec<u8>, Error> {
    render(scene, scale)?.png()
}

/// Renders a window frame (interface and document fonts as it names them) at `scale` pixels
/// per point and returns a PNG file.
pub fn render_frame_png(frame: &Frame, scale: f64) -> Result<Vec<u8>, Error> {
    render_with(&frame.scene, scale, &|_, ctx, size| {
        draw_frame(frame, ctx, size)
    })?
    .png()
}

/// Renders a window frame as a window draws it, with the parts `layers` names drawn into or from
/// the bitmaps in `cache`, and returns the pixels. Call it frame after frame with the same cache
/// to see what a window shows during a transition.
pub fn render_layers_rgba(
    frame: &Frame,
    layers: &[Layer],
    cache: &mut LayerCache,
    scale: f64,
) -> Result<Image, Error> {
    let cache = std::cell::RefCell::new(cache);
    let bitmap = render_with(&frame.scene, scale, &|_, ctx, size| {
        draw_frame_layers(frame, layers, &mut cache.borrow_mut(), ctx, size)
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
    let bitmap = Bitmap::new(width, height)?;
    let ctx = bitmap.context();
    ctx.translate(0.0, height as f64);
    ctx.scale(width as f64 / scene.width, -(height as f64 / scene.height));
    draw_items(
        scene,
        &ctx,
        Size {
            width: scene.width,
            height: scene.height,
        },
    )?;
    let uti = match format {
        Raster::Png => "public.png",
        Raster::Tiff => "public.tiff",
    };
    bitmap.encode(uti, Some(dpi))
}

/// Renders `scene` as a one-page PDF of `width` by `height` points. Text stays text with its
/// fonts embedded; paths stay vectors.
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
    crate::ffi::pdf_page(width, height, |ctx| {
        // The page's y axis points up; the scene's points down from the top-left corner.
        ctx.translate(0.0, height);
        ctx.scale(width / scene.width, -(height / scene.height));
        draw_items(
            scene,
            ctx,
            Size {
                width: scene.width,
                height: scene.height,
            },
        )
    })
}
