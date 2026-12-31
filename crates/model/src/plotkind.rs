//! What a plot's style becomes when its type changes (Origin's Plot Type). One rule for the
//! window, the file writer and the reader's read-back, so that a type changed in the window and
//! saved reads back as the window shows it.

use crate::{Connect, PlotKind, PlotStyle, Symbol};

/// The plot types a plot can be changed between: those the file stores as one curve type with the
/// same data and the fields below.
pub const CHANGEABLE: [PlotKind; 6] = [
    PlotKind::Line,
    PlotKind::Scatter,
    PlotKind::LineSymbol,
    PlotKind::Column,
    PlotKind::Bar,
    PlotKind::Area,
];

/// Whether plots of `kind` draw symbols.
pub fn draws_symbols(kind: PlotKind) -> bool {
    matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol)
}

/// Whether plots of `kind` draw a line between points.
pub fn draws_line(kind: PlotKind) -> bool {
    matches!(kind, PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area)
}

/// Whether plots of `kind` are filled columns or bars.
pub fn draws_fill(kind: PlotKind) -> bool {
    matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn
    )
}

/// Whether a plot of `kind` can be turned into another type: the types of [`CHANGEABLE`] and a
/// stacked column, which can be taken out of its stack but not put back into one.
pub fn changes_type(kind: PlotKind) -> bool {
    kind == PlotKind::StackedColumn || CHANGEABLE.contains(&kind)
}

/// The style of a plot of type `from` after it is changed to type `to`:
///
/// * the colour is the plot's colour; a scatter plot takes its symbols' colour when a line and
///   symbol plot had one of its own, and no type but the line and symbol plot keeps one;
/// * a plot that did not draw symbols takes square ones, and one that no longer draws them keeps
///   none; an open symbol stays open, with the inside and the edge back to their automatic
///   values;
/// * a plot that draws a line keeps its connection when it drew one, else the straight one;
/// * columns and bars are filled with the plot's colour (a column turned bar keeps its fill and
///   pattern), the other types have no fill.
///
/// Width, dashes and symbol size stay what they were; they are stored whatever the type is.
pub fn restyle_for_kind(style: &PlotStyle, from: PlotKind, to: PlotKind) -> PlotStyle {
    let mut s = style.clone();
    if from == to {
        return s;
    }
    if from == PlotKind::LineSymbol
        && to == PlotKind::Scatter
        && let Some(c) = s.symbol_color
    {
        s.color = c;
    }
    s.symbol_color = None;
    // Only lines keep a fill under them; an area plot turned line loses it.
    if from == PlotKind::Area
        || !matches!(to, PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area)
    {
        s.area = None;
    }
    if draws_symbols(to) {
        if !draws_symbols(from) {
            s.symbol = Symbol::Square;
            s.symbol_fill = None;
            s.symbol_edge = None;
        }
    } else {
        s.symbol = Symbol::None;
        s.symbol_fill = None;
        s.symbol_edge = None;
    }
    if !draws_line(to) || !draws_line(from) {
        s.connect = Connect::Straight;
    }
    s.percent = false;
    if !draws_fill(to) {
        s.column_width = None;
    }
    if !(draws_line(to) || draws_symbols(to)) {
        s.drop_lines = None;
    }
    if draws_fill(to) {
        if !draws_fill(from) {
            s.fill = Some(s.color);
            s.hatch = None;
        }
    } else {
        s.fill = None;
        s.hatch = None;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgba;

    #[test]
    fn a_line_and_symbol_plot_turned_scatter_takes_its_symbol_colour() {
        let s = PlotStyle {
            color: Rgba(1, 0, 0, 255),
            symbol_color: Some(Rgba(0, 0, 9, 255)),
            symbol: Symbol::Circle,
            ..PlotStyle::default()
        };
        let t = restyle_for_kind(&s, PlotKind::LineSymbol, PlotKind::Scatter);
        assert_eq!(t.color, Rgba(0, 0, 9, 255));
        assert_eq!(t.symbol_color, None);
        assert_eq!(t.symbol, Symbol::Circle);
        let u = restyle_for_kind(&s, PlotKind::LineSymbol, PlotKind::Line);
        assert_eq!(u.color, Rgba(1, 0, 0, 255));
        assert_eq!(u.symbol, Symbol::None);
    }

    #[test]
    fn a_line_turned_column_is_filled_with_its_colour() {
        let s = PlotStyle {
            color: Rgba(1, 2, 3, 255),
            symbol: Symbol::None,
            ..PlotStyle::default()
        };
        let c = restyle_for_kind(&s, PlotKind::Line, PlotKind::Column);
        assert_eq!(c.fill, Some(Rgba(1, 2, 3, 255)));
        let b = restyle_for_kind(&c, PlotKind::Column, PlotKind::Bar);
        assert_eq!(b.fill, c.fill);
        let back = restyle_for_kind(&b, PlotKind::Bar, PlotKind::Scatter);
        assert_eq!(back.fill, None);
        assert_eq!(back.symbol, Symbol::Square);
    }
}
