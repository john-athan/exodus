//! Colours a plot's data record holds beside its header (`docs/format/plots.md`, "Colours in the
//! data record"): the colour a series of a grouped graph was given, the list of colours columns
//! take point by point, and what stands for a column without fill.

use exodus_model::{BoxForm, Layer, PlotKind, PlotStyle, PointStyle, Rgba};

use crate::graph::{Colour, colour};

/// How opaque the fill standing for a pattern is.
const PALE: u8 = 102;
/// The most colours read from one list.
const MAX_LIST: usize = 1000;

fn column_like(kind: PlotKind) -> bool {
    matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn
    )
}

fn find(data: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    data.get(from..)?
        .windows(what.len())
        .position(|w| w == what)
        .map(|p| from + p)
}

/// The colour Origin resolved for an automatic plot: in the style block (tag `51`), 8 bytes
/// after its first "not set" number (-1.23456789e-300).
fn series_colour(data: &[u8]) -> Option<Rgba> {
    let style = find(data, 0, &[0x51, 0x11, 0x11, 0x11])?;
    let mark = (-1.234_567_89e-300f64).to_le_bytes();
    let at = find(data, style, &mark)? + 16;
    let b = data.get(at..at + 4)?;
    match colour(b) {
        Colour::Rgb(c) if b[3] == 1 => Some(c),
        _ => None,
    }
}

/// The first colour list of the record: tag `63`, `01 00 01 00`, a count and that many RGB
/// colours.
fn colour_list(data: &[u8]) -> Option<Vec<Rgba>> {
    let head = [0x63, 0x11, 0x11, 0x11, 1, 0, 1, 0];
    let mut from = 0;
    while let Some(at) = find(data, from, &head) {
        from = at + head.len();
        let Some(count) = data.get(from..from + 4) else {
            break;
        };
        let n = u32::from_le_bytes([count[0], count[1], count[2], count[3]]) as usize;
        if n == 0 || n > MAX_LIST {
            continue;
        }
        let Some(list) = data.get(from + 4..from + 4 + 4 * n) else {
            continue;
        };
        if list.as_chunks::<4>().0.iter().all(|c| c[3] == 1) {
            let rgb = |c: &[u8; 4]| Rgba(c[0], c[1], c[2], 255);
            return Some(list.as_chunks::<4>().0.iter().map(rgb).collect());
        }
    }
    None
}

/// Fills each point with the next colour of `list`, as opaque as `alpha` says.
fn by_point(style: &mut PlotStyle, list: &[Rgba], alpha: u8) {
    let see = |c: Rgba| Rgba(c.0, c.1, c.2, alpha);
    style.fill = list.first().map(|&c| see(c));
    style.points = list
        .iter()
        .enumerate()
        .map(|(row, &c)| PointStyle {
            row,
            fill: Some(see(c)),
            ..PointStyle::default()
        })
        .collect();
}

