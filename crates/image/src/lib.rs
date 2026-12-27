//! Image and matrix processing for measurements: microscopy, diffraction, camera frames, maps.
//! Pure functions over a grid of `f64` values; nothing here rounds, clips or rescales a value
//! unless the function says so.
//!
//! Three rules hold everywhere.
//!
//! * A pixel without a value (Origin's missing value, NaN or infinite) is never read as zero.
//!   Statistics leave it out, a filter leaves it where it is and averages only its present
//!   neighbours, and arithmetic with it gives a missing pixel.
//! * The edge rule of every neighbourhood filter: the window is cut at the edge of the picture.
//!   Only pixels inside the picture count, and the weights are renormalized. No value is
//!   invented outside the picture.
//! * Row 0 is the top row, column 0 the left column.

mod background;
mod filter;
mod geometry;
mod measure;
mod objects;
mod par;
mod spectrum;

pub use background::{Plane, fit_plane, plane_background, rolling_ball, rolling_ball_unit};
pub use filter::{gaussian, mean, median};
pub use geometry::{Turn, bin, crop, flip, turn};
pub use measure::{
    Histogram, ProfilePoint, Region, Statistics, histogram, line_profile, otsu_threshold,
    statistics, threshold,
};
pub use objects::{Object, objects};
pub use spectrum::power_spectrum;

pub use exodus_model::{MISSING, is_missing};

/// The widest window a mean or median filter takes, as a radius.
pub const MAX_RADIUS: usize = 100;
/// The widest median window, as a radius: its cost grows with the window's area.
pub const MAX_MEDIAN_RADIUS: usize = 15;
/// The widest Gaussian, as a standard deviation in pixels.
pub const MAX_SIGMA: f64 = 100.0;

/// Whether a stored number is a value a computation may read.
#[inline]
pub fn present(v: f64) -> bool {
    v.is_finite() && !is_missing(v)
}

/// Why an operation gives no result.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The picture has no pixels.
    Empty,
    /// No pixel the operation needs has a value.
    NoValues,
    /// The number of values is not width times height.
    Shape,
    /// Two pictures of different sizes.
    SizeDiffers((usize, usize), (usize, usize)),
    /// A parameter outside what the operation takes.
    Parameter(&'static str),
    /// The operation needs every pixel to have a value.
    Missing(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Empty => write!(f, "the picture has no pixels"),
            Error::NoValues => write!(f, "no pixel here has a value"),
            Error::Shape => write!(f, "the values do not fill the rows and columns"),
            Error::SizeDiffers(a, b) => write!(
                f,
                "the pictures differ in size: {} x {} and {} x {} pixels",
                a.0, a.1, b.0, b.1
            ),
            Error::Parameter(s) => write!(f, "{s}"),
            Error::Missing(n) => write!(
                f,
                "{n} pixels have no value, and a Fourier transform cannot skip them"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// A grid of values with where its pixels stand: `x` is the position of the first and the last
/// column, `y` of the first and the last row, as Origin stores a matrix's XY mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Row-major, `width * height` values.
    pub data: Vec<f64>,
    pub x: (f64, f64),
    pub y: (f64, f64),
}

impl Image {
    /// A picture whose positions are the pixel indices counted from 1, as Origin maps a matrix
    /// without an XY mapping.
    pub fn new(width: usize, height: usize, data: Vec<f64>) -> Result<Image, Error> {
        if width == 0 || height == 0 {
            return Err(Error::Empty);
        }
        if width.checked_mul(height) != Some(data.len()) {
            return Err(Error::Shape);
        }
        Ok(Image {
            width,
            height,
            data,
            x: (1.0, width as f64),
            y: (1.0, height as f64),
        })
    }

    /// The same pixels at the same places holding other values.
    pub fn with_data(&self, data: Vec<f64>) -> Image {
        debug_assert_eq!(data.len(), self.data.len());
        Image { data, ..*self }
    }

    #[inline]
    pub fn at(&self, column: usize, row: usize) -> f64 {
        self.data[row * self.width + column]
    }

    /// The distance between neighbouring columns in axis units (1 when there is one column).
    pub fn step_x(&self) -> f64 {
        step(self.x, self.width)
    }

    pub fn step_y(&self) -> f64 {
        step(self.y, self.height)
    }

    /// The position of a column, which may lie between columns.
    pub fn x_at(&self, column: f64) -> f64 {
        self.x.0 + column * self.step_x()
    }

    pub fn y_at(&self, row: f64) -> f64 {
        self.y.0 + row * self.step_y()
    }

    /// Smallest and largest value; `None` when no pixel has one.
    pub fn range(&self) -> Option<(f64, f64)> {
        let mut r: Option<(f64, f64)> = None;
        for &v in &self.data {
            if present(v) {
                let (a, b) = r.unwrap_or((v, v));
                r = Some((a.min(v), b.max(v)));
            }
        }
        r
    }

    fn check_same_size(&self, other: &Image) -> Result<(), Error> {
        if (self.width, self.height) != (other.width, other.height) {
            return Err(Error::SizeDiffers(
                (self.width, self.height),
                (other.width, other.height),
            ));
        }
        Ok(())
    }
}

fn step(span: (f64, f64), n: usize) -> f64 {
    if n > 1 {
        (span.1 - span.0) / (n - 1) as f64
    } else {
        1.0
    }
}

/// How one picture is taken from another, pixel by pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arithmetic {
    Subtract,
    Divide,
}

/// `a - b` or `a / b` for every pixel. A pixel without a value in either picture, and a division
/// by zero, give a missing pixel.
pub fn combine(a: &Image, b: &Image, how: Arithmetic) -> Result<Image, Error> {
    a.check_same_size(b)?;
    let data = a
        .data
        .iter()
        .zip(&b.data)
        .map(|(&a, &b)| {
            if !present(a) || !present(b) {
                return MISSING;
            }
            let v = match how {
                Arithmetic::Subtract => a - b,
                Arithmetic::Divide => a / b,
            };
            if present(v) { v } else { MISSING }
        })
        .collect();
    Ok(a.with_data(data))
}
