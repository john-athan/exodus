//! The font of a text, an axis title or tick labels. It is a u16 in the record itself: at
//! 0x06 of a text's first block and at 0x17 of an axis's label record (2 or 4). The two
//! bytes in front of the rotation (text block 0x00, label record 0x11) go with it, except in
//! tick labels read from a dataset, which keep the dataset there. See
//! docs/format/graph-objects.md for the evidence.

use exodus_model::Font;

pub(crate) const TEXT_PAIR: usize = 0x00;
pub(crate) const TEXT_ID: usize = 0x06;
pub(crate) const LABEL_PAIR: usize = 0x11;
pub(crate) const LABEL_ID: usize = 0x17;

/// The known fonts: the id, and the other two bytes as most records hold them.
const KNOWN: [(Font, u16, u16); 2] = [
    (Font::TimesNewRoman, 0x45B3, 0x6E69),
    (Font::Arial, 0x2220, 0x6CE9),
];

/// The font an id names; `None` for the default (0) and for an id that is not known.
pub(crate) fn of_id(id: u16) -> Option<Font> {
    KNOWN.iter().find(|k| k.1 == id).map(|k| k.0)
}

/// The id stored in a record, when it names a font Exodus does not know.
pub(crate) fn unknown(record: &[u8], at: usize) -> Option<u16> {
    let id = id_at(record, at);
    (id != 0 && of_id(id).is_none()).then_some(id)
}

pub(crate) fn id_at(record: &[u8], at: usize) -> u16 {
    record
        .get(at..at + 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

/// The two values to store for a font: the id and its companion.
pub(crate) fn fields(font: Option<Font>) -> (u16, u16) {
    KNOWN
        .iter()
        .find(|k| Some(k.0) == font)
        .map_or((0, 0), |k| (k.1, k.2))
}

/// Writes a font into a text's first block.
pub(crate) fn set_text(block1: &mut [u8], font: Option<Font>) {
    if block1.len() >= TEXT_ID + 2 {
        let (id, pair) = fields(font);
        block1[TEXT_ID..TEXT_ID + 2].copy_from_slice(&id.to_le_bytes());
        block1[TEXT_PAIR..TEXT_PAIR + 2].copy_from_slice(&pair.to_le_bytes());
    }
}

/// Writes a font into an axis's label record; `plain` is a record of numbers, whose pair
/// bytes hold nothing else.
pub(crate) fn set_labels(record: &mut [u8], font: Option<Font>, plain: bool) {
    if record.len() >= LABEL_ID + 2 && id_at(record, LABEL_ID) != fields(font).0 {
        let (id, pair) = fields(font);
        record[LABEL_ID..LABEL_ID + 2].copy_from_slice(&id.to_le_bytes());
        if plain {
            record[LABEL_PAIR..LABEL_PAIR + 2].copy_from_slice(&pair.to_le_bytes());
        }
    }
}