/// Writes what the record and the header say beyond [`crate::graph`]'s header style; returns
/// what is still not drawn, to be warned.
pub(crate) fn apply(
    header: &[u8],
    data: &[u8],
    kind: PlotKind,
    style: &mut PlotStyle,
) -> Vec<&'static str> {
    let mut missing = Vec::new();
    let field = |at: usize| header.get(at..at + 4);
    let automatic = |at: usize| field(at) == Some(&[0xF7, 0xFF, 0xFF, 0xFF]);
    // A grouped chart of mean symbols: header automatic, the series' colour in the record.
    // Where the record has none, a curve without fill takes Origin's automatic black
    // (`17948755__Material_characterization` Figure3a), one with a fill keeps what the reader
    // gave it, and [`group_colours`] gives a joined series the colour of its legend entry; the
    // older form takes its fill colour (`23487298__FA_AA_FIRST_SECOND` summer_diurnal_IFAAA).
    // The fill stays the curve's own: the entry of the group's colour list at the plot's place
    // in the layer, which is what a legend's `\l(n)` shows for series n
    // (`17948755__Data_and_Graphs` Figure7a: grey, blue, green on the blue layer).
    if kind == PlotKind::Box
        && matches!(
            style.box_form,
            BoxForm::Mean | BoxForm::MeanSd | BoxForm::MeanSe | BoxForm::Data
        )
        && automatic(0x132)
        && automatic(0x16A)
    {
        let recorded = series_colour(data);
        if takes_series_colour(header, kind, style.box_form) {
            style.symbol_color = Some(if recorded.is_some() {
                RECORDED
            } else {
                FROM_GROUP
            });
        }
        if let Some(c) = recorded.or((style.box_form != BoxForm::MeanSe
            && header.get(0xC2) == Some(&0xFC))
        .then_some(Rgba(0, 0, 0, 255)))
        {
            style.color = c;
        }
    }
    // The line colour of such a series may be stored as the first palette entry, black, while
    // Origin draws the group's colour (`17948755__Data_and_Graphs` Figure7e, TiAC60).
    if kind == PlotKind::Box
        && matches!(style.box_form, BoxForm::Mean | BoxForm::MeanSd)
        && automatic(0x132)
        && header.get(0x16A..0x16E) == Some(&[0, 0, 0, 0])
        && series_colour(data).is_none()
    {
        style.symbol_color = Some(FROM_GROUP);
    }
    if !column_like(kind) {
        return missing;
    }
    match field(0xC2) {
        // Each point takes the next colour of a list.
        Some([0x65, 0, 0x08, 0]) => match colour_list(data) {
            Some(list) => by_point(style, &list, u8::MAX),
            None => missing.push("colour list of the columns not found; the plot colour is used"),
        },
        // No fill. With a pattern (`22852285__Static_mechanical_tests` Graph_All_50A, pattern 1)
        // Origin shows a pale column in the pattern's colour.
        Some([0xFC, _, _, 0xFF]) => {
            let pattern = header.get(0xCE).copied().unwrap_or(0);
            let ink = field(0xCA).and_then(|b| match colour(b) {
                Colour::Rgb(c) => Some(c),
                Colour::Unresolved(_) => None,
            });
            match ink {
                Some(c) if pattern != 0 => {
                    style.color = c;
                    style.fill = Some(Rgba(c.0, c.1, c.2, PALE));
                    if matches!(pattern, 1 | 4) {
                        missing.push("fill pattern not drawn; a pale fill stands for it");
                    }
                }
                // A pattern without a colour of its own takes the list's, point by point
                // (`22852285` Graph_Emod50, greys from dark to light).
                _ => match colour_list(data).filter(|_| pattern != 0) {
                    Some(list) => {
                        by_point(style, &list, PALE);
                        missing.push("fill pattern not drawn; a pale fill stands for it");
                    }
                    None => style.fill = Some(Rgba(0, 0, 0, 0)),
                },
            }
        }
        _ => {}
    }
    missing
}

/// Mark, in [`PlotStyle::symbol_color`] (unused by a box chart), an automatic series colour
/// until [`group_colours`] has seen every layer: the record holds none, or holds one.
const FROM_GROUP: Rgba = Rgba(0, 0, 0, 0);
const RECORDED: Rgba = Rgba(1, 0, 0, 0);

/// A grouped chart that joins means holds one series a layer, and the legend's `\l(n)` is the
/// fill of its layer's plot n. A series takes entry n when its record holds no colour
/// (`17948755__Data_and_Graphs` Figure7e: grey and blue; `17948755__Material_characterization`
/// Figure3b: blue and green) or one the legend does not show (`17948755__ALD_Growth_rate`
/// Graph1: the first series is blue in Origin, its record grey). A recorded colour the legend
/// does show stays: the layers need not be in the legend's order (the same file, Graph3).
pub(crate) fn group_colours(layers: &mut [Layer]) {
    let entries: Vec<Option<Rgba>> = layers
        .iter()
        .find(|l| l.legend.as_ref().is_some_and(|t| t.text.contains("\\l(")))
        .map(|l| l.plots.iter().map(|p| p.style.fill).collect())
        .unwrap_or_default();
    let mut series = 0;
    for layer in layers {
        let joined = layer
            .plots
            .iter()
            .any(|p| p.kind == PlotKind::Box && p.style.box_join);
        for plot in &mut layer.plots {
            let mark = plot.style.symbol_color;
            if mark != Some(FROM_GROUP) && mark != Some(RECORDED) {
                continue;
            }
            plot.style.symbol_color = None;
            let shown = entries.contains(&Some(plot.style.color));
            if joined
                && (mark == Some(FROM_GROUP) || !shown)
                && let Some(Some(c)) = entries.get(series)
            {
                plot.style.color = *c;
            }
        }
        series += usize::from(joined);
    }
}

