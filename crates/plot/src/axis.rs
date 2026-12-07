//! Axis geometry: data values to a position along the axis, with scales and breaks.

use crate::error::PlotError;
use ordinate_model::{Axis, Scale};

/// Width in points of the gap an axis break leaves.
pub const BREAK_GAP: f64 = 6.0;

/// The scale's transform. `None` when the value cannot be shown (not finite, or not positive
/// on a log axis, or zero on a reciprocal axis).
pub fn transform(scale: Scale, v: f64) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    match scale {
        Scale::Linear => Some(v),
        Scale::Log10 | Scale::Ln | Scale::Log2 => (v > 0.0).then(|| v.ln()),
        Scale::Reciprocal => (v != 0.0).then(|| 1.0 / v),
        Scale::Probability => None,
    }
}

/// One drawn piece of an axis: data `d0..d1` (in axis direction) at `a0..a1` points from the
/// axis start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub d0: f64,
    pub d1: f64,
    pub a0: f64,
    pub a1: f64,
}

impl Seg {
    /// Position along the axis; extrapolates outside `d0..d1`.
    pub fn along(&self, scale: Scale, v: f64) -> Option<f64> {
        let t0 = transform(scale, self.d0)?;
        let t1 = transform(scale, self.d1)?;
        let t = transform(scale, v)?;
        Some(self.a0 + (t - t0) / (t1 - t0) * (self.a1 - self.a0))
    }

    pub fn contains(&self, scale: Scale, v: f64) -> bool {
        let (Some(t0), Some(t1), Some(t)) = (
            transform(scale, self.d0),
            transform(scale, self.d1),
            transform(scale, v),
        ) else {
            return false;
        };
        let tol = (t1 - t0).abs() * 1e-9;
        t >= t0.min(t1) - tol && t <= t0.max(t1) + tol
    }

