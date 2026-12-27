//! Column formulas (Origin's Set Column Values): an object of the worksheet layer, named for
//! its column (`docs/format/column-formula.md`).

use crate::codepage::CodePage;
use crate::records::{AnnotationRec, Block2};
use exodus_model::SetFormula;

/// Where the object's header holds its name, and how long the field is.
pub(crate) const NAME: usize = 0x46;
pub(crate) const NAME_LEN: usize = 41;
/// Header `u32`: the length of the text block.
pub(crate) const TEXT_LEN: usize = 0x23;
/// The `u16` at 2 of a column formula object; other worksheet objects hold other values
/// (dialog controls `0x5f23`).
const KIND: [u8; 2] = [6, 0];
/// A longer text is not read: no corpus formula and script come near it.
pub(crate) const MAX_TEXT: usize = 1 << 16;

/// The name in an object header, when it is a column formula object.
pub(crate) fn object_name(header: &[u8], cp: CodePage) -> Option<String> {
    if header.get(2..4) != Some(&KIND[..]) || header.len() <= NAME {
        return None;
    }
    let end = header.len().min(NAME + NAME_LEN);
    Some(cp.decode_cstr(&header[NAME..end]))
}

/// The record that holds the text: block 1, or block 2 where block 1 is empty (1 118 `.opju`
/// objects of the corpus).
pub(crate) fn text_record(a: &AnnotationRec) -> &[u8] {
    match &a.block2 {
        Block2::Data(b2) if a.block1.payload.is_empty() => &b2.payload,
        _ => &a.block1.payload,
    }
}

/// The formula of column `column` among a layer's objects, and the object's place.
pub(crate) fn find(
    objects: &[AnnotationRec],
    column: &str,
    cp: CodePage,
) -> Option<(usize, Option<SetFormula>)> {
    objects.iter().enumerate().find_map(|(k, a)| {
        if object_name(&a.header.payload, cp)? != column {
            return None;
        }
        let text = text_record(a);
        let formula = (text.len() <= MAX_TEXT)
            .then(|| SetFormula::parse(&cp.decode_cstr(text)))
            .flatten();
        Some((k, formula))
    })
}
