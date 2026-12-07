//! Motion: how the display catches up with a change that has already happened.
//!
//! Input always acts on the target state at once: the model, the axis range, the pane tree are
//! the truth the moment an event is handled. Motion only decides what is drawn while the screen
//! follows. So nothing here owns state the app cannot lose: a [`Timeline`] holds only the
//! animations still running, and a key with none is drawn from the target itself. At rest the
//! drawn value is the target, bit for bit, because it is the target.
//!
//! Time is seconds on the display clock (`exodus_platform_mac::media_time`, which the frame
//! timestamps use too), never the wall clock. Everything here is a pure function of the times
//! it is given, so the same inputs give the same frames on every machine.
//!
//! Plan and durations: `docs/motion.md`.

use exodus_scene::{Color, Point, Rect};
use std::collections::BTreeMap;

/// Durations in seconds. Motion here explains a change and gets out of the way: 120 to 200 ms.
pub const FAST: f64 = 0.12;
pub const NORMAL: f64 = 0.16;
pub const SLOW: f64 = 0.2;
/// With Reduce Motion on, a fade still runs, as a linear dissolve of this length; a movement
/// does not run at all.
pub const REDUCED_FADE: f64 = 0.1;

/// How far a spring may still be from its target, as a fraction of where it started, when its
/// settle time is up. There it snaps to the target exactly: 1e-4 of a 1000 point move is a
/// tenth of a point.
pub const SETTLE_TOLERANCE: f64 = 1e-4;
/// The `x = omega * settle` at which a critically damped spring released from rest has
/// `(1 + x) e^-x = SETTLE_TOLERANCE` left.
const SETTLE_OMEGA_T: f64 = 11.7564;

/// The shape of a transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// A critically damped spring that is within [`SETTLE_TOLERANCE`] of its target after
    /// `settle` seconds and exactly on it from then on. Never overshoots when it starts from
    /// rest; a retarget keeps the velocity it had. For anything that moves.
    Spring { settle: f64 },
    /// Cubic ease-out over `duration` seconds: fast start, gentle arrival. A retarget blends
    /// from the current velocity (a cubic Hermite segment), so it never jerks.
    EaseOut { duration: f64 },
    /// Cubic ease-in over `duration` seconds: slow start, fast departure. For things that
    /// leave (a sheet closing); a retarget restarts at its own pace, like [`Curve::Linear`].
    EaseIn { duration: f64 },
    /// Constant speed over `duration` seconds. For fades only: a retarget restarts the speed.
    Linear { duration: f64 },
}

impl Curve {
    /// Seconds from start until the value is exactly the target.
    pub fn duration(self) -> f64 {
        let d = match self {
            Curve::Spring { settle } => settle,
            Curve::EaseOut { duration }
            | Curve::EaseIn { duration }
            | Curve::Linear { duration } => duration,
        };
        if d.is_finite() { d.max(0.0) } else { 0.0 }
    }
}

/// `1 - (1 - u)^3` for `u` clamped to 0..=1; exactly 0 at 0 and 1 at 1.
pub fn ease_out_cubic(u: f64) -> f64 {
    let v = 1.0 - u.clamp(0.0, 1.0);
    1.0 - v * v * v
}

/// `u^3` for `u` clamped to 0..=1; exactly 0 at 0 and 1 at 1.
pub fn ease_in_cubic(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * u
}

/// `u` clamped to 0..=1.
pub fn linear(u: f64) -> f64 {
    u.clamp(0.0, 1.0)
}

/// A critically damped spring of angular frequency `omega`, released at offset `e` from its
/// target with velocity `v` (per second): its offset and velocity `t` seconds later.
pub fn spring(omega: f64, e: f64, v: f64, t: f64) -> (f64, f64) {
    let decay = (-omega * t).exp();
    let b = v + omega * e;
    ((e + b * t) * decay, (v - omega * b * t) * decay)
}

