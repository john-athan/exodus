//! Draws a `Scene` into a Direct2D target.

use crate::Error;
use crate::ffi::{End, Image, Target};
use crate::text::draw_text;
use exodus_scene::{Item, PathCommand, Point, Rect, Scene};
use exodus_shell::{Fonts, Frame, Layer, Size};
use std::collections::HashMap;
use std::ops::Range;

/// Draws `scene` into a context whose user space is already in points with y pointing down and
/// the origin at the top-left. `bounds` is the area the background covers.
pub(crate) fn draw_items(scene: &Scene, ctx: &Target, bounds: Size) -> Result<(), Error> {
    draw_with(scene, &|_| Fonts::Document, &[], None, ctx, bounds)
}

/// Draws `frame` as [`draw_items`] does, with each item's text in the fonts the frame names.
pub(crate) fn draw_frame(frame: &Frame, ctx: &Target, bounds: Size) -> Result<(), Error> {
    draw_with(&frame.scene, &|i| frame.fonts_of(i), &[], None, ctx, bounds)
}

/// Draws `frame` as [`draw_frame`] does, with the parts `layers` names drawn into or from the
/// bitmaps in `cache`. Keys this frame does not name leave the cache afterwards.
pub(crate) fn draw_frame_layers(
    frame: &Frame,
    layers: &[Layer],
    cache: &mut LayerCache,
    ctx: &Target,
    bounds: Size,
) -> Result<(), Error> {
    let result = draw_with(
        &frame.scene,
        &|i| frame.fonts_of(i),
        layers,
        Some(&mut *cache),
        ctx,
        bounds,
    );
    cache
        .kept
        .retain(|k, _| layers.iter().any(|l| l.key() == *k));
    result
}

/// Bitmaps a window keeps between frames, by key: see [`Layer`].
#[derive(Default)]
pub struct LayerCache {
    kept: HashMap<u64, Kept>,
}

impl LayerCache {
    pub fn new() -> LayerCache {
        LayerCache::default()
    }
    /// Whether a bitmap is kept under `key`.
    pub fn contains(&self, key: u64) -> bool {
        self.kept.contains_key(&key)
    }
    /// How many bitmaps are kept.
    pub fn len(&self) -> usize {
        self.kept.len()
    }
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
}

impl std::fmt::Debug for LayerCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut keys: Vec<_> = self.kept.keys().collect();
        keys.sort();
        f.debug_struct("LayerCache").field("keys", &keys).finish()
    }
}

struct Kept {
    image: Image,
    /// Where the bitmap sat in the scene when it was kept, snapped out to whole pixels.
    rect: Rect,
}

/// The largest side of a kept bitmap, in pixels (as for offscreen renders).
const MAX_SIDE: f64 = 16384.0;

fn draw_with(
    scene: &Scene,
    fonts: &dyn Fn(usize) -> Fonts,
    layers: &[Layer],
    cache: Option<&mut LayerCache>,
    ctx: &Target,
    bounds: Size,
) -> Result<(), Error> {
    let mut none = LayerCache::default();
    let cache = cache.unwrap_or(&mut none);
    check_layers(scene, layers, cache)?;
    if let Some(bg) = scene.background {
        ctx.fill_rect(
            Rect {
                x: 0.0,
                y: 0.0,
                width: bounds.width,
                height: bounds.height,
            },
            bg,
        );
    }
    let mut depth = 0_usize;
    let result = run_layers(scene, fonts, layers, cache, ctx, &mut depth);
    let unbalanced = depth > 0;
    for _ in 0..depth {
        ctx.restore();
    }
    result?;
    if unbalanced {
        return Err(Error::UnbalancedClip);
    }
    Ok(())
}

fn finite_rect(r: &Rect) -> bool {
    [r.x, r.y, r.width, r.height].iter().all(|n| n.is_finite())
}

