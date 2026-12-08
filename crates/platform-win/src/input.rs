//! Pointer input, the pure part: DPI scaling, the wheel, and click counting.

use exodus_scene::Point;

/// Windows' reference density: 96 DPI is a scale of 1.
pub const BASE_DPI: f64 = 96.0;

/// Pixels per point (a point is a device independent pixel of 1/96 inch here).
pub fn scale_for(dpi: u32) -> f64 {
    if dpi == 0 {
        1.0
    } else {
        f64::from(dpi) / BASE_DPI
    }
}

/// A length in device pixels as points.
pub fn to_points(px: f64, dpi: u32) -> f64 {
    px / scale_for(dpi)
}

/// A length in points as whole device pixels, rounded up so nothing is cut off.
pub fn to_pixels(points: f64, dpi: u32) -> i32 {
    (points * scale_for(dpi)).ceil() as i32
}

/// One notch of a mouse wheel.
pub const WHEEL_DELTA: i32 = 120;

/// Points a precision touchpad moves for one notch's worth of delta.
const PRECISE_POINTS_PER_NOTCH: f64 = 48.0;

/// What a wheel message with `delta` (the signed high word of wParam) is for the application:
/// the distance and whether it is `precise`.
///
/// A wheel reports multiples of [`WHEEL_DELTA`]: that is lines, `lines_per_notch` for each
/// notch (the system's setting, 3 by default). A precision touchpad reports every smaller
/// delta it has: those are points.
pub fn wheel(delta: i32, lines_per_notch: u32) -> (f64, bool) {
    let notches = f64::from(delta) / f64::from(WHEEL_DELTA);
    if delta % WHEEL_DELTA == 0 {
        (notches * f64::from(lines_per_notch), false)
    } else {
        (notches * PRECISE_POINTS_PER_NOTCH, true)
    }
}

/// The relative zoom a Control-wheel notch makes (the pinch of a precision touchpad arrives as
/// Control and the wheel): 0.1 is +10 %.
pub fn zoom_of_wheel(delta: i32) -> f64 {
    0.1 * f64::from(delta) / f64::from(WHEEL_DELTA)
}

/// Counts clicks: a press close in time and place to the one before is the next click of a
/// sequence (a double click is 2).
#[derive(Clone, Copy, Debug, Default)]
pub struct ClickCounter {
    last: Option<(u32, Point, u32)>,
}

impl ClickCounter {
    /// A press at `pos` (client pixels) at `time_ms` (any monotonic millisecond clock).
    /// `max_ms` and `max_px` are the system's double click time and half-size of its box.
    pub fn press(&mut self, time_ms: u32, pos: Point, max_ms: u32, max_px: f64) -> u32 {
        let n = match self.last {
            Some((t, p, n))
                if time_ms.wrapping_sub(t) <= max_ms
                    && (pos.x - p.x).abs() <= max_px
                    && (pos.y - p.y).abs() <= max_px =>
            {
                n + 1
            }
            _ => 1,
        };
        self.last = Some((time_ms, pos, n));
        n
    }

    /// Forgets the sequence (another button, or the pointer left).
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_scales_between_pixels_and_points() {
        assert_eq!(scale_for(96), 1.0);
        assert_eq!(scale_for(144), 1.5);
        assert_eq!(scale_for(192), 2.0);
        assert_eq!(scale_for(0), 1.0);
        assert_eq!(to_points(300.0, 144), 200.0);
        assert_eq!(to_pixels(200.0, 144), 300);
        // Rounds up: a 100.2 point page needs 101 pixels at 100 %.
        assert_eq!(to_pixels(100.2, 96), 101);
        assert_eq!(to_pixels(100.0, 120), 125);
    }

    #[test]
    fn a_wheel_notch_is_lines_and_a_touchpad_is_points() {
        assert_eq!(wheel(120, 3), (3.0, false));
        assert_eq!(wheel(-240, 3), (-6.0, false));
        assert_eq!(wheel(120, 1), (1.0, false));
        let (d, precise) = wheel(12, 3);
        assert!(precise);
        assert!((d - 4.8).abs() < 1e-9);
        let (d, precise) = wheel(-30, 3);
        assert!(precise && d < 0.0);
    }

    #[test]
    fn control_wheel_zooms_ten_percent_a_notch() {
        assert!((zoom_of_wheel(120) - 0.1).abs() < 1e-12);
        assert!((zoom_of_wheel(-120) + 0.1).abs() < 1e-12);
    }

    #[test]
    fn clicks_count_up_close_in_time_and_place() {
        let mut c = ClickCounter::default();
        let p = Point { x: 10.0, y: 10.0 };
        assert_eq!(c.press(1000, p, 500, 2.0), 1);
        assert_eq!(c.press(1300, Point { x: 11.0, y: 9.0 }, 500, 2.0), 2);
        assert_eq!(c.press(1500, p, 500, 2.0), 3);
        // Too slow, or too far, starts again.
        assert_eq!(c.press(2100, p, 500, 2.0), 1);
        assert_eq!(c.press(2200, Point { x: 40.0, y: 10.0 }, 500, 2.0), 1);
        c.reset();
        assert_eq!(c.press(2250, Point { x: 40.0, y: 10.0 }, 500, 2.0), 1);
    }

    #[test]
    fn click_time_survives_the_clock_wrapping() {
        let mut c = ClickCounter::default();
        let p = Point { x: 0.0, y: 0.0 };
        assert_eq!(c.press(u32::MAX - 100, p, 500, 2.0), 1);
        assert_eq!(c.press(100, p, 500, 2.0), 2);
    }
}