/// The cubic Hermite segment from `x0` (slope `m0` per unit of `u`) to `x1` (slope 0): its value
/// and slope at `u` in 0..=1. With `m0 = 3 (x1 - x0)` it is exactly [`ease_out_cubic`].
pub fn hermite(x0: f64, m0: f64, x1: f64, u: f64) -> (f64, f64) {
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let d00 = 6.0 * u2 - 6.0 * u;
    let d10 = 3.0 * u2 - 4.0 * u + 1.0;
    let d01 = -6.0 * u2 + 6.0 * u;
    (
        h00 * x0 + h10 * m0 + h01 * x1,
        d00 * x0 + d10 * m0 + d01 * x1,
    )
}

/// A value in the space it is interpolated in: up to four numbers.
pub type Channels = [f64; 4];

/// A value that can be shown on its way from one state to another.
pub trait Animatable: Clone + PartialEq {
    /// A dissolve (opacity, colour) rather than a movement. With Reduce Motion on, a fade still
    /// runs as a short linear dissolve and a movement arrives at once.
    const FADE: bool = false;
    /// The value in the space it is interpolated in, or `None` when it cannot be (not finite,
    /// a log axis bound that is not positive): then a change of it is shown at once.
    fn channels(&self) -> Option<Channels>;
    /// The value at `c`; `like` is the target, for what the channels do not carry.
    fn from_channels(c: Channels, like: &Self) -> Self;
    /// Whether a transition from `self` to `other` means anything (a range on a log axis does
    /// not glide into one on a linear axis).
    fn compatible(&self, _other: &Self) -> bool {
        true
    }
}

fn finite(c: Channels) -> Option<Channels> {
    c.iter().all(|v| v.is_finite()).then_some(c)
}

impl Animatable for f64 {
    fn channels(&self) -> Option<Channels> {
        finite([*self, 0.0, 0.0, 0.0])
    }
    fn from_channels(c: Channels, _: &f64) -> f64 {
        c[0]
    }
}

impl Animatable for Point {
    fn channels(&self) -> Option<Channels> {
        finite([self.x, self.y, 0.0, 0.0])
    }
    fn from_channels(c: Channels, _: &Point) -> Point {
        Point { x: c[0], y: c[1] }
    }
}

impl Animatable for Rect {
    fn channels(&self) -> Option<Channels> {
        finite([self.x, self.y, self.width, self.height])
    }
    fn from_channels(c: Channels, _: &Rect) -> Rect {
        Rect {
            x: c[0],
            y: c[1],
            width: c[2].max(0.0),
            height: c[3].max(0.0),
        }
    }
}

/// How visible something is, 0 (gone) to 1 (fully there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opacity(pub f64);

impl Animatable for Opacity {
    const FADE: bool = true;
    fn channels(&self) -> Option<Channels> {
        finite([self.0, 0.0, 0.0, 0.0])
    }
    fn from_channels(c: Channels, _: &Opacity) -> Opacity {
        Opacity(c[0].clamp(0.0, 1.0))
    }
}

/// An sRGB channel byte as linear light, 0..=1.
pub fn srgb_to_linear(c: u8) -> f64 {
    let s = f64::from(c) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light, 0..=1, as the nearest sRGB channel byte.
pub fn linear_to_srgb(l: f64) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Colours blend in linear-light sRGB with premultiplied alpha. Linear light, because a blend
/// of light is what the eye sees mixing: red to green passes through a clear yellow-brown,
/// not the muddy dark band that blending the encoded bytes gives. Premultiplied, so a colour
/// fading in from transparent does not flash the hue the transparent end happened to carry.
/// A perceptual space (Oklab) would keep lightness steadier still; for 120 to 200 ms fades of
/// interface colours the difference does not show, and this needs no matrices.
impl Animatable for Color {
    const FADE: bool = true;
    fn channels(&self) -> Option<Channels> {
        let a = f64::from(self.a) / 255.0;
        Some([
            srgb_to_linear(self.r) * a,
            srgb_to_linear(self.g) * a,
            srgb_to_linear(self.b) * a,
            a,
        ])
    }
    fn from_channels(c: Channels, like: &Color) -> Color {
        let a = c[3].clamp(0.0, 1.0);
        let alpha = (a * 255.0).round() as u8;
        if alpha == 0 {
            return Color { a: 0, ..*like };
        }
        Color {
            r: linear_to_srgb(c[0] / a),
            g: linear_to_srgb(c[1] / a),
            b: linear_to_srgb(c[2] / a),
            a: alpha,
        }
    }
}

/// The space an axis range moves in: the axis's own scale, so every in-between range is one the
/// axis could show and its tick labels are real values, evenly spaced on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warp {
    Linear,
    /// Any logarithm: log10, ln and log2 are proportional, so they move the same way.
    Log,
    /// Origin's reciprocal scale (1/x).
    Reciprocal,
}