/// Refuses layers that cannot be drawn as asked, before anything is drawn.
fn check_layers(scene: &Scene, layers: &[Layer], cache: &LayerCache) -> Result<(), Error> {
    let n = scene.items.len();
    let mut keeps: Vec<&Range<usize>> = Vec::new();
    for l in layers {
        match l {
            Layer::Keep { items, clip, .. } => {
                if items.start > items.end || items.end > n {
                    return Err(Error::InvalidLayer("kept items outside the scene"));
                }
                if !finite_rect(clip) {
                    return Err(Error::NonFinite("layer clip"));
                }
                keeps.push(items);
            }
            Layer::Reuse { key, at, clip, map } => {
                if *at > n {
                    return Err(Error::InvalidLayer("reused layer drawn past the scene"));
                }
                if !finite_rect(clip)
                    || ![map.sx, map.sy, map.dx, map.dy]
                        .iter()
                        .all(|v| v.is_finite())
                {
                    return Err(Error::NonFinite("layer clip or mapping"));
                }
                let kept_now = layers
                    .iter()
                    .any(|o| matches!(o, Layer::Keep { key: k, items, .. } if k == key && items.end <= *at));
                if !cache.contains(*key) && !kept_now {
                    return Err(Error::InvalidLayer("reused a layer that is not kept"));
                }
            }
        }
    }
    keeps.sort_by_key(|r| (r.start, r.end));
    if keeps.windows(2).any(|w| w[0].end > w[1].start) {
        return Err(Error::InvalidLayer("kept item ranges overlap"));
    }
    Ok(())
}

fn run_layers(
    scene: &Scene,
    fonts: &dyn Fn(usize) -> Fonts,
    layers: &[Layer],
    cache: &mut LayerCache,
    ctx: &Target,
    depth: &mut usize,
) -> Result<(), Error> {
    let n = scene.items.len();
    let mut i = 0;
    loop {
        for l in layers {
            if let Layer::Reuse { key, at, clip, map } = l
                && *at == i
                && let Some(kept) = cache.kept.get(key)
            {
                ctx.save();
                ctx.clip_rect(*clip);
                ctx.translate(map.dx, map.dy);
                ctx.scale(map.sx, map.sy);
                ctx.draw_image(&kept.image, kept.rect);
                ctx.restore();
            }
        }
        let keep = layers.iter().find_map(|l| match l {
            Layer::Keep { key, items, clip } if items.start == i && items.end > i => {
                Some((*key, items.clone(), *clip))
            }
            _ => None,
        });
        if let Some((key, items, clip)) = keep {
            match capture(scene, items.clone(), clip, fonts, ctx)? {
                Some(kept) => {
                    ctx.save();
                    ctx.clip_rect(clip);
                    ctx.draw_image(&kept.image, kept.rect);
                    ctx.restore();
                    cache.kept.insert(key, kept);
                }
                None => {
                    cache.kept.remove(&key);
                }
            }
            i = items.end;
            continue;
        }
        if i == n {
            return Ok(());
        }
        draw_item(scene, i, fonts, ctx, depth)?;
        i += 1;
    }
}

/// Draws `items` of `scene` into a new bitmap that covers `clip` at the context's pixel density.
/// `None` when the clip covers no whole pixel.
fn capture(
    scene: &Scene,
    items: Range<usize>,
    clip: Rect,
    fonts: &dyn Fn(usize) -> Fonts,
    ctx: &Target,
) -> Result<Option<Kept>, Error> {
    let s = ctx.device_scale();
    // Snap out to whole device pixels so the bitmap lands on the pixel grid.
    let x0 = (clip.x * s).floor();
    let y0 = (clip.y * s).floor();
    let x1 = ((clip.x + clip.width) * s).ceil();
    let y1 = ((clip.y + clip.height) * s).ceil();
    let (w, h) = (x1 - x0, y1 - y0);
    if !(s.is_finite() && s > 0.0) || w < 1.0 || h < 1.0 {
        return Ok(None);
    }
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(Error::InvalidSize {
            width: clip.width,
            height: clip.height,
            scale: s,
        });
    }
    // Direct2D's y axis already points down, as the scene's does: no flip, only the shift of
    // the clip's corner to the bitmap's.
    let b = ctx.compatible((w as u32, h as u32), (w / s, h / s))?;
    b.begin();
    b.translate(-x0 / s, -y0 / s);
    let mut depth = 0_usize;
    let mut result = Ok(());
    for i in items {
        result = draw_item(scene, i, fonts, &b, &mut depth);
        if result.is_err() {
            break;
        }
    }
    let unbalanced = depth > 0;
    for _ in 0..depth {
        b.restore();
    }
    let ended = b.end();
    result?;
    if unbalanced {
        return Err(Error::UnbalancedClip);
    }
    if ended != End::Done {
        return Err(Error::Platform("drawing a kept layer"));
    }
    Ok(Some(Kept {
        image: b.kept_image()?,
        rect: Rect {
            x: x0 / s,
            y: y0 / s,
            width: w / s,
            height: h / s,
        },
    }))
}

