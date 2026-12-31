//! Graph in the model to a [`Scene`], and a scene to SVG.
//!
//! [`layout`] turns a [`Graph`] and its data into the display list: layer frames, axes with
//! ticks and labels, plots clipped to the frame, text labels and legends. [`to_svg`] writes
//! that list as deterministic SVG. Nothing here reads a locale, a clock or the machine's fonts
//! (text is measured through the caller's [`TextMetrics`]), so the same input gives the same
//! bytes everywhere.
//!
//! Conventions worth knowing:
//! - A layer's `frame` is the rectangle of the axes. Tick labels and titles are drawn outside
//!   it; the caller leaves room on the page.
//! - Missing values (`model::is_missing`), NaN and infinities break lines and draw no symbol.
//!   On a log axis, values that are not positive are skipped the same way and counted in a
//!   warning.
//! - `PlotKind::Bar` is horizontal: the plot's x values run along the layer's y axis and its y
//!   values along the layer's x axis.
//! - A plot with no x column uses the row number 1, 2, 3, ...

mod axis;
mod axis_tag;
mod data;
mod error;
mod exchange;
mod heat;
mod layout;
mod placed;
mod richtext;
mod svg;
mod ticks;

pub use axis::{AxisMap, BREAK_GAP, Seg, transform};
pub use axis_tag::resolve_options as resolve_axis_options;
pub use data::{DataSource, ProjectData};
pub use error::PlotError;
pub use heat::{
    DEFAULT_SIDE, Field, MAX_BANDS, MAX_SIDE, color_map, contour_lines, field as heat_field,
    from_xyz, percentile, recolor, reversed, scheme_color,
};
pub use layout::{
    AXIS_WIDTH, Layout, PlacedSample, Warning, layout, layout_with_samples, layout_with_warnings,
    symbol_items,
};
pub use richtext::{RichText, Style, greek, parse as parse_rich_text, plain as plain_text};
pub use svg::{num as svg_number, to_svg};
pub use ticks::{Tick, TickLabel, TickSet, auto_labels, civil_date, ticks};
