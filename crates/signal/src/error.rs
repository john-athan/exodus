use std::fmt;

/// Why there is no answer. Every message is written for the person who owns the data.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// Two inputs that must have the same length do not.
    Length { expected: usize, found: usize },
    /// Not enough points.
    TooFew { need: usize, have: usize },
    /// Two rows share an X value where one Y per X is needed.
    Duplicate { x: f64, row: usize },
    /// A method that needs evenly spaced X got uneven X.
    Uneven {
        row: usize,
        step: f64,
        expected: f64,
    },
    /// A setting that makes no sense.
    Parameter(String),
    /// A place outside the data, where only extrapolation could answer.
    Outside { x: f64, from: f64, to: f64 },
    /// The computation cannot be carried out reliably on these data.
    Undetermined(String),
    /// From the fitting core.
    Fit(exodus_fit::FitError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Length { expected, found } => {
                write!(f, "the columns differ in length: {expected} and {found}")
            }
            Error::TooFew { need, have } => {
                write!(f, "needs at least {need} points with values, has {have}")
            }
            Error::Duplicate { x, row } => write!(
                f,
                "X = {x} occurs more than once (row {}); average the repeats first",
                row + 1
            ),
            Error::Uneven {
                row,
                step,
                expected,
            } => write!(
                f,
                "X is not evenly spaced: the step before row {} is {step}, the mean step is \
                 {expected}; interpolate onto an even grid first",
                row + 1
            ),
            Error::Parameter(why) => write!(f, "{why}"),
            Error::Outside { x, from, to } => {
                write!(
                    f,
                    "X = {x} is outside the data, which run from {from} to {to}"
                )
            }
            Error::Undetermined(why) => write!(f, "{why}"),
            Error::Fit(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<exodus_fit::FitError> for Error {
    fn from(e: exodus_fit::FitError) -> Error {
        Error::Fit(e)
    }
}

pub(crate) fn parameter<T>(why: impl Into<String>) -> Result<T, Error> {
    Err(Error::Parameter(why.into()))
}