fn draw_item(
    scene: &Scene,
    i: usize,
    fonts: &dyn Fn(usize) -> Fonts,
    ctx: &Target,
    depth: &mut usize,
) -> Result<(), Error> {
    match &scene.items[i] {
        Item::Path {
            commands,
            stroke,
            fill,
        } => {
            check_path(commands)?;
            if let Some(color) = fill {
                ctx.fill_path(commands, *color)?;
            }
            if let Some(stroke) = stroke {
                ctx.stroke_path(commands, stroke)?;
            }
        }
        Item::Text {
            at,
            runs,
            h,
            v,
            rotation,
        } => draw_text(ctx, *at, runs, *h, *v, *rotation, fonts(i))?,
        Item::PushClip(r) => {
            if !finite_rect(r) {
                return Err(Error::NonFinite("clip rectangle"));
            }
            ctx.save();
            *depth += 1;
            ctx.clip_rect(*r);
        }
        Item::PopClip => {
            if *depth == 0 {
                return Err(Error::UnbalancedClip);
            }
            ctx.restore();
            *depth -= 1;
        }
        Item::Image {
            rect,
            width,
            height,
            rgba,
        } => {
            if !finite_rect(rect) {
                return Err(Error::NonFinite("picture rectangle"));
            }
            // A picture whose pixels do not match its size is not drawn (the layout warned).
            if let Ok(image) = ctx.image_from_rgba(*width as usize, *height as usize, rgba) {
                ctx.draw_image(&image, *rect);
            }
        }
    }
    Ok(())
}

/// Direct2D draws garbage for a non-finite point; a scene with one is a bug upstream.
fn check_path(commands: &[PathCommand]) -> Result<(), Error> {
    let ok = |p: &Point| p.x.is_finite() && p.y.is_finite();
    let fine = commands.iter().all(|c| match c {
        PathCommand::MoveTo(p) | PathCommand::LineTo(p) => ok(p),
        PathCommand::CubicTo(a, b, p) => ok(a) && ok(b) && ok(p),
        PathCommand::Close => true,
    });
    if fine {
        Ok(())
    } else {
        Err(Error::NonFinite("path coordinate"))
    }
}

/// Whether `scene` could be drawn: finite numbers, clips that match.
pub(crate) fn check_scene(scene: &Scene) -> Result<(), Error> {
    let mut depth = 0_usize;
    for item in &scene.items {
        match item {
            Item::Path { commands, .. } => check_path(commands)?,
            Item::PushClip(r) => {
                if !finite_rect(r) {
                    return Err(Error::NonFinite("clip rectangle"));
                }
                depth += 1;
            }
            Item::PopClip => {
                if depth == 0 {
                    return Err(Error::UnbalancedClip);
                }
                depth -= 1;
            }
            Item::Image { rect, .. } => {
                if !finite_rect(rect) {
                    return Err(Error::NonFinite("picture rectangle"));
                }
            }
            Item::Text { at, rotation, .. } => {
                if !(at.x.is_finite() && at.y.is_finite() && rotation.is_finite()) {
                    return Err(Error::NonFinite("text position"));
                }
            }
        }
    }
    if depth > 0 {
        return Err(Error::UnbalancedClip);
    }
    Ok(())
}
