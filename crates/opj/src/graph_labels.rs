//! The labels of a plot (Plot Details, tab "Label"): the values printed at its points and
//! columns, or the cells of a label column. See `docs/format/plots.md`, "Labels".

use exodus_model::{
    BoxForm, ColumnData, ColumnRef, LabelAt, LabelFrom, PlotKind, PlotStyle, PointLabels,
};

/// Curve header: bits 0x08 and 0x20 of the byte at 0x83 show the values.
const FLAGS: usize = 0x83;
const SHOW: u8 = 0x28;
/// The labels' font size, u16.
const SIZE: usize = 0x7A;
/// The label's offset from its place, two i16 in percent of the font size: to the right, then
/// upward.
const OFFSET: usize = 0x7E;
const COLOUR: usize = 0x86;
/// Bit 0x10 of the byte at 0x174 shows the label column the curve names.
const LINKED: usize = 0x174;
const LINKED_BIT: u8 = 0x10;

/// The labels' font, the u16 id that texts and tick labels use (`crate::font`).
const FONT: usize = 0x7C;
/// The labels' rotation, u16 in tenths of a degree, counter-clockwise.
const ROTATION: usize = 0x78;
/// Bit 0x10 of the byte at 0x1A6: lines from moved labels to their points.
const LEADERS: usize = 0x1A6;
const LEADERS_BIT: u8 = 0x10;
/// The block of the data record that holds the labels' number format as a text.
const STYLE_BLOCK: [u8; 4] = [0x51, 0x11, 0x11, 0x11];
/// The size where the header holds none.
const USUAL_SIZE: f64 = 10.0;

/// The label column a curve's storage record names (`<len> 32|Book_Column[@sheet]`), as the
/// dataset's name. A box chart uses the same entry for its grouping column.
pub(crate) fn column_name(storage: &[u8]) -> Option<String> {
    let at = storage.windows(3).position(|w| w == b"32|")?;
    let len = usize::from(*storage.get(at.checked_sub(1)?)?);
    let entry = storage.get(at..at.checked_add(len)?)?;
    let name = entry.get(3..)?.split(|&b| b < 0x20).next()?;
    (!name.is_empty())
        .then(|| std::str::from_utf8(name).ok().map(str::to_string))
        .flatten()
}

/// The labels' number format: the text after the u32 length (with its NUL) at 8 bytes into
/// block `51` of the data record. Empty: the cells are written as the column shows them.
fn number_format(data: &[u8]) -> &[u8] {
    let text = || {
        let at = data.windows(4).position(|w| w == STYLE_BLOCK)?;
        let block = data.get(at..)?;
        let len = block.get(8..12)?.try_into().ok()?;
        let len = usize::try_from(u32::from_le_bytes(len)).ok()?;
        block
            .get(12..)?
            .get(..len.checked_sub(1)?)
            .filter(|t| t.len() < 64)
    };
    text().unwrap_or_default()
}

const ALL_DECIMALS: &str =
    "labels of the plot are written with all decimals: how the column rounds them is not read";

/// The graphs where an edit of cells may bring or take [`ALL_DECIMALS`], as graph name and
/// message: what the plot and its cells now say, for the check after a save.
pub(crate) fn data_findings(project: &exodus_model::Project) -> Vec<(String, String)> {
    let windows = project.root.all_windows();
    let data = |r: &ColumnRef| {
        windows.iter().find_map(|w| {
            let exodus_model::Window::Workbook(b) = w else {
                return None;
            };
            let sheet = b.sheets.iter().find(|s| s.name == r.sheet)?;
            let column = sheet.columns.iter().find(|c| c.name == r.column)?;
            (b.id == r.book_id).then_some(&column.data)
        })
    };
    let mut out = Vec::new();
    for w in &windows {
        let exodus_model::Window::Graph(g) = w else {
            continue;
        };
        let rounded = g.layers.iter().flat_map(|l| &l.plots).any(|p| {
            p.kind != PlotKind::Box
                && p.style
                    .labels
                    .as_ref()
                    .is_some_and(|l| l.from == LabelFrom::Y && l.decimals.is_none())
                && long_values(data(&p.y))
        });
        if rounded {
            out.push((g.name.clone(), ALL_DECIMALS.to_string()));
        }
    }
    out
}