impl Warp {
    fn apply(self, v: f64) -> Option<f64> {
        let w = match self {
            Warp::Linear => v,
            Warp::Log if v > 0.0 => v.ln(),
            Warp::Reciprocal if v != 0.0 => 1.0 / v,
            _ => return None,
        };
        w.is_finite().then_some(w)
    }
    fn invert(self, w: f64) -> f64 {
        match self {
            Warp::Linear => w,
            Warp::Log => w.exp(),
            Warp::Reciprocal => 1.0 / w,
        }
    }
}

/// An axis range on screen: `from` at the start of the axis, `to` at its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisRange {
    pub from: f64,
    pub to: f64,
    pub warp: Warp,
}

impl Animatable for AxisRange {
    fn channels(&self) -> Option<Channels> {
        Some([
            self.warp.apply(self.from)?,
            self.warp.apply(self.to)?,
            0.0,
            0.0,
        ])
    }
    fn from_channels(c: Channels, like: &AxisRange) -> AxisRange {
        AxisRange {
            from: like.warp.invert(c[0]),
            to: like.warp.invert(c[1]),
            warp: like.warp,
        }
    }
    fn compatible(&self, other: &AxisRange) -> bool {
        // A reciprocal bound that changes sign would pass through infinity on the way.
        let same_side = |a: f64, b: f64| self.warp != Warp::Reciprocal || (a > 0.0) == (b > 0.0);
        self.warp == other.warp && same_side(self.from, other.from) && same_side(self.to, other.to)
    }
}

/// How to draw a plot kept as a bitmap at range `kept` so it shows range `shown`, along one
/// axis whose range runs from screen coordinate `p0` to `p1`: `(scale, offset)` with a kept
/// pixel at `q` drawn at `q * scale + offset`. Exact for linear and log axes, whose plots
/// stretch evenly; a reciprocal axis stretches unevenly, so the kept bitmap is only close.
/// `None` when either range is empty or not in the axis's scale.
pub fn replay_map(kept: &AxisRange, shown: &AxisRange, p0: f64, p1: f64) -> Option<(f64, f64)> {
    let k = kept.channels()?;
    let s = shown.channels()?;
    let (kspan, sspan) = (k[1] - k[0], s[1] - s[0]);
    if kspan == 0.0 || sspan == 0.0 || p1 == p0 {
        return None;
    }
    let scale = kspan / sspan;
    let offset = p0 + (k[0] - s[0]) / sspan * (p1 - p0) - scale * p0;
    (scale.is_finite() && offset.is_finite()).then_some((scale, offset))
}

/// One value on its way from where it was shown to its target.
#[derive(Clone, Debug, PartialEq)]
pub struct Anim<T> {
    /// The value shown at `start`, kept as given so the first frame shows it exactly.
    from: T,
    to: T,
    x0: Channels,
    /// Velocity at `start`, channels per second.
    v0: Channels,
    x1: Channels,
    start: f64,
    curve: Curve,
}

