//! Origin's "Exchange X-Y axes" of a layer: the X axis runs up the frame and the Y axis along
//! it. The model keeps each axis under its own name; only the drawing turns them.

use exodus_model as m;

/// The layer as it is laid out: its `x` the axis that runs along the frame, its `y` the one
/// that runs up. The plots' points are turned with them (`PlotData`'s `swap`).
pub(crate) fn exchanged(layer: &m::Layer) -> m::Layer {
    let turn = |a: &m::Axis| {
        let mut a = a.clone();
        a.side = match a.side {
            m::AxisSide::Bottom => m::AxisSide::Left,
            m::AxisSide::Top => m::AxisSide::Right,
            m::AxisSide::Left => m::AxisSide::Bottom,
            m::AxisSide::Right => m::AxisSide::Top,
        };
        a
    };
    let mut l = layer.clone();
    (l.x, l.y) = (turn(&layer.y), turn(&layer.x));
    l
}
