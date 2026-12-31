//! The smooth line through every point that does not swing out at an outlier (Akima's method),
//! for Origin's line connections 7 and 10 ("Modified Bezier" and "Akima Spline").

use exodus_scene::{PathCommand, Point};

/// Akima's slope at every node: the mean of the two neighbouring secant slopes, each weighted
/// by how much the slopes on the other side differ. `secants` has one entry per segment; two
/// are extrapolated at each end.
fn slopes(secants: &[f64]) -> Vec<f64> {
    let Some((&first, &last)) = secants.first().zip(secants.last()) else {
        return Vec::new();
    };
    let second = secants.get(1).copied().unwrap_or(first);
    let but_last = secants.len().checked_sub(2).map_or(last, |i| secants[i]);
    let mut m = Vec::with_capacity(secants.len() + 4);
    m.push(3.0 * first - 2.0 * second);
    m.push(2.0 * first - second);
    m.extend_from_slice(secants);
    m.push(2.0 * last - but_last);
    m.push(3.0 * last - 2.0 * but_last);
    (0..=secants.len())
        .map(|i| {
            let [a, b, c, d] = [m[i], m[i + 1], m[i + 2], m[i + 3]];
            let (before, after) = ((d - c).abs(), (b - a).abs());
            if before + after > 0.0 {
                (before * b + after * c) / (before + after)
            } else {
                (b + c) / 2.0
            }
        })
        .collect()
}

/// The curve through `run` as cubic Beziers: y over x where x only rises or only falls, else
/// (a loop) x and y each over the point's number.
pub(super) fn path(cmds: &mut Vec<PathCommand>, run: &[Point]) {
    let Some(&first) = run.first() else { return };
    cmds.push(PathCommand::MoveTo(first));
    let steps: Vec<f64> = run.windows(2).map(|w| w[1].x - w[0].x).collect();
    let function = steps.iter().all(|h| *h > 1e-9) || steps.iter().all(|h| *h < -1e-9);
    let step = |i: usize| if function { steps[i] } else { 1.0 };
    let secant = |f: fn(&Point) -> f64| -> Vec<f64> {
        run.windows(2)
            .enumerate()
            .map(|(i, w)| (f(&w[1]) - f(&w[0])) / step(i))
            .collect()
    };
    let sy = slopes(&secant(|p| p.y));
    let sx = if function {
        vec![1.0; run.len()]
    } else {
        slopes(&secant(|p| p.x))
    };
    for (i, w) in run.windows(2).enumerate() {
        let h = step(i) / 3.0;
        let control = |p: Point, at: usize, h: f64| Point {
            x: p.x + h * sx[at],
            y: p.y + h * sy[at],
        };
        cmds.push(PathCommand::CubicTo(
            control(w[0], i, h),
            control(w[1], i + 1, -h),
            w[1],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_in_the_slope_gives_a_flat_top_and_no_swing() {
        // The shape of `19979908` "centre": three equal secants, a steep one, mirrored.
        let p = |x: f64, y: f64| Point { x, y };
        let run = [
            p(0.0, 0.0),
            p(1.0, 1.0),
            p(2.0, 2.0),
            p(3.0, 3.0),
            p(4.0, 9.0),
            p(5.0, 3.0),
            p(6.0, 2.0),
            p(7.0, 1.0),
            p(8.0, 0.0),
        ];
        let mut c = Vec::new();
        path(&mut c, &run);
        let PathCommand::CubicTo(a, b, end) = c[4] else {
            panic!("a cubic per segment");
        };
        // Left of the top the slope stays the left one, at the top it is level.
        assert_eq!((a.y - 3.0, end.y - b.y), ((a.x - 3.0) * 1.0, 0.0));
        // The straight run stays straight.
        let PathCommand::CubicTo(a, b, _) = c[2] else {
            panic!("a cubic per segment");
        };
        assert!((a.y - a.x).abs() < 1e-9 && (b.y - b.x).abs() < 1e-9);
    }
}