/// Whether a value needs more than two decimals: such a label is likely rounded by Origin.
fn long_values(values: Option<&ColumnData>) -> bool {
    let long = |v: f64| v.is_finite() && (v * 100.0 - (v * 100.0).round()).abs() > 1e-6;
    match values {
        Some(ColumnData::Numeric(v)) => v.iter().any(|v| long(*v)),
        Some(ColumnData::Mixed(v)) => v
            .iter()
            .any(|c| matches!(c, exodus_model::Cell::Number(n) if long(*n))),
        _ => false,
    }
}

/// Puts the labels the header `ch` and the data record ask for into `style`; returns what to
/// warn about. `values` are the plot's y values.
pub(crate) fn apply(
    ch: &[u8],
    data: &[u8],
    values: Option<&ColumnData>,
    column: Option<ColumnRef>,
    kind: PlotKind,
    style: &mut PlotStyle,
) -> Vec<String> {
    let shown = ch.get(FLAGS).is_some_and(|f| f & SHOW != 0);
    let linked = ch.get(LINKED).is_some_and(|f| f & LINKED_BIT != 0);
    let format = number_format(data);
    let from = match column {
        Some(c) if linked && kind != PlotKind::Box => LabelFrom::Column(c),
        // Some column graphs show labels without the bit; all of those hold a number format,
        // but so do graphs without labels.
        _ if !shown
            && !format.is_empty()
            && matches!(
                kind,
                PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn | PlotKind::Box
            ) =>
        {
            return vec![
                "the plot has a number format for labels; whether Origin shows them is not read"
                    .to_string(),
            ];
        }
        _ if !shown => return Vec::new(),
        _ => match kind {
            PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn => LabelFrom::Y,
            // Columns and mean symbols of a box chart stand at the mean, which is what the
            // label says; a box is labelled where its column holds one value (the layout
            // decides, as the reader does not count them).
            PlotKind::Box if style.box_form != BoxForm::Data => LabelFrom::Y,
            // One file labels scatter points with their X value, and what says so is not
            // known.
            _ => {
                return vec![
                    "value labels of the plot are not drawn: whether they show X or Y is not read"
                        .to_string(),
                ];
            }
        },
    };
    let mut unread = Vec::new();
    let mut labels = PointLabels::new(from);
    let word = |at: usize| ch.get(at..at + 2).map_or([0; 2], |b| [b[0], b[1]]);
    labels.size = match u16::from_le_bytes(word(SIZE)) {
        n @ 1..=200 => f64::from(n),
        _ => USUAL_SIZE,
    };
    let font = u16::from_le_bytes(word(FONT));
    labels.font = crate::font::of_id(font);
    if font != 0 && labels.font.is_none() {
        unread.push(format!(
            "labels of the plot: their font (id {font:#06x}) is not known"
        ));
    }
    labels.rotation = i16::try_from(u16::from_le_bytes(word(ROTATION)) / 10 % 360).unwrap_or(0);
    labels.offset = (
        i16::from_le_bytes(word(OFFSET)),
        i16::from_le_bytes(word(OFFSET + 2)),
    );
    if labels.from == LabelFrom::Y {
        let decimals = match format {
            [b'.', d @ b'0'..=b'9'] => Some(d - b'0'),
            _ => None,
        };
        labels.decimals = decimals;
        if decimals.is_none() && !format.is_empty() {
            unread.push(format!(
                "labels of the plot: their number format `{}` is not read",
                String::from_utf8_lossy(format)
            ));
        } else if format.is_empty() && kind != PlotKind::Box && long_values(values) {
            unread.push(ALL_DECIMALS.to_string());
        }
    }
    if ch.get(LEADERS).is_some_and(|f| f & LEADERS_BIT != 0) {
        unread
            .push("labels of the plot: lines from them to their points are not drawn".to_string());
    }
    // Where a label stands before its offset, as the previews show: in the middle of a stacked
    // segment, beside a mean symbol, else on top of the column.
    labels.at = match (kind, style.box_form) {
        (PlotKind::StackedColumn, _) => LabelAt::Center,
        (PlotKind::Box, BoxForm::Mean | BoxForm::MeanSd | BoxForm::MeanSe) => LabelAt::Right,
        _ => LabelAt::Above,
    };
    // Thin segments of a stack have no room for theirs; Origin moves or hides such labels, which
    // is not read.
    labels.avoid_overlap = kind == PlotKind::StackedColumn;
    labels.color = ch
        .get(COLOUR..COLOUR + 4)
        .and_then(|c| match crate::graph::colour(c) {
            crate::graph::Colour::Rgb(c) => Some(c),
            crate::graph::Colour::Unresolved(_) => None,
        });
    style.labels = Some(labels);
    unread
}

