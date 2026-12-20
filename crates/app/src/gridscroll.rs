//! Scrolling the grid of panes of a folder taller than the work area (`docs/folders.md`,
//! "Scrolling a folder of many windows"): which scroll gesture moves the grid and which moves
//! a pane's content, and the grid's scroll bar.
//!
//! A gesture picks its target at its first moving event and keeps it to its end, the glide
//! after the fingers included, as browsers and nested macOS scroll views do. Content that
//! reaches its edge stops there; the next gesture that pushes further at that edge moves the
//! grid. Pure: the viewer asks, `view.rs` acts.

use crate::platform::{Modifiers, ScrollPhase};
use crate::split::PaneId;
use crate::view::GridKey;
use exodus_scene::Rect;

/// Without phases (a wheel), a pause this long in seconds ends a gesture.
pub const GAP: f64 = 0.3;
/// Width of the strip at the work area's right edge that takes presses on the grid's bar.
pub const BAR_HIT: f64 = 16.0;
/// Width of the bar's thumb as drawn.
pub const THUMB_W: f64 = 8.0;
/// The shortest thumb, so it can always be grabbed.
const THUMB_MIN: f64 = 32.0;
/// Of a page (Option-Page Down, a click in the track), this much stays in view.
const PAGE_OVERLAP: f64 = 40.0;
pub const KEY_PAGE_UP: u16 = 116;
pub const KEY_PAGE_DOWN: u16 = 121;

/// What one scroll gesture moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The grid of panes (the workspace).
    Grid,
    /// The page of a graph the user zoomed into, or any graph when the grid fits.
    Pan,
    /// Cmd over a graph: zooms around the pointer.
    Zoom,
    /// A worksheet grid's rows and columns.
    Sheet(GridKey),
    /// A note's text or a fit report.
    Note(PaneId),
    Tree,
    Inspector,
    Dock,
    Warnings,
    /// A glide whose gesture moved nothing, or a scroll outside every area.
    Nothing,
}

/// The gesture under way and what it moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gesture {
    target: Option<Target>,
    last: Option<f64>,
    mods: Modifiers,
}

impl Gesture {
    /// Takes note of a scroll event at `now` (seconds) and returns the target of the gesture
    /// it belongs to, or `None` when a new gesture has yet to choose one ([`Gesture::latch`]).
    /// A glide never starts a gesture: one that finds none moves nothing.
    pub fn next(&mut self, phase: ScrollPhase, mods: Modifiers, now: f64) -> Option<Target> {
        let fresh = match phase {
            ScrollPhase::Begin => true,
            ScrollPhase::Fingers | ScrollPhase::Momentum => false,
            ScrollPhase::None => {
                self.last.is_none_or(|t| !(now - t <= GAP && now >= t)) || mods != self.mods
            }
        };
        self.last = Some(now);
        self.mods = mods;
        if fresh {
            self.target = None;
        }
        if phase == ScrollPhase::Momentum && self.target.is_none() {
            return Some(Target::Nothing);
        }
        self.target
    }

    /// The target the gesture keeps to its end.
    pub fn latch(&mut self, t: Target) {
        self.target = Some(t);
    }
}

/// Whether content scrolled to `at` of `max` moves with a delta `d` (positive: the content
/// moves down or right, so the offset gets smaller).
pub fn can_move(at: f64, max: f64, d: f64) -> bool {
    if d > 0.0 {
        at > 0.5
    } else if d < 0.0 {
        at < max - 0.5
    } else {
        false
    }
}

/// [`can_move`] along the axis the delta mostly goes: `at` and `max` are (x, y).
pub fn can_move_2d(at: (f64, f64), max: (f64, f64), dx: f64, dy: f64) -> bool {
    if dy.abs() >= dx.abs() {
        can_move(at.1, max.1, dy)
    } else {
        can_move(at.0, max.0, dx)
    }
}

/// The grid's scroll bar in the work area `area`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// Where presses go: the strip along the right edge.
    pub track: Rect,
    /// The part that stands for what is on show.
    pub thumb: Rect,
}

