//! How a sheet, menu or panel looks while it opens or closes. Pure: the amount (0 gone, 1 fully
//! there) comes from the `Overlay` timeline in `animate.rs`; this turns it into items. The
//! state change itself is never delayed: a closing sheet is already closed in the model, and
//! the viewer draws a copy of its last frame (a ghost) fading out on top of what is underneath.

use crate::paint::with_alpha;
use exodus_scene::{Item, PathCommand, Point};

/// How far a sheet slides down while it opens, in points.
pub const SLIDE: f64 = 12.0;

/// How an overlay's items change with the amount.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// A dissolve.
    Fade,
    /// A sheet: the first item is the dimming backdrop and only fades; the rest fades and slides
    /// down from [`SLIDE`] points higher.
    Sheet,
    /// A pop: fades and grows from `from` times its size about `about`. With `backdrop`, the
    /// first item is a dimming backdrop that only fades.
    Pop {
        about: Point,
        from: f64,
        backdrop: bool,
    },
}

/// The offset and scale a look has at `amount`, with Reduce Motion folded in: nothing moves.
pub fn pose(look: Look, amount: f64, reduce: bool) -> (f64, f64) {
    let o = amount.clamp(0.0, 1.0);
    if reduce {
        return (0.0, 1.0);
    }
    match look {
        Look::Fade => (0.0, 1.0),
        Look::Sheet => (-(1.0 - o) * SLIDE, 1.0),
        Look::Pop { from, .. } => (0.0, from + (1.0 - from) * o),
    }
}

fn fade(item: &mut Item, o: f64) {
    match item {
        Item::Path { stroke, fill, .. } => {
            if let Some(s) = stroke {
                s.color = with_alpha(s.color, o);
            }
            if let Some(f) = fill {
                *f = with_alpha(*f, o);
            }
        }
        Item::Text { runs, .. } => {
            for r in runs {
                r.color = with_alpha(r.color, o);
            }
        }
        // Pictures carry no opacity in the scene; they stay as they are.
        Item::PushClip(_) | Item::PopClip | Item::Image { .. } => {}
    }
}

fn place(item: &mut Item, about: Point, s: f64, dy: f64) {
    let map = |p: &mut Point| {
        p.x = about.x + (p.x - about.x) * s;
        p.y = about.y + (p.y - about.y) * s + dy;
    };
    match item {
        Item::Path { commands, .. } => {
            for c in commands {
                match c {
                    PathCommand::MoveTo(a) | PathCommand::LineTo(a) => map(a),
                    PathCommand::CubicTo(a, b, c) => {
                        map(a);
                        map(b);
                        map(c);
                    }
                    PathCommand::Close => {}
                }
            }
        }
        Item::Text { at, runs, .. } => {
            map(at);
            for r in runs {
                r.size *= s;
            }
        }
        Item::PushClip(r) => {
            let mut a = Point { x: r.x, y: r.y };
            let mut b = Point {
                x: r.x + r.width,
                y: r.y + r.height,
            };
            map(&mut a);
            map(&mut b);
            *r = exodus_scene::Rect {
                x: a.x,
                y: a.y,
                width: b.x - a.x,
                height: b.y - a.y,
            };
        }
        Item::PopClip => {}
        Item::Image { rect, .. } => {
            let mut a = Point {
                x: rect.x,
                y: rect.y,
            };
            let mut b = Point {
                x: rect.x + rect.width,
                y: rect.y + rect.height,
            };
            map(&mut a);
            map(&mut b);
            *rect = exodus_scene::Rect {
                x: a.x,
                y: a.y,
                width: b.x - a.x,
                height: b.y - a.y,
            };
        }
    }
}

/// `items` as they look at `amount` of `look`. At 1 they are untouched.
pub fn apply(items: &mut [Item], look: Look, amount: f64, reduce: bool) {
    let o = amount.clamp(0.0, 1.0);
    if o >= 1.0 {
        return;
    }
    let (dy, s) = pose(look, o, reduce);
    let (about, backdrop) = match look {
        Look::Fade => (Point { x: 0.0, y: 0.0 }, false),
        Look::Sheet => (Point { x: 0.0, y: 0.0 }, true),
        Look::Pop {
            about, backdrop, ..
        } => (about, backdrop),
    };
    for (i, item) in items.iter_mut().enumerate() {
        fade(item, o);
        if backdrop && i == 0 {
            continue;
        }
        if dy != 0.0 || s != 1.0 {
            place(item, about, s, dy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::{Color, Rect};

    fn fill(x: f64) -> Item {
        Item::Path {
            commands: vec![
                PathCommand::MoveTo(Point { x, y: 10.0 }),
                PathCommand::LineTo(Point {
                    x: x + 10.0,
                    y: 20.0,
                }),
            ],
            stroke: None,
            fill: Some(Color {
                r: 0,
                g: 0,
                b: 0,
                a: 200,
            }),
        }
    }

    fn alpha(i: &Item) -> u8 {
        match i {
            Item::Path { fill, .. } => fill.map_or(0, |c| c.a),
            _ => 0,
        }
    }

    fn first(i: &Item) -> Point {
        match i {
            Item::Path { commands, .. } => match commands[0] {
                PathCommand::MoveTo(p) => p,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_full_amount_changes_nothing() {
        let mut v = vec![fill(0.0), fill(5.0)];
        let w = v.clone();
        apply(&mut v, Look::Sheet, 1.0, false);
        assert_eq!(v, w);
    }

    #[test]
    fn a_sheet_fades_everything_and_slides_all_but_the_backdrop() {
        let mut v = vec![fill(0.0), fill(5.0)];
        apply(&mut v, Look::Sheet, 0.5, false);
        assert_eq!(alpha(&v[0]), 100);
        assert_eq!(alpha(&v[1]), 100);
        assert_eq!(first(&v[0]).y, 10.0);
        assert_eq!(first(&v[1]).y, 10.0 - SLIDE / 2.0);
        apply(&mut v, Look::Sheet, 0.0, false);
        assert_eq!(alpha(&v[1]), 0);
    }

    #[test]
    fn reduce_motion_dissolves_without_moving() {
        let mut v = vec![fill(0.0), fill(5.0)];
        let w = v.clone();
        apply(&mut v, Look::Sheet, 0.5, true);
        assert_eq!(first(&v[1]), first(&w[1]));
        assert_eq!(alpha(&v[1]), 100);
        assert_eq!(
            pose(
                Look::Pop {
                    about: Point { x: 0.0, y: 0.0 },
                    from: 0.9,
                    backdrop: false
                },
                0.2,
                true
            ),
            (0.0, 1.0)
        );
    }

    #[test]
    fn a_pop_grows_about_its_point() {
        let about = Point { x: 100.0, y: 10.0 };
        let look = Look::Pop {
            about,
            from: 0.9,
            backdrop: false,
        };
        let mut v = vec![fill(0.0)];
        apply(&mut v, look, 0.0, false);
        let p = first(&v[0]);
        assert!((p.x - 10.0).abs() < 1e-9, "{p:?}");
        assert!((p.y - 10.0).abs() < 1e-9);
        let (_, s) = pose(look, 0.5, false);
        assert!((s - 0.95).abs() < 1e-12);
    }

    #[test]
    fn clips_scale_with_the_items() {
        let mut v = vec![Item::PushClip(Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        })];
        let look = Look::Pop {
            about: Point { x: 0.0, y: 0.0 },
            from: 0.5,
            backdrop: false,
        };
        apply(&mut v, look, 0.0, false);
        let Item::PushClip(r) = v[0] else { panic!() };
        assert_eq!((r.width, r.height), (50.0, 25.0));
    }
}
