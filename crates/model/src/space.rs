//! A 3D layer: the view of the box, its z axis and the surfaces in it.

use crate::{Axis, ColorMap, ColumnRef};

/// How the box of a 3D layer is seen, as Origin stores it (`docs/format/graph3d.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View3d {
    /// Direction of the eye around the z axis, in degrees from the x axis toward the y axis.
    pub azimuth: f64,
    /// Height of the eye above the floor, in degrees.
    pub elevation: f64,
    /// Turn of the picture around the line of sight, in degrees, clockwise.
    pub roll: f64,
    /// Size factor of the figure.
    pub zoom: f64,
    /// The middle of the box, as fractions of the layer frame from its left and bottom edges.
    pub center: (f64, f64),
    /// Height of Origin's viewport as a fraction of the layer frame.
    pub viewport: f64,
    /// The length of the z edge of the box, the x and y edges being 1.
    pub height: f64,
}

/// Which of the two sides of an axis show their ticks and title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceAxis {
    /// The side toward the viewer in Origin's usual view (`XB`, `YL`, `ZF`), then the far one.
    pub shown: [bool; 2],
    /// Titles of the two sides, rich text; `%(?X)`, `%(?Y)` and `%(?Z)` name the columns.
    pub titles: [String; 2],
    /// Font size of each side's title in points.
    pub title_size: [f64; 2],
}

/// A surface through gridded X, Y and Z columns, coloured by its z values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub x: ColumnRef,
    pub y: ColumnRef,
    pub z: ColumnRef,
    pub map: ColorMap,
    /// Drawn flat on the floor of the box.
    pub floor: bool,
}

/// What makes a layer three dimensional. The x and y axes are the layer's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Space {
    pub view: View3d,
    pub z: Axis,
    /// x, y and z.
    pub axes: [SpaceAxis; 3],
    pub surfaces: Vec<Surface>,
}