    /// Position of the end that holds the smaller data values.
    pub fn low_end_along(&self) -> f64 {
        if self.d0 < self.d1 { self.a0 } else { self.a1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AxisMap {
    pub scale: Scale,
    pub segs: Vec<Seg>,
    pub length: f64,
}

impl AxisMap {
    pub fn new(axis: &Axis, length: f64) -> Result<Self, PlotError> {
        let (from, to) = (axis.from, axis.to);
        if !from.is_finite() || !to.is_finite() {
            return Err(PlotError::InvalidRange { from, to });
        }
        if from == to {
            return Err(PlotError::EmptyRange { value: from });
        }
        let scale = axis.scale;
        if scale == Scale::Probability {
            return Err(PlotError::UnsupportedScale(scale));
        }
        match (transform(scale, from), transform(scale, to)) {
            (Some(a), Some(b)) if scale != Scale::Reciprocal || a * b > 0.0 => {}
            _ => return Err(PlotError::ScaleDomain { scale, from, to }),
        }
        let sign = if to > from { 1.0 } else { -1.0 };
        let mut breaks = axis.breaks.clone();
        breaks.sort_by(|a, b| a.position.total_cmp(&b.position));
        // (data start, data end, position fraction of the gap after it)
        let mut pieces: Vec<(f64, f64)> = Vec::new();
        let mut gaps: Vec<f64> = Vec::new();
        // The gap in points each break leaves: none for a zero-length break (from == to), whose
        // two segments touch and only change scale.
        let mut widths: Vec<f64> = Vec::new();
        let mut start = from;
        let mut last_pos = 0.0;
        for (i, b) in breaks.iter().enumerate() {
            let bad = PlotError::InvalidBreak { index: i };
            if !(b.from.is_finite() && b.to.is_finite() && b.position.is_finite()) {
                return Err(bad);
            }
            if b.position <= last_pos || b.position >= 1.0 {
                return Err(bad);
            }
            let (lo, hi) = (b.from.min(b.to), b.from.max(b.to));
            let (end, next) = if sign > 0.0 { (lo, hi) } else { (hi, lo) };
            let key = |v: f64| v * sign;
            let zero = b.from == b.to;
            let ordered = key(start) < key(end)
                && (key(end) < key(next) || zero && key(end) == key(next))
                && key(next) < key(to);
            if !ordered {
                return Err(bad);
            }
            pieces.push((start, end));
            gaps.push(b.position);
            widths.push(if zero { 0.0 } else { BREAK_GAP });
            start = next;
            last_pos = b.position;
        }
        pieces.push((start, to));
        let mut segs = Vec::new();
        for (i, (d0, d1)) in pieces.iter().enumerate() {
            let a0 = if i == 0 {
                0.0
            } else {
                gaps[i - 1] * length + widths[i - 1] / 2.0
            };
            let a1 = if i + 1 == pieces.len() {
                length
            } else {
                gaps[i] * length - widths[i] / 2.0
            };
            if a1 <= a0 {
                return Err(PlotError::InvalidBreak {
                    index: i.min(breaks.len().saturating_sub(1)),
                });
            }
            segs.push(Seg {
                d0: *d0,
                d1: *d1,
                a0,
                a1,
            });
        }
        Ok(AxisMap {
            scale,
            segs,
            length,
        })
    }

    /// Position along the axis of a value inside a drawn segment.
    pub fn locate(&self, v: f64) -> Option<f64> {
        let s = self.segs.iter().find(|s| s.contains(self.scale, v))?;
        s.along(self.scale, v)
    }

    /// Like [`locate`](Self::locate), but values in a gap or outside the range continue the
    /// nearest segment linearly. For text labels placed in axis coordinates.
    pub fn extrapolate(&self, v: f64) -> Option<f64> {
        let tv = transform(self.scale, v)?;
        let first = self.segs.first()?;
        let last = self.segs.last()?;
        let sign = (transform(self.scale, last.d1)? - transform(self.scale, first.d0)?).signum();
        for s in &self.segs {
            if tv * sign <= transform(self.scale, s.d1)? * sign {
                return s.along(self.scale, v);
            }
        }
        last.along(self.scale, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ordinate_model::AxisBreak;

    fn axis(from: f64, to: f64) -> Axis {
        Axis {
            from,
            to,
            ..Axis::default()
        }
    }

    #[test]
    fn linear_and_reversed() {
        let m = AxisMap::new(&axis(0.0, 10.0), 100.0).unwrap();
        assert_eq!(m.locate(2.5), Some(25.0));
        let m = AxisMap::new(&axis(10.0, 0.0), 100.0).unwrap();
        assert_eq!(m.locate(2.5), Some(75.0));
    }

    #[test]
    fn log_axis_skips_non_positive() {
        let a = Axis {
            scale: Scale::Log10,
            ..axis(1.0, 100.0)
        };
        let m = AxisMap::new(&a, 100.0).unwrap();
        assert!((m.locate(10.0).unwrap() - 50.0).abs() < 1e-9);
        assert_eq!(m.locate(0.0), None);
        assert_eq!(m.locate(-3.0), None);
        let bad = Axis {
            scale: Scale::Log10,
            ..axis(0.0, 100.0)
        };
        assert!(AxisMap::new(&bad, 100.0).is_err());
    }

    #[test]
    fn break_leaves_a_gap() {
        let a = Axis {
            breaks: vec![AxisBreak {
                from: 4.0,
                to: 96.0,
                position: 0.5,
                ..AxisBreak::default()
            }],
            ..axis(0.0, 100.0)
        };
        let m = AxisMap::new(&a, 100.0).unwrap();
        assert_eq!(m.segs.len(), 2);
        assert_eq!(m.locate(50.0), None);
        assert_eq!(m.locate(0.0), Some(0.0));
        assert_eq!(m.locate(4.0), Some(47.0));
        assert_eq!(m.locate(96.0), Some(53.0));
        assert_eq!(m.locate(100.0), Some(100.0));
    }

    #[test]
    fn break_position_is_a_fraction() {
        let a = Axis {
            breaks: vec![AxisBreak {
                from: 0.0,
                to: 25.0,
                position: 0.3,
                ..AxisBreak::default()
            }],
            ..axis(-30.0, 100.0)
        };
        let m = AxisMap::new(&a, 100.0).unwrap();
        assert_eq!(m.segs[0].a1, 27.0);
        assert_eq!(m.segs[1].a0, 33.0);
    }

    #[test]
    fn a_zero_length_break_splits_the_axis_without_a_gap() {
        let a = Axis {
            from: -100.0,
            to: 50.0,
            breaks: vec![AxisBreak {
                from: 0.0,
                to: 0.0,
                position: 0.5,
                ..AxisBreak::default()
            }],
            ..Axis::default()
        };
        let m = AxisMap::new(&a, 200.0).unwrap();
        assert_eq!(m.segs.len(), 2);
        assert_eq!((m.segs[0].a1, m.segs[1].a0), (100.0, 100.0));
        // each side has its own scale: 100 units over 100 pt, then 50 units over 100 pt
        assert_eq!(m.locate(-100.0), Some(0.0));
        assert_eq!(m.locate(50.0), Some(200.0));
        assert_eq!(m.locate(25.0), Some(150.0));
    }

    #[test]
    fn bad_breaks_are_errors() {
        let a = Axis {
            breaks: vec![AxisBreak {
                from: 40.0,
                to: 200.0,
                position: 0.5,
                ..AxisBreak::default()
            }],
            ..axis(0.0, 100.0)
        };
        assert_eq!(
            AxisMap::new(&a, 100.0),
            Err(PlotError::InvalidBreak { index: 0 })
        );
    }

    #[test]
    fn degenerate_ranges_are_errors() {
        assert!(AxisMap::new(&axis(1.0, 1.0), 100.0).is_err());
        assert!(AxisMap::new(&axis(f64::NAN, 1.0), 100.0).is_err());
    }
}
