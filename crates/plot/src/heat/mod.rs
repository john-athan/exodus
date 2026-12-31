//! Heatmaps and contour plots made in Exodus: their grid, their levels and colours, and how
//! they are drawn.

pub(crate) mod contour;
mod delaunay;
pub(crate) mod draw;
mod field;
mod levels;
mod tables;

pub use contour::lines as contour_lines;
pub use field::{DEFAULT_SIDE, Field, MAX_SIDE, field, from_xyz};
pub use levels::{MAX_BANDS, color_map, level_text, percentile, recolor, reversed, scheme_color};
