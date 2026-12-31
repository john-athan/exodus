//! The gradient of a filled column or box, from its curve header (`docs/format/plots.md`,
//! "Gradient fills").

use exodus_model::PlotKind;

/// The kind of gradient: 0x20 is Origin's one-colour gradient from top to bottom.
const MODE: usize = 0xC8;
const ONE_COLOUR: u8 = 0x20;
/// The lightness in percent of the colour at the bottom.
const LIGHTNESS: usize = 0xDA;

/// The lightness of the gradient's second colour, and what is not read.
pub(crate) fn read(header: &[u8], kind: PlotKind) -> (Option<u8>, Option<&'static str>) {
    if !matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn | PlotKind::Box
    ) {
        return (None, None);
    }
    let (Some(&mode), Some(&lightness)) = (header.get(MODE), header.get(LIGHTNESS)) else {
        return (None, None);
    };
    match mode {
        0 => (None, None),
        // Which way the gradient of a horizontal bar runs has not been seen.
        ONE_COLOUR if kind != PlotKind::Bar && lightness <= 100 => (Some(lightness), None),
        _ => (
            None,
            Some("colour gradient of the fill: its direction or second colour is not read"),
        ),
    }
}

/// A new plot's header takes no gradient from the plot it is copied from.
pub(crate) fn clear(header: &mut [u8]) {
    if let Some(mode) = header.get_mut(MODE) {
        *mode = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_colour_is_read_and_other_modes_are_told() {
        let mut h = vec![0u8; 0x100];
        assert_eq!(read(&h, PlotKind::Column), (None, None));
        h[MODE] = ONE_COLOUR;
        h[LIGHTNESS] = 63;
        assert_eq!(read(&h, PlotKind::Column).0, Some(63));
        assert!(read(&h, PlotKind::Bar).1.is_some());
        h[MODE] = 0x28;
        assert!(read(&h, PlotKind::Box).1.is_some());
        assert_eq!(read(&h, PlotKind::Line), (None, None));
        assert_eq!(read(&h[..MODE], PlotKind::Column), (None, None));
        clear(&mut h);
        assert_eq!(h[MODE], 0);
    }
}