/// A grouped chart of mean symbols whose colour [`apply`] takes from the record.
pub(crate) fn takes_series_colour(header: &[u8], kind: PlotKind, form: BoxForm) -> bool {
    kind == PlotKind::Box
        && matches!(form, BoxForm::Mean | BoxForm::MeanSd)
        && [0x132, 0x16A]
            .iter()
            .all(|&at| header.get(at..at + 4) == Some(&[0xF7, 0xFF, 0xFF, 0xFF]))
}

/// For the writer: where a plot is read in a colour that the line and symbol colour do not
/// hold, writes `field` there too and returns the fill that then reads back. `header` is the
/// one before the change.
pub(crate) fn recolour(
    header: &mut [u8],
    before: &[u8],
    kind: PlotKind,
    color: Rgba,
    field: [u8; 4],
) -> Option<Rgba> {
    let unfilled = matches!(before.get(0xC2..0xC6), Some([0xFC, _, _, 0xFF]));
    let patterned = before.get(0xCE).is_some_and(|&p| p != 0);
    let inked = before
        .get(0xCA..0xCE)
        .is_some_and(|b| matches!(colour(b), Colour::Rgb(_)));
    if column_like(kind) && unfilled && patterned && inked {
        header.get_mut(0xCA..0xCE)?.copy_from_slice(&field);
        return Some(Rgba(color.0, color.1, color.2, PALE));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(fill: [u8; 4], pattern: u8) -> Vec<u8> {
        let mut h = vec![0u8; 0x170];
        h[0xC2..0xC6].copy_from_slice(&fill);
        h[0xCA..0xCE].copy_from_slice(&[9, 8, 7, 1]);
        h[0xCE] = pattern;
        h[0x132..0x136].copy_from_slice(&[0xF7, 0xFF, 0xFF, 0xFF]);
        h[0x16A..0x16E].copy_from_slice(&[0xF7, 0xFF, 0xFF, 0xFF]);
        h
    }

    #[test]
    fn a_list_colours_the_columns_point_by_point() {
        let mut d = vec![0x63, 0x11, 0x11, 0x11, 1, 0, 1, 0, 2, 0, 0, 0];
        d.extend([1, 2, 3, 1, 4, 5, 6, 1]);
        let mut s = PlotStyle::default();
        assert!(apply(&header([0x65, 0, 8, 0], 0), &d, PlotKind::Column, &mut s).is_empty());
        assert_eq!(s.fill, Some(Rgba(1, 2, 3, 255)));
        assert_eq!(s.points[1].fill, Some(Rgba(4, 5, 6, 255)));
        for n in 0..d.len() {
            apply(
                &header([0x65, 0, 8, 0], 0),
                &d[..n],
                PlotKind::Column,
                &mut s,
            );
        }
    }

    #[test]
    fn no_fill_is_empty_or_pale() {
        let mut s = PlotStyle::default();
        apply(
            &header([0xFC, 0xFF, 0xFF, 0xFF], 0),
            &[],
            PlotKind::Column,
            &mut s,
        );
        assert_eq!(s.fill.map(|c| c.3), Some(0));
        let told = apply(
            &header([0xFC, 0xFF, 0xFF, 0xFF], 1),
            &[],
            PlotKind::Column,
            &mut s,
        );
        assert_eq!((s.color, told.len()), (Rgba(9, 8, 7, 255), 1));
    }

    #[test]
    fn a_grouped_mean_takes_the_series_colour() {
        let mut d = vec![0x51, 0x11, 0x11, 0x11];
        d.extend((-1.234_567_89e-300f64).to_le_bytes());
        d.extend([0, 0, 0, 0, 0, 0, 8, 0, 0x32, 0x32, 0xFF, 1]);
        let mut s = PlotStyle {
            box_form: BoxForm::Mean,
            ..PlotStyle::default()
        };
        apply(&header([0, 0, 0, 0], 0), &d, PlotKind::Box, &mut s);
        assert_eq!(s.color, Rgba(0x32, 0x32, 0xFF, 255));
    }
}