/// Turns the labels off in a curve header copied for a plot that has none.
pub(crate) fn clear(header: &mut [u8]) {
    if let Some(f) = header.get_mut(FLAGS) {
        *f &= !SHOW;
    }
    if let Some(f) = header.get_mut(LINKED) {
        *f &= !LINKED_BIT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(flags: u8, linked: u8, rise: i16, colour: u8) -> Vec<u8> {
        let mut h = vec![0; 519];
        h[FLAGS] = flags;
        h[LINKED] = linked;
        h[SIZE] = 36;
        h[OFFSET + 2..OFFSET + 4].copy_from_slice(&rise.to_le_bytes());
        h[COLOUR] = colour;
        h
    }

    /// A data record with a style block that holds `format`.
    fn record(format: &str) -> Vec<u8> {
        let mut d = STYLE_BLOCK.to_vec();
        d.extend([0; 4]);
        d.extend(u32::try_from(format.len() + 1).unwrap().to_le_bytes());
        d.extend(format.bytes());
        d.push(0);
        d
    }

    #[test]
    fn values_columns_and_what_is_not_known() {
        let run = |h: &[u8], d: &[u8], c: Option<ColumnRef>, kind, s: &mut PlotStyle| {
            apply(h, d, None, c, kind, s)
        };
        let mut s = PlotStyle::default();
        let mut h = header(8, 0, -70, 1);
        h[ROTATION..ROTATION + 2].copy_from_slice(&900u16.to_le_bytes());
        h[FONT..FONT + 2].copy_from_slice(&0x45B3u16.to_le_bytes());
        let told = run(&h, &record(".1"), None, PlotKind::Column, &mut s);
        assert!(told.is_empty(), "{told:?}");
        let l = s.labels.take().unwrap();
        assert_eq!((l.from, l.at, l.size), (LabelFrom::Y, LabelAt::Above, 36.0));
        assert_eq!((l.offset, l.rotation, l.decimals), ((0, -70), 90, Some(1)));
        assert_eq!(l.font, Some(exodus_model::Font::TimesNewRoman));
        assert_eq!(l.color, exodus_model::indexed_color(1));

        // A format that is not a count of decimals, and values the column may round.
        let h = header(8, 0, 0, 0);
        assert_eq!(
            run(&h, &record("*3"), None, PlotKind::Column, &mut s).len(),
            1
        );
        let long = ColumnData::Numeric(vec![30.10106]);
        let told = apply(&h, &record(""), Some(&long), None, PlotKind::Column, &mut s);
        assert_eq!(told.len(), 1);
        s.labels = None;

        // A format without the bit: told, not drawn.
        let off = header(0, 0, 0, 0);
        assert_eq!(
            run(&off, &record(".0"), None, PlotKind::Column, &mut s).len(),
            1
        );
        assert!(s.labels.is_none());

        // Scatter: the bit is set, but X or Y is not known.
        assert_eq!(run(&h, &[], None, PlotKind::Scatter, &mut s).len(), 1);
        assert!(s.labels.is_none());

        // A label column shows only where the header links it.
        let c = ColumnRef::default();
        let linked = header(0, 0x10, 0, 0);
        run(&linked, &[], Some(c.clone()), PlotKind::Scatter, &mut s);
        assert_eq!(s.labels.take().unwrap().from, LabelFrom::Column(c.clone()));
        assert!(run(&off, &[], Some(c), PlotKind::Scatter, &mut s).is_empty());

        // A cut record holds no format.
        let whole = record(".0");
        for n in 0..whole.len() - 1 {
            assert!(number_format(&whole[..n]).is_empty());
        }

        let mut h = header(0x28, 0x13, 0, 0);
        clear(&mut h);
        assert_eq!((h[FLAGS], h[LINKED]), (0, 0x03));
    }

    #[test]
    fn names_are_bounded_by_their_length() {
        assert_eq!(
            column_name(b"x\x0c32|Book1_B@2\0").as_deref(),
            Some("Book1_B@2")
        );
        assert!(column_name(b"32|Book1_A").is_none());
        assert!(column_name(b"\xff32|Book1_A").is_none());
        assert!(column_name(b"\x0232|Book1_A").is_none());
    }
}
