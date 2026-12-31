//! A contour plot of three worksheet columns (curve type 243, `docs/format/plots.md`, "Contour
//! from XYZ columns"): the curve names the z dataset (0x04), the y dataset (0x23) and the x
//! dataset (0x4D), and its data record holds the level block a heatmap has.

use exodus_model::{ColorMap, ColumnRef, Heat, HeatDraw, Levels, Plot, PlotKind, PlotStyle, Xyz};

/// The curve type.
pub(crate) const TYPE: u8 = 243;

/// Columns and rows of the grid the triangles are sampled on.
const SIDE: usize = 100;

/// The plot of `x`, `y` and `z` with the file's levels and colours.
pub(crate) fn plot(name: String, x: ColumnRef, y: ColumnRef, z: ColumnRef, map: ColorMap) -> Plot {
    let levels = match (map.levels.first(), map.levels.last()) {
        (Some(&from), Some(&to)) => Levels::Between {
            from,
            to,
            count: map.fills.len(),
        },
        _ => Levels::Auto,
    };
    Plot {
        skipped: Vec::new(),
        name,
        kind: PlotKind::ColorMap,
        x: Some(x),
        y: z,
        heat: Some(Box::new(Heat {
            // Always triangulated, as Origin does: a round set of points keeps its round edge
            // (`22685540__Hardness 210,211,212 .opju` 210-1), which a grid with holes loses.
            xyz: Some(Xyz {
                y,
                size: Some((SIDE, SIDE)),
            }),
            draw: HeatDraw::Filled,
            levels,
            ..Heat::default()
        })),
        style: PlotStyle {
            color_map: Some(map),
            ..PlotStyle::default()
        },
        y_error: None,
        x_error: None,
        y_offset: 0.0,
        x_offset: 0.0,
        y_factor: None,
        x_sampling: None,
        rows: None,
        function: None,
        cells: None,
    }
}
