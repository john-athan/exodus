//! "Fill area under curve" of line and line and symbol plots, and the fill of area plots
//! (`docs/format/plots.md`, "Area fill").

use exodus_model::{AreaFill, AreaTo, DropLines, PlotKind, PlotStyle, Rgba};

use crate::error::Result;
use crate::fields::Fields;
use crate::graph::{Colour, colour, dash_pattern};
use crate::records::CurveRec;

/// Curve header: what hangs on the points. Bit 0x02 fills the area under the curve, 0x01 and
/// 0x04 draw drop lines.
pub(crate) const AREA_SWITCH: usize = 0x1C;
const FILL_ON: u8 = 0x02;
const DROP_VERTICAL: u8 = 0x01;
const DROP_STYLE: usize = 0xA2;
const DROP_WIDTH: usize = 0xA4;
const DROP_COLOUR: usize = 0xA6;
/// 3 where the drop lines end at the next curve of the layer instead of the axis
/// (`17568142__Fig1.2.S1.S2.opju` FIG1: from each cross to the square of the same x). The one
/// file with drop lines that has it: many curves without drop lines carry 3 as well.
const DROP_TO: usize = 0x84;
const DROP_NEXT: u8 = 3;
/// Curve header: bit 0x40 fills to the next curve of the layer, else bit 0x04 to the straight
/// piece between the curve's two ends, else to zero.
pub(crate) const AREA_MODE: usize = 0x1E;
const TO_NEXT: u8 = 0x40;
const TO_ENDS: u8 = 0x04;
/// Curve header: the transparency of the fill, 0 to 255.
pub(crate) const AREA_THROUGH: usize = 0x11E;
const FILL_COLOUR: usize = 0xC2;

/// What an area plot made or turned into one in Exodus stores: the light fill of its own
/// colour the window draws it with.
pub(crate) const DEFAULT_AREA: AreaFill = AreaFill {
    color: None,
    transparency: 57,
    to: AreaTo::Zero,
};

fn lined(kind: PlotKind) -> bool {
    matches!(kind, PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area)
}

fn drops(kind: PlotKind) -> bool {
    lined(kind) || kind == PlotKind::Scatter
}

/// The drop lines of a curve: bit 0x01 of the switch byte, with the line style code at 0xA2,
/// the width at 0xA4 (1/500 pt) and the colour at 0xA6 (`20907345__edx_nano Cu.opju` Graph1, a
/// spectrum that stands filled by its red drop lines).
pub(crate) fn drop_lines_of(
    ch: &Fields<'_>,
    kind: PlotKind,
    warn: &mut dyn FnMut(String),
) -> Result<Option<DropLines>> {
    if !drops(kind) || ch.u8(AREA_SWITCH)? & DROP_VERTICAL == 0 {
        return Ok(None);
    }
    if ch.len() < DROP_COLOUR + 4 {
        warn("drop lines from the points to an axis are not drawn".into());
        return Ok(None);
    }
    let color = match colour(ch.bytes(DROP_COLOUR, 4)?) {
        Colour::Rgb(c) => Some(c),
        Colour::Unresolved("no colour") => return Ok(None),
        Colour::Unresolved("automatic colour") => None,
        Colour::Unresolved(why) => {
            warn(format!(
                "colour of the drop lines not resolved ({why}); the plot's used"
            ));
            None
        }
    };
    let width = f64::from(u16::from_le_bytes([
        ch.u8(DROP_WIDTH)?,
        ch.u8(DROP_WIDTH + 1)?,
    ])) / 500.0;
    let units = dash_pattern(ch.u8(DROP_STYLE)?).unwrap_or(&[]);
    let to_next = ch.u8(DROP_TO)? == DROP_NEXT;
    if to_next {
        warn(
            "drop lines of the plot are drawn to the next curve: the setting that says so is \
             read from one file only"
                .into(),
        );
    }
    Ok(Some(DropLines {
        to_next,
        width,
        color,
        dash: units.iter().map(|u| u * width.max(0.5)).collect(),
    }))
}

