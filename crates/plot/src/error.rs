use ordinate_model::{ColumnRef, Scale};
use std::fmt;

/// Why a graph could not be laid out. Layout never substitutes a plausible default.
#[derive(Clone, Debug, PartialEq)]
pub enum PlotError {
    /// A plot points at a column the data source cannot resolve to numbers.
    UnknownColumn(ColumnRef),
    /// Two columns of one plot have different lengths.
    LengthMismatch {
        what: &'static str,
        expected: usize,
        found: usize,
    },
    /// An axis bound is NaN or infinite.
    InvalidRange {
        from: f64,
        to: f64,
    },
    /// `from == to`: nothing to scale.
    EmptyRange {
        value: f64,
    },
    /// A log or reciprocal axis whose range includes values the scale cannot show.
    ScaleDomain {
        scale: Scale,
        from: f64,
        to: f64,
    },
    UnsupportedScale(Scale),
    /// Manual major step that is not a positive finite number.
    InvalidStep(f64),
    InvalidMinorCount(u32),
    /// The step would produce an absurd number of ticks.
    TooManyTicks {
        count: f64,
    },
    /// The range is so far from zero that the step cannot be told apart from rounding.
    TickPrecision {
        from: f64,
        to: f64,
    },
    /// Axis break `index` is out of order, outside the axis or has a bad position.
    InvalidBreak {
        index: usize,
    },
    /// Page size or layer frame is not a positive finite rectangle.
    InvalidGeometry(&'static str),
    /// An error inside one axis of one layer.
    Axis {
        layer: usize,
        axis: &'static str,
        source: Box<PlotError>,
    },
    /// An error inside one plot of one layer.
    Plot {
        layer: usize,
        plot: usize,
        source: Box<PlotError>,
    },
}

impl fmt::Display for PlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlotError::UnknownColumn(c) => {
                write!(f, "unknown column [{}]{}!{}", c.book, c.sheet, c.column)
            }
            PlotError::LengthMismatch {
                what,
                expected,
                found,
            } => write!(f, "{what} has {found} values, expected {expected}"),
            PlotError::InvalidRange { from, to } => {
                write!(f, "axis range {from}..{to} is not finite")
            }
            PlotError::EmptyRange { value } => write!(f, "axis range is the single value {value}"),
            PlotError::ScaleDomain { scale, from, to } => {
                write!(
                    f,
                    "axis range {from}..{to} is outside the domain of {scale:?}"
                )
            }
            PlotError::UnsupportedScale(s) => write!(f, "scale {s:?} is not supported"),
            PlotError::InvalidStep(s) => write!(f, "major step {s} must be positive and finite"),
            PlotError::InvalidMinorCount(n) => write!(f, "minor tick count {n} is too large"),
            PlotError::TooManyTicks { count } => {
                write!(f, "step would give about {count} ticks")
            }
            PlotError::TickPrecision { from, to } => {
                write!(f, "range {from}..{to} is too far from zero for its step")
            }
            PlotError::InvalidBreak { index } => write!(f, "axis break {index} is invalid"),
            PlotError::InvalidGeometry(what) => write!(f, "invalid geometry: {what}"),
            PlotError::Axis {
                layer,
                axis,
                source,
            } => write!(f, "layer {layer}, {axis} axis: {source}"),
            PlotError::Plot {
                layer,
                plot,
                source,
            } => write!(f, "layer {layer}, plot {plot}: {source}"),
        }
    }
}

impl std::error::Error for PlotError {}
