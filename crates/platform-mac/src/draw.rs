//! Draws a `Scene` into a CoreGraphics context.

use crate::Error;
use crate::app::{Fonts, Frame, Layer, Size};
use crate::ffi::{Bitmap, CgImage, Context};
use crate::text::draw_text;
use ordinate_scene::{Color, Item, PathCommand, Point, Rect, Scene, Stroke};
use std::collections::HashMap;
use std::ops::Range;

/// Draws `scene` into a context whose user space is already in points with y pointing down and
/// the origin at the top-left. `bounds` is the area the background covers.
pub(crate) fn draw_items(scene: &Scene, ctx: &Context<'_>, bounds: Size) -> Result<(), Error> {
    draw_with(scene, &|_| Fonts::Document, &[], None, ctx, bounds)
}

/// Draws `frame` as [`draw_items`] does, with each item's text in the fonts the frame names.
pub(crate) fn draw_frame(frame: &Frame, ctx: &Context<'_>, bounds: Size) -> Result<(), Error> {
    draw_with(&frame.scene, &|i| frame.fonts_of(i), &[], None, ctx, bounds)
}

/// Draws `frame` as [`draw_frame`] does, with the parts `layers` names drawn into or from the
/// bitmaps in `cache`. Keys this frame does not name leave the cache afterwards.
pub(crate) fn draw_frame_layers(
    frame: &Frame,
    layers: &[Layer],
    cache: &mut LayerCache,
    ctx: &Context<'_>,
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
    image: CgImage,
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
    ctx: &Context<'_>,
    bounds: Size,
) -> Result<(), Error> {
    let mut none = LayerCache::default();
    let cache = cache.unwrap_or(&mut none);
    check_layers(scene, layers, cache)?;
    if let Some(bg) = scene.background {
        ctx.save();
        ctx.set_fill(bg);
        ctx.fill_rect(Rect {
            x: 0.0,
            y: 0.0,
            width: bounds.width,
            height: bounds.height,
        });
        ctx.restore();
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
    ctx: &Context<'_>,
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
    ctx: &Context<'_>,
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
    let bitmap = Bitmap::new(w as usize, h as usize)?;
    let b = bitmap.context();
    b.translate(0.0, h);
    b.scale(s, -s);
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
    result?;
    if unbalanced {
        return Err(Error::UnbalancedClip);
    }
    Ok(Some(Kept {
        image: bitmap.image()?,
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
    ctx: &Context<'_>,
    depth: &mut usize,
) -> Result<(), Error> {
    match &scene.items[i] {
        Item::Path {
            commands,
            stroke,
            fill,
        } => {
            check_path(commands)?;
            ctx.save();
            if let Some(color) = fill {
                fill_in_parts(ctx, commands, *color);
            }
            if let Some(stroke) = stroke {
                apply_stroke(ctx, stroke);
                stroke_in_parts(ctx, commands, stroke);
            }
            ctx.restore();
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
            if let Some(b) = Bitmap::from_rgba(*width as usize, *height as usize, rgba)? {
                ctx.draw_image(&b.image()?, *rect);
            }
        }
    }
    Ok(())
}

fn apply_stroke(ctx: &Context<'_>, s: &Stroke) {
    ctx.set_stroke(s.color);
    ctx.set_line_width(s.width);
    ctx.set_line_cap(s.cap);
    ctx.set_line_join(s.join);
    ctx.set_dash(&s.dash);
}

fn build_path(ctx: &Context<'_>, commands: &[PathCommand]) {
    ctx.begin_path();
    add_commands(ctx, commands);
}

fn add_commands(ctx: &Context<'_>, commands: &[PathCommand]) {
    for c in commands {
        match *c {
            PathCommand::MoveTo(p) => ctx.move_to(p),
            PathCommand::LineTo(p) => ctx.line_to(p),
            PathCommand::CubicTo(a, b, p) => ctx.curve_to(a, b, p),
            PathCommand::Close => ctx.close_path(),
        }
    }
}

/// A stroked path with more commands than this is drawn in parts.
const STROKE_PARTS_ABOVE: usize = 1024;
/// Most commands one stroke call gets when a long path is drawn in parts.
const STROKE_PART: usize = 16;

/// Strokes `commands` as one path when it has at most [`STROKE_PARTS_ABOVE`] commands, else in
/// parts of at most [`STROKE_PART`]. CoreGraphics rasterises a stroke by intersecting the edges
/// of its outline, and a dense line gives a huge number of crossings: 15779140
/// Force-Deflection-Cyclic (13 lines of 30000 points) took 7 s as whole paths, 0.18 s in parts
/// of 16. Short subpaths are grouped into parts; an open subpath of straight lines longer than
/// a part is cut, each piece starting one segment back so the join at the cut is still drawn
/// (that segment is drawn twice, which darkens its anti-aliased edge a little). Dashed lines
/// are only grouped, never cut, so the dash pattern runs on as before. A translucent stroke is
/// drawn inside one transparency layer, so where its parts overlap it is no darker than as one
/// path.
fn stroke_in_parts(ctx: &Context<'_>, commands: &[PathCommand], stroke: &Stroke) {
    if commands.len() <= STROKE_PARTS_ABOVE {
        build_path(ctx, commands);
        ctx.stroke_path();
        return;
    }
    let layered = stroke.color.a != 255;
    if layered {
        ctx.begin_layer(f64::from(stroke.color.a) / 255.0);
        ctx.set_stroke(Color {
            a: 255,
            ..stroke.color
        });
    }
    let cut = stroke.dash.is_empty();
    let mut pending = 0_usize;
    ctx.begin_path();
    let flush = |pending: &mut usize| {
        if *pending > 0 {
            ctx.stroke_path();
            ctx.begin_path();
            *pending = 0;
        }
    };
    let mut i = 0;
    while i < commands.len() {
        let end = commands[i + 1..]
            .iter()
            .position(|c| matches!(c, PathCommand::MoveTo(_)))
            .map_or(commands.len(), |k| i + 1 + k);
        let sub = &commands[i..end];
        i = end;
        if pending + sub.len() > STROKE_PART {
            flush(&mut pending);
        }
        let lines_only = sub[1..].iter().all(|c| matches!(c, PathCommand::LineTo(_)));
        let start = match sub[0] {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(p),
            _ => None,
        };
        match start {
            Some(start) if cut && lines_only && sub.len() > STROKE_PART => {
                let pts: Vec<Point> = std::iter::once(start)
                    .chain(sub[1..].iter().filter_map(|c| match c {
                        PathCommand::LineTo(p) => Some(*p),
                        _ => None,
                    }))
                    .collect();
                let mut k = 0;
                while k + 1 < pts.len() {
                    let to = (k + STROKE_PART).min(pts.len() - 1);
                    let from = k.saturating_sub(1);
                    ctx.move_to(pts[from]);
                    for p in &pts[from + 1..=to] {
                        ctx.line_to(*p);
                    }
                    ctx.stroke_path();
                    ctx.begin_path();
                    k = to;
                }
            }
            _ => {
                add_commands(ctx, sub);
                pending += sub.len();
            }
        }
    }
    flush(&mut pending);
    if layered {
        ctx.end_layer();
    }
}

/// A filled path with more commands than this is filled in parts when that leaves the shape as
/// it is.
const FILL_PARTS_ABOVE: usize = 1024;
/// Most commands one fill call gets when a long path is filled in parts.
const FILL_PART: usize = 16;

/// Fills `commands` (nonzero winding) as one path when it has at most [`FILL_PARTS_ABOVE`]
/// commands, else in groups of whole subpaths of at most [`FILL_PART`] commands. CoreGraphics'
/// anti-aliased fill grows far faster than the number of subpaths in one path: 12734 circles
/// (24531040 haikui, the symbols of one series joined by the app) took 8 s at 2x as one path,
/// and 20729971 (629514 commands) did not finish in 180 s. The parts are as small as for
/// strokes: on 23506208 a frame took 0.17 s in parts of 16 commands, 0.36 s in parts of 64 and
/// 1.6 s in parts of 256. A part is filled on its own, so where subpaths
/// overlap the result is the union of the parts; that is the nonzero fill of the whole only
/// when no subpath can cancel another, so the path is split only when every subpath that
/// encloses an area winds the same way (all symbols of a series do). A path with a hole (an
/// outer and an inner subpath winding opposite ways) is filled as one path, as before. A
/// translucent fill is drawn inside one transparency layer, so overlapping parts are no darker
/// than as one path.
fn fill_in_parts(ctx: &Context<'_>, commands: &[PathCommand], color: Color) {
    ctx.set_fill(color);
    let subpaths = if commands.len() > FILL_PARTS_ABOVE {
        same_winding_subpaths(commands)
    } else {
        None
    };
    let Some(subpaths) = subpaths else {
        build_path(ctx, commands);
        ctx.fill_path();
        return;
    };
    let layered = color.a != 255;
    if layered {
        ctx.begin_layer(f64::from(color.a) / 255.0);
        ctx.set_fill(Color { a: 255, ..color });
    }
    let mut pending = 0_usize;
    ctx.begin_path();
    for sub in subpaths {
        if pending > 0 && pending + sub.len() > FILL_PART {
            ctx.fill_path();
            ctx.begin_path();
            pending = 0;
        }
        add_commands(ctx, &commands[sub.clone()]);
        pending += sub.len();
    }
    if pending > 0 {
        ctx.fill_path();
    }
    if layered {
        ctx.end_layer();
    }
}

/// The subpaths of `commands` (each starts at a `MoveTo`, or at the first command), when every
/// one that encloses an area winds the same way; `None` when two wind opposite ways. The
/// winding of each closed loop is the sign of its area, exact for lines and cubic curves alike.
fn same_winding_subpaths(commands: &[PathCommand]) -> Option<Vec<Range<usize>>> {
    let cross = |a: Point, b: Point| a.x * b.y - a.y * b.x;
    // Whether a loop of twice the signed area `twice` winds as the loops before it did.
    let agrees = |twice: f64, sign: &mut f64| {
        if twice == 0.0 {
            return true;
        }
        if *sign != 0.0 && twice.signum() != *sign {
            return false;
        }
        *sign = twice.signum();
        true
    };
    let mut subpaths = Vec::new();
    let mut sign = 0.0_f64;
    let mut start = 0;
    while start < commands.len() {
        let end = commands[start + 1..]
            .iter()
            .position(|c| matches!(c, PathCommand::MoveTo(_)))
            .map_or(commands.len(), |k| start + 1 + k);
        // Twice the signed area: the shoelace sum over the subpath, closed back to its start.
        let mut twice = 0.0;
        let mut first: Option<Point> = None;
        let mut at: Option<Point> = None;
        for c in &commands[start..end] {
            match *c {
                PathCommand::MoveTo(p) => {
                    first = Some(p);
                    at = Some(p);
                }
                PathCommand::LineTo(p) => {
                    if let Some(a) = at {
                        twice += cross(a, p);
                    } else {
                        first = Some(p);
                    }
                    at = Some(p);
                }
                PathCommand::CubicTo(b, c, p) => {
                    let a = at.unwrap_or(b);
                    if at.is_none() {
                        first = Some(a);
                    }
                    twice += (6.0 * cross(a, b)
                        + 3.0 * cross(a, c)
                        + cross(a, p)
                        + 3.0 * cross(b, c)
                        + 3.0 * cross(b, p)
                        + 6.0 * cross(c, p))
                        / 10.0;
                    at = Some(p);
                }
                PathCommand::Close => {
                    if let (Some(a), Some(f)) = (at, first) {
                        twice += cross(a, f);
                    }
                    // A command after a close starts a new loop at the same point.
                    if !agrees(std::mem::take(&mut twice), &mut sign) {
                        return None;
                    }
                    at = first;
                }
            }
        }
        if let (Some(a), Some(f)) = (at, first) {
            twice += cross(a, f);
        }
        if !agrees(twice, &mut sign) {
            return None;
        }
        subpaths.push(start..end);
        start = end;
    }
    Some(subpaths)
}

/// CoreGraphics ignores a non-finite point and logs it; a scene with one is a bug upstream.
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