/// Writes the drop lines of a curve, or switches them off.
pub(crate) fn put_drop_lines(
    h: &mut [u8],
    lines: Option<&DropLines>,
    color_field: impl Fn(Rgba) -> Result<[u8; 4]>,
) -> Result<()> {
    if h.len() < DROP_COLOUR + 4 {
        return Ok(());
    }
    let Some(d) = lines else {
        h[AREA_SWITCH] &= !DROP_VERTICAL;
        return Ok(());
    };
    h[AREA_SWITCH] |= DROP_VERTICAL;
    if d.to_next {
        h[DROP_TO] = DROP_NEXT;
    } else if h[DROP_TO] == DROP_NEXT {
        h[DROP_TO] = 0;
    }
    let unit = d.width.max(0.5);
    h[DROP_STYLE] = (0..=7u8)
        .find(|&c| {
            dash_pattern(c).is_some_and(|u| {
                u.len() == d.dash.len()
                    && u.iter()
                        .zip(&d.dash)
                        .all(|(u, v)| (u * unit - v).abs() < 0.01)
            })
        })
        .unwrap_or(0);
    let width = (d.width * 500.0).round().clamp(0.0, 65535.0) as u16;
    h[DROP_WIDTH..DROP_WIDTH + 2].copy_from_slice(&width.to_le_bytes());
    let field = match d.color {
        Some(c) => color_field(c)?,
        None => [0xF7, 0xFF, 0xFF, 0xFF],
    };
    h[DROP_COLOUR..DROP_COLOUR + 4].copy_from_slice(&field);
    Ok(())
}

/// The fill a curve header asks for under a plot of `kind`.
pub(crate) fn area_of(
    ch: &Fields<'_>,
    kind: PlotKind,
    warn: &mut dyn FnMut(String),
) -> Result<Option<AreaFill>> {
    let switch = ch.u8(AREA_SWITCH)?;
    if drops(kind) && switch & !(FILL_ON | DROP_VERTICAL) != 0 {
        warn("drop lines from the points to the y axis are not drawn".into());
    }
    if !lined(kind) || switch & FILL_ON == 0 || ch.len() < FILL_COLOUR + 4 {
        return Ok(None);
    }
    let field = ch.bytes(FILL_COLOUR, 4)?;
    let color = match colour(field) {
        Colour::Rgb(c) => Some(c),
        // `f7`: the colour of the plot; `fc`: no fill at all.
        Colour::Unresolved("automatic colour") => None,
        Colour::Unresolved("no colour") => return Ok(None),
        Colour::Unresolved(why) => {
            warn(format!(
                "colour of the area fill not resolved ({why}); the line's used"
            ));
            None
        }
    };
    let through = if ch.len() > AREA_THROUGH {
        ch.u8(AREA_THROUGH)?
    } else {
        0
    };
    Ok(Some(AreaFill {
        color,
        transparency: ((u16::from(through) * 100 + 127) / 255) as u8,
        to: match ch.u8(AREA_MODE)? {
            m if m & TO_NEXT != 0 => AreaTo::Next,
            m if m & TO_ENDS != 0 => AreaTo::Ends,
            _ => AreaTo::Zero,
        },
    }))
}

/// The filled band an error bar curve's header asks for.
pub(crate) fn band_of(h: &[u8]) -> Option<AreaFill> {
    if h.get(AREA_SWITCH)? & FILL_ON == 0 {
        return None;
    }
    let field = h.get(FILL_COLOUR..FILL_COLOUR + 4)?;
    let color = match colour(field) {
        Colour::Rgb(c) => Some(c),
        Colour::Unresolved("no colour") => return None,
        Colour::Unresolved(_) => None,
    };
    let through = h.get(AREA_THROUGH).copied().unwrap_or(0);
    Some(AreaFill {
        color,
        transparency: ((u16::from(through) * 100 + 127) / 255) as u8,
        to: AreaTo::Zero,
    })
}

/// The f32 at 0x2F of a column or bar curve: half the share of the category spacing its group
/// takes, so Origin's usual 20 % gap is 0.4.
const HALF_WIDTH: usize = 0x2F;
const USUAL_HALF: f32 = 0.4;

fn columns(kind: PlotKind) -> bool {
    matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn
    )
}

/// The share of the spacing a column plot's header asks for, `None` for the usual one. Values
/// outside 0.05 to 0.5 (a few files store 0.002, 16 or 200) mean something not known and are
/// left at the usual width.
pub(crate) fn column_width_of(field: &[u8], kind: PlotKind) -> Option<f64> {
    let b = field.get(..4).filter(|_| columns(kind))?;
    let half = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    ((0.05..=0.5).contains(&half) && (half - USUAL_HALF).abs() > 1e-4)
        .then(|| 2.0 * f64::from(half))
}

/// Writes the width of a column plot's header.
pub(crate) fn put_column_width(h: &mut [u8], share: Option<f64>) {
    if let Some(b) = h.get_mut(HALF_WIDTH..HALF_WIDTH + 4) {
        let half = share.map_or(USUAL_HALF, |s| (s / 2.0) as f32);
        b.copy_from_slice(&half.to_le_bytes());
    }
}

fn solid_shape(kind: PlotKind) -> bool {
    matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn | PlotKind::Box
    )
}

