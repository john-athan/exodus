//! Origin's "Reverse" box of an axis scale, apart from From and To (`docs/format/axis.md`,
//! "Reverse"): bit 0x08 of layer header byte 0x2D (x) and 0x58 (y). It mirrors the axis on
//! screen, so a range stored From above To runs upwards again, and the other axis of the layer
//! changes sides with it.

use crate::records::Record;
use exodus_model::{Axis, AxisPosition, AxisSide};

pub(crate) const REVERSE_AT: [usize; 2] = [0x2D, 0x58];
pub(crate) const REVERSE_BIT: u8 = 0x08;

/// Whether the box of axis `k` (0 x, 1 y) is ticked in a layer header.
pub(crate) fn reversed(header: &[u8], k: usize) -> bool {
    header
        .get(REVERSE_AT[k])
        .is_some_and(|b| b & REVERSE_BIT != 0)
}

/// The side whose records hold axis `k`, which the writer patches: the drawn side of a model
/// axis differs from it where [`mirror_across`] moved the axis.
pub(crate) fn record_side(params: &[Record], k: usize) -> AxisSide {
    let (near, far) = if k == 0 {
        (AxisSide::Bottom, AxisSide::Top)
    } else {
        (AxisSide::Left, AxisSide::Right)
    };
    crate::graph::axis_side(params, near, far)
}

/// Moves `axis`, as its records give it, to where it is drawn when the other axis of the layer
/// is mirrored: the side it starts from changes. An axis moved by the frame's whole size then
/// lies on a frame edge again and is that edge's axis, its labels outward:
/// `19550276__Figures_v19` Graph22 has its y axis moved -100 % under a reversed x and Origin
/// draws it at the left with the labels outside. An axis with no labels and both lines looks
/// the same on either side and stays, so that its title stays where its box is
/// (`22010537__MOD_inks` Graph1).
pub(crate) fn mirror_across(axis: &mut Axis, params: &[Record]) {
    let shown = |i| crate::graph::side_shown(params, i) == Some(true);
    if axis.tick_labels_hidden && axis.position == AxisPosition::Frame && shown(3) && shown(5) {
        return;
    }
    if axis.position == AxisPosition::Offset(-1.0) {
        axis.position = AxisPosition::Frame;
        return;
    }
    axis.side = match axis.side {
        AxisSide::Left => AxisSide::Right,
        AxisSide::Right => AxisSide::Left,
        AxisSide::Top => AxisSide::Bottom,
        AxisSide::Bottom => AxisSide::Top,
    };
}
