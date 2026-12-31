//! What a box chart draws, from the data record of its curve (`docs/format/plots.md`, "Box
//! charts"). The record is a row of blocks tagged `XX 11 11 11`: block `75` holds the box chart
//! settings, block `51` the drawing style every plot has.

use exodus_model::{BoxForm, BoxQuartiles, PlotStyle};

const SETTINGS: u8 = 0x75;
const STYLE: u8 = 0x51;

/// The block of `data` with tag `tag`, from its tag byte to the end of the record.
fn block(data: &[u8], tag: u8) -> Option<&[u8]> {
    let at = data.windows(4).position(|w| w == [tag, 0x11, 0x11, 0x11])?;
    data.get(at..)
}

/// The size of the percentile symbol list at the head of the settings block: `2c` in the older
/// form of the record, `60` and more in the newer.
fn symbol_list(settings: &[u8]) -> Option<u32> {
    let b = settings.get(8..12)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The range code and the type code, the first item after the symbol list: `01 00 00 00`, `00`,
/// a u32 item count and an item of length 2. Records with default settings have no item.
fn codes(settings: &[u8]) -> Option<(u8, u8)> {
    let size = usize::try_from(symbol_list(settings)?).ok()?;
    let head = settings.get(12..)?.get(size..)?.get(..15)?;
    (head[..5] == [1, 0, 0, 0, 0]
        && (2..=4).contains(&head[5])
        && head[6..9] == [0; 3]
        && head[9..13] == [2, 0, 0, 0])
    .then(|| (head[13], head[14]))
}

/// Bit 0x10 of the byte before `42 10 00` at 96 bytes into the style block. It is set where the
/// older form draws boxes and clear where it draws the mean and its standard error alone.
fn draws_box(data: &[u8]) -> bool {
    block(data, STYLE)
        .and_then(|b| b.get(96..100))
        .is_none_or(|b| b[1..] != [0x42, 0x10, 0x00] || b[0] & 0x10 != 0)
}

fn form(data: &[u8]) -> BoxForm {
    let settings = block(data, SETTINGS);
    match settings.and_then(codes) {
        Some((_, 3)) => BoxForm::Column,
        Some((0, 0)) => BoxForm::Data,
        Some((0x14, 0 | 8)) => BoxForm::MeanSd,
        // Range 1 with type 0 shows boxes with a mean mark (`17864264__carrier_Zenodo`
        // Graph65).
        Some((1, 0 | 8)) => BoxForm::Box,
        Some((_, 0 | 8)) => BoxForm::Mean,
        Some((5, 1)) => BoxForm::BoxSd,
        Some(_) => BoxForm::Box,
        // No item and the shortest symbol list is the older form. A record without the block
        // belongs to a plot that was not made as a box chart, and longer lists without an item
        // are outlined as a box is (`20412964__FIGURE 1` Graph1A).
        None if settings.and_then(symbol_list) == Some(0x2c) => {
            if draws_box(data) {
                BoxForm::Plain
            } else {
                BoxForm::MeanSe
            }
        }
        None => BoxForm::Box,
    }
}

/// Writes what the record says into `style`; returns what is still not read, to be warned.
pub(crate) fn apply(data: &[u8], style: &mut PlotStyle) -> Vec<&'static str> {
    style.box_form = form(data);
    let mut missing = Vec::new();
    // The percentile rule, 232 bytes into the style block: 1 in the two graphs of
    // `20328786__DATASET SOLMAT` whose previews follow "weighted average right", 0 where they
    // follow the default.
    match block(data, STYLE).and_then(|b| b.get(232)) {
        Some(1) => style.box_quartiles = BoxQuartiles::WeightedRight,
        Some(0) | None => {}
        Some(_) if matches!(style.box_form, BoxForm::Box | BoxForm::BoxSd) => {
            missing.push("box chart: its percentile rule is not known; taken as the default");
        }
        Some(_) => {}
    }
    // A column type with no fill shows no column: only the values are seen
    // (`22937353__AchE_docking` Graph34, fill `fc ff ff ff`).
    if style.box_form == BoxForm::Column && style.fill.is_none() {
        style.box_form = BoxForm::Data;
    }
    let settings = block(data, SETTINGS);
    // The flags after the four percentile symbols: bit 0x01 of the second byte joins the means.
    style.box_join = settings
        .and_then(|b| b.get(45))
        .is_some_and(|f| f & 0x01 != 0);
    // The join line's own dash code, at 56 in the longer form of the block: 2, Origin's dot, in
    // every graph of the corpus that joins means, and the previews show dotted joins
    // (`17948755__Data_and_Graphs` Figure7a). Its units are not scaled by the line width.
    if style.box_join
        && let Some(b) = settings.filter(|&b| symbol_list(b).is_some_and(|n| n >= 0x50))
        && let Some(&code) = b.get(56)
    {
        match crate::graph::dash_pattern(code) {
            Some(units) => style.dash = units.to_vec(),
            None => missing.push("box chart: the line style of the joined means is not known"),
        }
    }
    match style.box_form {
        BoxForm::Box | BoxForm::BoxSd | BoxForm::Plain => {
            // Origin marks the mean by default; `17864264__carrier_Zenodo` Graph54, range 2,
            // is the one box of the corpus whose preview has no mark.
            style.box_mean = settings.is_some_and(|b| codes(b).is_none_or(|(r, _)| r != 2));
            missing.push(if style.box_form == BoxForm::Plain {
                "box chart: its settings are in an older form; how far its whiskers reach and \
                 whether its values are drawn over the box are not read"
            } else {
                "box chart: whether its values are drawn over the box is not read"
            });
        }
        _ => {}
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record with a settings block (symbol list of `list` bytes, `item` = range and type)
    /// and a style block.
    fn record(list: u32, item: Option<(u8, u8)>, join: bool, style: u8, rule: u8) -> Vec<u8> {
        let mut d = vec![SETTINGS, 0x11, 0x11, 0x11, 0, 0, 0, 0];
        d.extend(list.to_le_bytes());
        d.resize(12 + list as usize, 0);
        d[45] = u8::from(join);
        if let Some((range, kind)) = item {
            d.extend([1, 0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, range, kind]);
        }
        let at = d.len();
        d.resize(at + 240, 0);
        d[at..at + 4].copy_from_slice(&[STYLE, 0x11, 0x11, 0x11]);
        d[at + 96..at + 100].copy_from_slice(&[style, 0x42, 0x10, 0x00]);
        d[at + 232] = rule;
        d
    }

    #[test]
    fn the_older_form_tells_a_box_from_an_interval() {
        let mut s = PlotStyle::default();
        let told = apply(&record(0x2c, None, true, 0x30, 0), &mut s);
        assert_eq!(s.box_form, BoxForm::Plain);
        assert!(s.box_join && s.box_mean);
        assert_eq!(told.len(), 1);
        let told = apply(&record(0x2c, None, false, 0x20, 0), &mut s);
        assert_eq!(s.box_form, BoxForm::MeanSe);
        assert!(!s.box_join && told.is_empty());
    }

    #[test]
    fn range_two_has_no_mean_mark_and_the_rule_is_read() {
        let mut s = PlotStyle::default();
        apply(&record(0x60, Some((2, 1)), false, 0x30, 1), &mut s);
        assert_eq!(s.box_form, BoxForm::Box);
        assert!(!s.box_mean);
        assert_eq!(s.box_quartiles, BoxQuartiles::WeightedRight);
        let told = apply(&record(0x60, Some((1, 1)), false, 0x30, 9), &mut s);
        assert!(s.box_mean);
        assert_eq!(told.len(), 2);
    }

    #[test]
    fn a_cut_record_is_not_read_past() {
        let mut s = PlotStyle::default();
        let whole = record(0x60, Some((0x14, 0)), true, 0x30, 0);
        for n in 0..whole.len() {
            apply(&whole[..n], &mut s);
        }
    }
}