impl<T: Animatable> Anim<T> {
    /// Starts from rest at `from` toward `to` at time `now` (a later `now` delays the start;
    /// until then `from` is shown). `None` when the change cannot be animated and should be
    /// shown at once.
    pub fn new(from: T, to: T, now: f64, curve: Curve) -> Option<Anim<T>> {
        let x0 = from.channels()?;
        let x1 = to.channels()?;
        if !from.compatible(&to) {
            return None;
        }
        // An ease-out starts at three times the average speed: that is what makes it a cubic
        // ease-out. A spring starts from rest.
        let d = curve.duration();
        let v0 = match curve {
            Curve::EaseOut { .. } if d > 0.0 => std::array::from_fn(|i| 3.0 * (x1[i] - x0[i]) / d),
            _ => [0.0; 4],
        };
        Some(Anim {
            from,
            to,
            x0,
            v0,
            x1,
            start: now,
            curve,
        })
    }

    pub fn target(&self) -> &T {
        &self.to
    }

    /// When the value becomes the target exactly.
    pub fn end(&self) -> f64 {
        self.start + self.curve.duration()
    }

    /// Whether the value is the target at `now`.
    pub fn settled(&self, now: f64) -> bool {
        now >= self.end()
    }

    /// Channels and their velocity (per second) at `now`, strictly between start and end.
    fn state(&self, now: f64) -> (Channels, Channels) {
        let t = now - self.start;
        let d = self.curve.duration();
        let mut x = [0.0; 4];
        let mut v = [0.0; 4];
        for i in 0..4 {
            let (xi, vi) = match self.curve {
                Curve::Spring { .. } => {
                    let omega = SETTLE_OMEGA_T / d;
                    let (e, v) = spring(omega, self.x0[i] - self.x1[i], self.v0[i], t);
                    (self.x1[i] + e, v)
                }
                Curve::EaseOut { .. } => {
                    let (x, dx) = hermite(self.x0[i], self.v0[i] * d, self.x1[i], t / d);
                    (x, dx / d)
                }
                Curve::EaseIn { .. } => {
                    let span = self.x1[i] - self.x0[i];
                    let u = (t / d).clamp(0.0, 1.0);
                    (self.x0[i] + span * ease_in_cubic(u), 3.0 * span * u * u / d)
                }
                Curve::Linear { .. } => {
                    let span = self.x1[i] - self.x0[i];
                    (self.x0[i] + span * linear(t / d), span / d)
                }
            };
            x[i] = xi;
            v[i] = vi;
        }
        (x, v)
    }

    /// The value to draw at `now`: `from` until the start, the target from the end on.
    pub fn value(&self, now: f64) -> T {
        if self.settled(now) {
            self.to.clone()
        } else if now <= self.start {
            self.from.clone()
        } else {
            T::from_channels(self.state(now).0, &self.to)
        }
    }

    /// Velocity at `now` in channels per second; zero before the start and after the end.
    pub fn velocity(&self, now: f64) -> Channels {
        if self.settled(now) || now < self.start {
            [0.0; 4]
        } else {
            self.state(now).1
        }
    }

    /// Heads for `to` from wherever the value is at `now`, keeping its velocity (a linear
    /// curve restarts at its own speed). Returns false when the change cannot be animated; the
    /// caller then shows `to` at once.
    pub fn retarget(&mut self, now: f64, to: T, curve: Curve) -> bool {
        let from = self.value(now);
        let v = self.velocity(now);
        let (Some(x0), Some(x1)) = (from.channels(), to.channels()) else {
            return false;
        };
        if !from.compatible(&to) {
            return false;
        }
        *self = Anim {
            from,
            to,
            x0,
            v0: v,
            x1,
            start: now,
            curve,
        };
        true
    }
}

/// The animations of one kind of thing (pane rectangles, axis ranges, highlight opacities), by
/// key. The app polls it once per display frame with [`Timeline::tick`]; a key without a
/// running animation is drawn from its target.
#[derive(Clone, Debug)]
pub struct Timeline<K, T> {
    tracks: BTreeMap<K, Anim<T>>,
    now: f64,
    reduce: bool,
}

impl<K: Ord + Clone, T: Animatable> Default for Timeline<K, T> {
    fn default() -> Self {
        Timeline {
            tracks: BTreeMap::new(),
            now: f64::NEG_INFINITY,
            reduce: false,
        }
    }
}