/// The bar for a grid scrolled to `scroll` of `max`; none when the grid fits.
pub fn bar(area: Rect, scroll: f64, max: f64) -> Option<Bar> {
    if max <= 0.0 || area.height <= 12.0 {
        return None;
    }
    let track = Rect {
        x: area.x + area.width - BAR_HIT,
        y: area.y + 3.0,
        width: BAR_HIT,
        height: area.height - 6.0,
    };
    let len = (track.height * area.height / (area.height + max))
        .max(THUMB_MIN)
        .min(track.height);
    let at = scroll.clamp(0.0, max) / max * (track.height - len);
    let thumb = Rect {
        x: area.x + area.width - 4.0 - THUMB_W,
        y: track.y + at,
        width: THUMB_W,
        height: len,
    };
    Some(Bar { track, thumb })
}

/// The scroll that puts the thumb's top at `top` (a drag of the thumb).
pub fn scroll_for(b: &Bar, top: f64, max: f64) -> f64 {
    let room = b.track.height - b.thumb.height;
    if room <= 0.0 {
        return 0.0;
    }
    ((top - b.track.y) / room).clamp(0.0, 1.0) * max
}

/// How far one page moves the grid in `area`.
pub fn page(area: Rect) -> f64 {
    (area.height - PAGE_OVERLAP).max(area.height / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 240.0,
        y: 40.0,
        width: 900.0,
        height: 834.0,
    };

    fn none() -> Modifiers {
        Modifiers::default()
    }

    #[test]
    fn a_gesture_keeps_its_target_through_the_glide() {
        let mut g = Gesture::default();
        assert_eq!(g.next(ScrollPhase::Begin, none(), 0.0), None);
        g.latch(Target::Grid);
        assert_eq!(
            g.next(ScrollPhase::Fingers, none(), 0.01),
            Some(Target::Grid)
        );
        assert_eq!(
            g.next(ScrollPhase::Momentum, none(), 0.5),
            Some(Target::Grid)
        );
        // The next swipe chooses again, however soon it comes.
        assert_eq!(g.next(ScrollPhase::Begin, none(), 0.51), None);
    }

    #[test]
    fn a_glide_without_a_gesture_moves_nothing() {
        let mut g = Gesture::default();
        assert_eq!(
            g.next(ScrollPhase::Momentum, none(), 0.0),
            Some(Target::Nothing)
        );
    }

    #[test]
    fn a_wheel_gesture_ends_at_a_pause_or_a_modifier_change() {
        let mut g = Gesture::default();
        assert_eq!(g.next(ScrollPhase::None, none(), 0.0), None);
        g.latch(Target::Sheet(GridKey {
            pane: 1,
            book: 2,
            linked: false,
        }));
        assert!(g.next(ScrollPhase::None, none(), 0.2).is_some());
        assert!(g.next(ScrollPhase::None, none(), 0.45).is_some());
        assert_eq!(g.next(ScrollPhase::None, none(), 0.8), None, "a pause");
        g.latch(Target::Grid);
        let alt = Modifiers {
            alt: true,
            ..none()
        };
        assert_eq!(g.next(ScrollPhase::None, alt, 0.81), None, "Option pressed");
    }

    #[test]
    fn content_moves_until_its_edge() {
        assert!(can_move(10.0, 100.0, 5.0));
        assert!(!can_move(0.0, 100.0, 5.0), "at the top, pulling down");
        assert!(can_move(0.0, 100.0, -5.0));
        assert!(!can_move(100.0, 100.0, -5.0), "at the bottom, pushing up");
        assert!(!can_move(0.0, 0.0, -5.0), "content that fits");
        assert!(can_move_2d((0.0, 100.0), (50.0, 100.0), -20.0, 1.0));
        assert!(!can_move_2d((0.0, 100.0), (50.0, 100.0), -1.0, -20.0));
    }

    #[test]
    fn the_bar_shows_the_share_on_show_and_follows_a_drag() {
        assert_eq!(bar(AREA, 0.0, 0.0), None);
        let max = AREA.height * 3.0;
        let b = bar(AREA, 0.0, max).unwrap();
        assert_eq!(b.thumb.y, b.track.y);
        assert!((b.thumb.height - b.track.height / 4.0).abs() < 1e-9);
        assert!(b.track.x + b.track.width <= AREA.x + AREA.width);
        let end = bar(AREA, max, max).unwrap();
        assert!((end.thumb.y + end.thumb.height - (b.track.y + b.track.height)).abs() < 1e-9);
        assert_eq!(scroll_for(&b, b.track.y - 50.0, max), 0.0);
        assert_eq!(scroll_for(&b, end.thumb.y, max), max);
        assert!(page(AREA) > AREA.height / 2.0 && page(AREA) < AREA.height);
    }
}
