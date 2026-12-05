//! Draws a `Scene` into a CoreGraphics context.

use crate::Error;
use crate::app::{Fonts, Frame, Size};
use crate::ffi::Context;
use crate::text::draw_text;
use ordinate_scene::{Item, PathCommand, Point, Rect, Scene, Stroke};

/// Draws `scene` into a context whose user space is already in points with y pointing down and
/// the origin at the top-left. `bounds` is the area the background covers.
pub(crate) fn draw_items(scene: &Scene, ctx: &Context<'_>, bounds: Size) -> Result<(), Error> {
    draw_with(scene, &|_| Fonts::Document, ctx, bounds)
}

/// Draws `frame` as [`draw_items`] does, with each item's text in the fonts the frame names.
pub(crate) fn draw_frame(frame: &Frame, ctx: &Context<'_>, bounds: Size) -> Result<(), Error> {
    draw_with(&frame.scene, &|i| frame.fonts_of(i), ctx, bounds)
}

fn draw_with(
    scene: &Scene,
    fonts: &dyn Fn(usize) -> Fonts,
    ctx: &Context<'_>,
    bounds: Size,
) -> Result<(), Error> {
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
    let result = run_items(scene, fonts, ctx, &mut depth);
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

fn run_items(
    scene: &Scene,
    fonts: &dyn Fn(usize) -> Fonts,
    ctx: &Context<'_>,
    depth: &mut usize,
) -> Result<(), Error> {
    for (i, item) in scene.items.iter().enumerate() {
        match item {
            Item::Path {
                commands,
                stroke,
                fill,
            } => {
                check_path(commands)?;
                ctx.save();
                if let Some(color) = fill {
                    ctx.set_fill(*color);
                    build_path(ctx, commands);
                    ctx.fill_path();
                }
                if let Some(stroke) = stroke {
                    apply_stroke(ctx, stroke);
                    build_path(ctx, commands);
                    ctx.stroke_path();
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
                if ![r.x, r.y, r.width, r.height].iter().all(|n| n.is_finite()) {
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
    for c in commands {
        match *c {
            PathCommand::MoveTo(p) => ctx.move_to(p),
            PathCommand::LineTo(p) => ctx.line_to(p),
            PathCommand::CubicTo(a, b, p) => ctx.curve_to(a, b, p),
            PathCommand::Close => ctx.close_path(),
        }
    }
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