impl<K: Ord + Clone, T: Animatable> Timeline<K, T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// The system's Reduce Motion setting. While on, movements arrive at once and fades are a
    /// [`REDUCED_FADE`] linear dissolve; turning it on finishes every movement running now.
    pub fn set_reduce_motion(&mut self, on: bool) {
        self.reduce = on;
        if on && !T::FADE {
            self.tracks.clear();
        }
    }

    pub fn reduce_motion(&self) -> bool {
        self.reduce
    }

    /// The display of `key` heads for `target`, starting at `now`. `shown` is what is on screen
    /// when no animation runs for the key (the value before the change); a running animation
    /// continues from where it is instead. A target the key already heads for changes nothing.
    /// A `now` later than the present delays the start (a highlight that holds, then fades).
    pub fn go(&mut self, key: K, shown: T, target: T, now: f64, curve: Curve) {
        let now = now.max(self.now);
        let curve = match (self.reduce, T::FADE) {
            (false, _) => curve,
            (true, true) => Curve::Linear {
                duration: REDUCED_FADE,
            },
            (true, false) => Curve::Linear { duration: 0.0 },
        };
        if curve.duration() <= 0.0 {
            self.tracks.remove(&key);
            return;
        }
        if let Some(anim) = self.tracks.get_mut(&key) {
            if *anim.target() == target {
                return;
            }
            if !anim.retarget(now, target, curve) {
                self.tracks.remove(&key);
            }
            return;
        }
        if shown == target {
            return;
        }
        if let Some(anim) = Anim::new(shown, target, now, curve) {
            self.tracks.insert(key, anim);
        }
    }

    /// Shows `key` at its target from now on.
    pub fn finish(&mut self, key: &K) {
        self.tracks.remove(key);
    }

    pub fn finish_all(&mut self) {
        self.tracks.clear();
    }

    /// Advances to the frame shown at `now`, drops what has arrived, and says whether another
    /// frame is needed.
    pub fn tick(&mut self, now: f64) -> bool {
        self.now = self.now.max(now);
        let at = self.now;
        self.tracks.retain(|_, a| !a.settled(at));
        !self.tracks.is_empty()
    }

    /// What to draw for `key` at the last tick (or `go`), or `None` when it is at rest and the
    /// target itself is drawn.
    pub fn shown(&self, key: &K) -> Option<T> {
        self.tracks.get(key).map(|a| a.value(self.now))
    }

    /// What to draw for `key`: its running value, or `target` when it is at rest.
    pub fn shown_or(&self, key: &K, target: T) -> T {
        self.shown(key).unwrap_or(target)
    }

    /// Whether anything still runs or waits to start.
    pub fn is_idle(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Whether anything visibly changes at the last tick: false while every animation still
    /// waits for its delayed start, so a frame need not be redrawn.
    pub fn moving(&self) -> bool {
        self.tracks.values().any(|a| a.start < self.now)
    }

    /// The keys with a running animation.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.tracks.keys()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn settle_constant_meets_the_tolerance_tightly() {
        let left = |x: f64| (1.0 + x) * (-x).exp();
        assert!(left(SETTLE_OMEGA_T) <= SETTLE_TOLERANCE);
        assert!(left(SETTLE_OMEGA_T - 0.01) > SETTLE_TOLERANCE);
    }

    #[test]
    fn eased_curves_are_monotone_with_exact_ends() {
        for f in [ease_out_cubic, linear] {
            assert_eq!(f(0.0), 0.0);
            assert_eq!(f(1.0), 1.0);
            assert_eq!(f(-1.0), 0.0);
            assert_eq!(f(2.0), 1.0);
            let mut last = 0.0;
            for i in 1..=1000 {
                let y = f(f64::from(i) / 1000.0);
                assert!(y >= last);
                last = y;
            }
        }
    }

    #[test]
    fn hermite_with_triple_slope_is_the_cubic_ease_out() {
        for i in 0..=100 {
            let u = f64::from(i) / 100.0;
            let (x, _) = hermite(0.0, 3.0, 1.0, u);
            assert!(close(x, ease_out_cubic(u), 1e-15));
        }
    }

    #[test]
    fn spring_from_rest_is_monotone_and_settles_at_its_time() {
        let settle = NORMAL;
        let a = Anim::new(0.0, 100.0, 5.0, Curve::Spring { settle }).expect("anim");
        let mut last = 0.0;
        for i in 1..1000 {
            let v = a.value(5.0 + settle * f64::from(i) / 1000.0);
            assert!(v >= last && v <= 100.0, "{v} after {last}");
            last = v;
        }
        // Just before the settle time it is within the tolerance; at it, exactly there.
        let near = a.value(5.0 + settle - 1e-9);
        assert!(100.0 - near <= 100.0 * SETTLE_TOLERANCE);
        assert_eq!(a.value(5.0 + settle).to_bits(), 100.0_f64.to_bits());
        assert!(a.settled(5.0 + settle));
        assert!(!a.settled(5.0 + settle - 1e-9));
    }

    #[test]
    fn ends_are_bit_equal() {
        let from = 0.1 + 0.2;
        let to = 1.0 / 3.0;
        for curve in [
            Curve::Spring { settle: SLOW },
            Curve::EaseOut { duration: FAST },
            Curve::Linear { duration: FAST },
        ] {
            let a = Anim::new(from, to, 1.0, curve).expect("anim");
            assert_eq!(a.value(1.0).to_bits(), from.to_bits());
            assert_eq!(a.value(0.5).to_bits(), from.to_bits());
            assert_eq!(a.value(1.0 + curve.duration()).to_bits(), to.to_bits());
            assert_eq!(a.value(99.0).to_bits(), to.to_bits());
        }
    }

    /// Value and velocity just before and just after a retarget at `t`.
    fn retarget_continuity(curve: Curve) {
        let mut a = Anim::new(0.0, 100.0, 0.0, curve).expect("anim");
        let t = curve.duration() * 0.3;
        let before = a.value(t);
        let v_before = a.velocity(t)[0];
        assert!(v_before > 0.0);
        assert!(a.retarget(t, -50.0, curve));
        assert_eq!(a.value(t), before);
        // Velocity right after equals velocity right before, measured by finite differences.
        let h = 1e-7;
        let after = (a.value(t + h) - a.value(t)) / h;
        assert!(
            close(after, v_before, v_before.abs() * 1e-3),
            "{after} vs {v_before}"
        );
        assert!(close(a.velocity(t)[0], v_before, 1e-9));
        assert_eq!(a.value(t + curve.duration()), -50.0);
    }

    #[test]
    fn retargeting_a_spring_keeps_value_and_velocity() {
        retarget_continuity(Curve::Spring { settle: NORMAL });
    }

    #[test]
    fn retargeting_an_ease_out_keeps_value_and_velocity() {
        retarget_continuity(Curve::EaseOut { duration: NORMAL });
    }

    #[test]
    fn a_log_range_moves_in_log_and_stays_real() {
        let from = AxisRange {
            from: 1.0,
            to: 1000.0,
            warp: Warp::Log,
        };
        let to = AxisRange {
            from: 10.0,
            to: 1e5,
            warp: Warp::Log,
        };
        let curve = Curve::EaseOut { duration: NORMAL };
        let a = Anim::new(from, to, 0.0, curve).expect("anim");
        for i in 1..100 {
            let t = NORMAL * f64::from(i) / 100.0;
            let r = a.value(t);
            let p = ease_out_cubic(t / NORMAL);
            // In log, the lower bound goes 10^0 to 10^1 and the upper 10^3 to 10^5.
            assert!(close(r.from.log10(), p, 1e-12), "{r:?}");
            assert!(close(r.to.log10(), 3.0 + 2.0 * p, 1e-12), "{r:?}");
            assert!(r.from > 0.0 && r.from.is_finite() && r.to.is_finite());
        }
        assert_eq!(a.value(NORMAL), to);
        // Linear ranges move in value: half way in progress is half way in value.
        let lin = Anim::new(
            AxisRange {
                from: 0.0,
                to: 10.0,
                warp: Warp::Linear,
            },
            AxisRange {
                from: 10.0,
                to: 30.0,
                warp: Warp::Linear,
            },
            0.0,
            Curve::Linear { duration: 1.0 },
        )
        .expect("anim");
        let r = lin.value(0.5);
        assert!(close(r.from, 5.0, 1e-12) && close(r.to, 20.0, 1e-12));
    }

    #[test]
    fn ranges_that_cannot_glide_are_refused() {
        let log = |from, to| AxisRange {
            from,
            to,
            warp: Warp::Log,
        };
        assert!(
            Anim::new(
                log(0.0, 10.0),
                log(1.0, 10.0),
                0.0,
                Curve::Linear { duration: 1.0 }
            )
            .is_none()
        );
        let lin = AxisRange {
            from: 1.0,
            to: 10.0,
            warp: Warp::Linear,
        };
        assert!(Anim::new(lin, log(1.0, 10.0), 0.0, Curve::Linear { duration: 1.0 }).is_none());
        let rec = |from, to| AxisRange {
            from,
            to,
            warp: Warp::Reciprocal,
        };
        assert!(
            Anim::new(
                rec(-1.0, 2.0),
                rec(1.0, 2.0),
                0.0,
                Curve::Linear { duration: 1.0 }
            )
            .is_none()
        );
        // The timeline shows such a change at once.
        let mut tl: Timeline<u8, AxisRange> = Timeline::new();
        tl.go(
            1,
            lin,
            log(1.0, 10.0),
            0.0,
            Curve::EaseOut { duration: 1.0 },
        );
        assert!(tl.is_idle());
    }

    #[test]
    fn replay_map_lines_up_with_the_axis() {
        let r = |from, to| AxisRange {
            from,
            to,
            warp: Warp::Linear,
        };
        let (s, d) = replay_map(&r(0.0, 10.0), &r(0.0, 10.0), 100.0, 300.0).expect("map");
        assert!(close(s, 1.0, 1e-12) && close(d, 0.0, 1e-12));
        // Kept at 0..10 over 100..300 points; shown 0..5: the value 5 (kept at 200) is at 300.
        let (s, d) = replay_map(&r(0.0, 10.0), &r(0.0, 5.0), 100.0, 300.0).expect("map");
        assert!(close(200.0 * s + d, 300.0, 1e-9));
        assert!(close(100.0 * s + d, 100.0, 1e-9));
        // Log: kept 1..100, shown 10..1000; the value 10 (kept at the middle, 200) is at 100.
        let l = |from, to| AxisRange {
            from,
            to,
            warp: Warp::Log,
        };
        let (s, d) = replay_map(&l(1.0, 100.0), &l(10.0, 1000.0), 100.0, 300.0).expect("map");
        assert!(close(200.0 * s + d, 100.0, 1e-9));
        assert!(replay_map(&r(1.0, 1.0), &r(0.0, 1.0), 0.0, 1.0).is_none());
    }

    #[test]
    fn colour_ends_are_exact_and_the_middle_is_linear_light() {
        let black = Color::BLACK;
        let white = Color::WHITE;
        let curve = Curve::Linear { duration: 1.0 };
        let a = Anim::new(black, white, 0.0, curve).expect("anim");
        assert_eq!(a.value(0.0), black);
        assert_eq!(a.value(1.0), white);
        // Half way in linear light is sRGB 188, not 128.
        assert_eq!(
            a.value(0.5),
            Color {
                r: 188,
                g: 188,
                b: 188,
                a: 255
            }
        );
        // Every byte survives the round trip through linear light.
        for c in 0..=255u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(c)), c);
        }
        // Fading in from transparent red to blue never shows red.
        let clear_red = Color {
            r: 255,
            g: 0,
            b: 0,
            a: 0,
        };
        let blue = Color {
            r: 0,
            g: 0,
            b: 255,
            a: 255,
        };
        let f = Anim::new(clear_red, blue, 0.0, curve).expect("anim");
        for i in 1..100 {
            let c = f.value(f64::from(i) / 100.0);
            assert!(c.a == 0 || c.r == 0, "{c:?}");
        }
    }

    #[test]
    fn reduce_motion_skips_movement_and_shortens_fades() {
        let r0 = Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        };
        let r1 = Rect { x: 50.0, ..r0 };
        let mut panes: Timeline<u32, Rect> = Timeline::new();
        panes.set_reduce_motion(true);
        panes.go(1, r0, r1, 0.0, Curve::Spring { settle: SLOW });
        assert!(panes.is_idle());
        assert_eq!(panes.shown_or(&1, r1), r1);

        let mut fades: Timeline<u32, Opacity> = Timeline::new();
        fades.set_reduce_motion(true);
        fades.go(
            1,
            Opacity(0.0),
            Opacity(1.0),
            0.0,
            Curve::EaseOut { duration: SLOW },
        );
        assert!(fades.tick(0.05));
        assert_eq!(fades.shown(&1), Some(Opacity(0.5)));
        assert!(!fades.tick(REDUCED_FADE));

        // Turning it on mid-way finishes every movement at once.
        let mut moving: Timeline<u32, Rect> = Timeline::new();
        moving.go(1, r0, r1, 0.0, Curve::Spring { settle: SLOW });
        assert!(moving.tick(0.05));
        moving.set_reduce_motion(true);
        assert!(moving.is_idle());
    }

    #[test]
    fn a_timeline_runs_then_rests_on_the_target() {
        let mut tl: Timeline<u32, f64> = Timeline::new();
        let target = 0.1 + 0.2;
        tl.go(7, 0.0, target, 10.0, Curve::Spring { settle: NORMAL });
        assert!(tl.tick(10.0));
        assert_eq!(tl.shown(&7), Some(0.0));
        let mut frames = 0;
        let mut t = 10.0;
        while tl.tick(t) {
            frames += 1;
            t += 1.0 / 120.0;
            assert!(frames < 100, "never settled");
        }
        // 160 ms at 120 Hz.
        assert_eq!(frames, 20);
        assert_eq!(tl.shown(&7), None);
        assert_eq!(tl.shown_or(&7, target).to_bits(), target.to_bits());
        assert!(!tl.tick(t + 1.0));
    }

    #[test]
    fn heading_for_the_same_target_does_not_restart() {
        let mut tl: Timeline<u32, f64> = Timeline::new();
        let curve = Curve::EaseOut { duration: NORMAL };
        tl.go(1, 0.0, 10.0, 0.0, curve);
        tl.tick(0.1);
        tl.go(1, 0.0, 10.0, 0.1, curve);
        assert!(!tl.tick(NORMAL));
    }

    #[test]
    fn retargeting_through_the_timeline_starts_where_the_display_is() {
        let mut tl: Timeline<u32, f64> = Timeline::new();
        let curve = Curve::Spring { settle: NORMAL };
        tl.go(1, 0.0, 100.0, 0.0, curve);
        tl.tick(0.04);
        let here = tl.shown(&1).expect("running");
        // The passed `shown` is ignored while an animation runs.
        tl.go(1, 999.0, 0.0, 0.04, curve);
        assert_eq!(tl.shown(&1), Some(here));
        // An event stamped before the last frame does not move time backwards.
        tl.go(1, 999.0, 50.0, 0.03, curve);
        assert_eq!(tl.shown(&1), Some(here));
    }

    #[test]
    fn a_delayed_start_holds_and_reports_no_movement() {
        let mut tl: Timeline<u32, Opacity> = Timeline::new();
        tl.tick(0.0);
        tl.go(
            1,
            Opacity(1.0),
            Opacity(0.0),
            0.3,
            Curve::EaseOut { duration: SLOW },
        );
        assert!(tl.tick(0.1));
        assert!(!tl.moving());
        assert_eq!(tl.shown(&1), Some(Opacity(1.0)));
        assert!(tl.tick(0.4));
        assert!(tl.moving());
        assert!(!tl.tick(0.5));
    }
}
