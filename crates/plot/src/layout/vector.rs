//! A vector picture (a metafile, a typeset formula) stretched into its rectangle: its items
//! mapped from the picture's own units to the page.

use super::{Ctx, Frame};
use exodus_model as m;
use exodus_scene::{Item, PathCommand, Point, Rect, Scene, Stroke};

/// `item` with every place mapped by `x' = x * sx + dx`, `y' = y * sy + dy`. Widths and dashes
/// scale by the geometric mean of the two, letters by the vertical one.
fn placed(item: &Item, (sx, sy, dx, dy): (f64, f64, f64, f64)) -> Item {
    let p = |p: Point| Point {
        x: p.x * sx + dx,
        y: p.y * sy + dy,
    };
    let r = |r: Rect| Rect {
        x: r.x * sx + dx,
        y: r.y * sy + dy,
        width: r.width * sx,
        height: r.height * sy,
    };
    let k = (sx * sy).abs().sqrt();
    match item {
        Item::Path {
            commands,
            stroke,
            fill,
        } => Item::Path {
            commands: commands
                .iter()
                .map(|c| match *c {
                    PathCommand::MoveTo(a) => PathCommand::MoveTo(p(a)),
                    PathCommand::LineTo(a) => PathCommand::LineTo(p(a)),
                    PathCommand::CubicTo(a, b, c) => PathCommand::CubicTo(p(a), p(b), p(c)),
                    PathCommand::Close => PathCommand::Close,
                })
                .collect(),
            stroke: stroke.as_ref().map(|s| Stroke {
                width: s.width * k,
                dash: s.dash.iter().map(|d| d * k).collect(),
                ..s.clone()
            }),
            fill: *fill,
        },
        Item::Text {
            at,
            runs,
            h,
            v,
            rotation,
        } => Item::Text {
            at: p(*at),
            runs: runs
                .iter()
                .map(|run| {
                    let mut run = run.clone();
                    run.size *= sy.abs();
                    run
                })
                .collect(),
            h: *h,
            v: *v,
            rotation: *rotation,
        },
        Item::PushClip(c) => Item::PushClip(r(*c)),
        Item::PopClip => Item::PopClip,
        Item::Image {
            rect,
            width,
            height,
            rgba,
        } => Item::Image {
            rect: r(*rect),
            width: *width,
            height: *height,
            rgba: rgba.clone(),
        },
    }
}

impl Ctx<'_> {
    pub(super) fn vector_picture(&mut self, pic: &m::Picture, scene: &Scene, frame: &Frame) {
        let (x0, y0) = (
            frame.x + pic.from.0 * frame.w,
            frame.y + pic.from.1 * frame.h,
        );
        let (x1, y1) = (frame.x + pic.to.0 * frame.w, frame.y + pic.to.1 * frame.h);
        let sx = (x1 - x0) / scene.width;
        let sy = (y1 - y0) / scene.height;
        if !(sx > 0.0 && sy > 0.0 && sx.is_finite() && sy.is_finite() && x0.is_finite()) {
            self.warn(
                "picture",
                "a vector picture has no usable size or place; not drawn".to_string(),
            );
            return;
        }
        self.items
            .extend(scene.items.iter().map(|i| placed(i, (sx, sy, x0, y0))));
    }
}