/// The fill of a column, bar or box as transparent as the byte at 0x11E says
/// (`20328786__DATASET SOLMAT.opju` Graph27: the boxes before the treatment at 80 %, pale in
/// Origin's preview, those after it at 30 %). The outline keeps the opaque `colour`.
pub(crate) fn see_through(
    ch: &Fields<'_>,
    kind: PlotKind,
    fill: Option<Rgba>,
    colour: Rgba,
) -> Result<Option<Rgba>> {
    if !solid_shape(kind) || ch.len() <= AREA_THROUGH {
        return Ok(fill);
    }
    let through = ch.u8(AREA_THROUGH)?;
    let unfilled = ch.u8(FILL_COLOUR)? == 0xFC;
    if through == 0 || unfilled {
        return Ok(fill);
    }
    let c = fill.unwrap_or(colour);
    Ok(Some(Rgba(c.0, c.1, c.2, 255 - through)))
}

/// Writes the fill of a column, bar or box: its colour and how far it is seen through.
pub(crate) fn put_fill(
    h: &mut [u8],
    fill: Rgba,
    color_field: impl Fn(Rgba) -> Result<[u8; 4]>,
) -> Result<bool> {
    if h.len() < FILL_COLOUR + 4 {
        return Ok(false);
    }
    let through = h.len() > AREA_THROUGH;
    let field = color_field(if through { fill.opaque() } else { fill })?;
    h[FILL_COLOUR..FILL_COLOUR + 4].copy_from_slice(&field);
    if through {
        h[AREA_THROUGH] = 255 - fill.3;
    }
    Ok(true)
}

/// Takes back a fill to the next curve when that curve is an error bar (types 231, 233, 254):
/// Origin's preview of `18746519__source data.opju` Graph32 shows none, where the line two
/// places on would have closed a large black area.
pub(crate) fn before_error_curve(style: &mut PlotStyle, next: Option<&CurveRec>) {
    let error = next
        .and_then(|c| c.header.payload.get(0x4C))
        .is_some_and(|t| matches!(t, 231 | 233 | 254));
    if error && style.area.is_some_and(|a| a.to == AreaTo::Next) {
        style.area = None;
    }
}

/// Writes `area` into the header of a line, line and symbol or area plot.
pub(crate) fn put_area(
    h: &mut [u8],
    area: Option<AreaFill>,
    color_field: impl Fn(Rgba) -> Result<[u8; 4]>,
) -> Result<()> {
    if h.len() <= AREA_THROUGH {
        return Ok(());
    }
    let Some(a) = area else {
        h[AREA_SWITCH] &= !FILL_ON;
        return Ok(());
    };
    h[AREA_SWITCH] |= FILL_ON;
    h[AREA_MODE] = match a.to {
        AreaTo::Next => h[AREA_MODE] | TO_NEXT,
        AreaTo::Ends => (h[AREA_MODE] & !TO_NEXT) | TO_ENDS,
        AreaTo::Zero => h[AREA_MODE] & !(TO_NEXT | TO_ENDS),
    };
    h[AREA_THROUGH] = ((u16::from(a.transparency.min(100)) * 255 + 50) / 100) as u8;
    let field = match a.color {
        Some(c) => color_field(c)?,
        None => [0xF7, 0xFF, 0xFF, 0xFF],
    };
    h[FILL_COLOUR..FILL_COLOUR + 4].copy_from_slice(&field);
    Ok(())
}

/// Stacking flags of a column's curve header: bit 7 of 0x38 puts a column plot (type 203) on
/// the columns below it, and bit 7 of 0x37 on a stacked column shows the stack in percent
/// (`24713672__XPS_AC_second_wash.opju` Graph1, both set; `17853876` Figure 6
/// cornealkeratinizationsco, type 213, percent).
const STACK: usize = 0x38;
const PERCENT: usize = 0x37;

/// The kind of a column plot, stacked when its header says so.
pub(crate) fn stacked(header: &[u8], kind: PlotKind) -> PlotKind {
    match kind {
        PlotKind::Column if header.get(STACK).is_some_and(|b| b & 0x80 != 0) => {
            PlotKind::StackedColumn
        }
        other => other,
    }
}

pub(crate) fn percent_of(ch: &Fields<'_>, kind: PlotKind) -> Result<bool> {
    Ok(kind == PlotKind::StackedColumn && ch.u8(PERCENT)? & 0x80 != 0)
}

/// Writes the stacking flags of a column into its curve header.
pub(crate) fn put_stacked(header: &mut [u8], stacked: bool, percent: bool) {
    for (at, on) in [(STACK, stacked), (PERCENT, stacked && percent)] {
        if let Some(b) = header.get_mut(at) {
            *b = *b & 0x7F | u8::from(on) << 7;
        }
    }
}
