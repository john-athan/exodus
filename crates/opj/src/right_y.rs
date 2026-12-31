//! What a layer of an `.opju` keeps in the `_cart_object` property of its extra record: the
//! panel columns of a trellis plot, and its own right Y axis, Origin 2023's two Y axes in one
//! layer (`docs/format/axis.md`, "Right Y axis in one layer"). A plot is marked as drawn against it
//! by bit 0x10 of byte 0x17B of its curve data; the axis's range and step are serialised in
//! the `_cart_object` property of the layer's extra record, `.opju` only.

/// Where the curve data record says which Y axis the plot is drawn against.
pub(crate) const PLOT_AT: usize = 0x17B;
pub(crate) const PLOT_BIT: u8 = 0x10;

/// The object holds a few hundred bytes to a few thousand; the size in the file is not
/// trusted beyond this.
const MAX_OBJECT: usize = 1 << 20;

/// The `_cart_object` property of a layer's extra record, expanded.
fn object(extra: &[u8]) -> Option<Vec<u8>> {
    const NAME: &[u8] = b"_cart_object";
    let mut p = extra.windows(NAME.len()).position(|w| w == NAME)? + NAME.len();
    // `05 01`, the compressed length as a varint, 0, the expanded size, an LZ4 block.
    p += 2;
    let (mut packed, mut shift) = (0usize, 0);
    loop {
        let b = *extra.get(p)?;
        p += 1;
        packed |= usize::from(b & 0x7F) << shift;
        shift += 7;
        if b < 0x80 {
            break;
        }
        if shift > 21 {
            return None;
        }
    }
    p += 1;
    let size = u32::from_le_bytes(extra.get(p..p + 4)?.try_into().ok()?) as usize;
    if size > MAX_OBJECT {
        return None;
    }
    let block = extra.get(p + 4..p + packed)?;
    crate::opju_tree::lz4(block, size, p).ok()
}

/// From, to and major step of the right Y axis, when the layer stores one.
pub(crate) fn range(extra: &[u8]) -> Option<[f64; 3]> {
    scale_in(&object(extra)?)
}

/// The columns a trellis plot splits its layer into panels by: in the object each is a length
/// byte and the dataset's name (`18760052__thesis.opju` Graph23: `Book1_B`, `Book1_C`).
pub(crate) fn panel_columns(extra: &[u8]) -> Vec<String> {
    let Some(b) = object(extra) else {
        return Vec::new();
    };
    let named = |p: usize| {
        let name = b.get(p + 2..p + 2 + usize::from(*b.get(p + 1)?))?;
        let name = std::str::from_utf8(name).ok().filter(|_| b[p] == 1)?;
        let (book, column) = name.rsplit_once('_')?;
        let column = column.split('@').next()?;
        (book.starts_with(|c: char| c.is_ascii_alphabetic())
            && book.chars().all(|c| c.is_ascii_alphanumeric())
            && (1..=2).contains(&column.len())
            && column.bytes().all(|c| c.is_ascii_uppercase()))
        .then(|| name.to_string())
    };
    (0..b.len()).filter_map(named).collect()
}

/// One number of the object: a tag of 8 + 9n and then the n highest bytes of the f64, the
/// lower ones being zero; 0x64 stands for a zero From.
fn number(b: &[u8], at: usize) -> Option<(f64, usize)> {
    let tag = *b.get(at)?;
    if tag == 0x64 {
        return Some((0.0, at + 1));
    }
    let n = usize::from(tag.checked_sub(8)?);
    if n % 9 != 0 || n > 72 {
        return None;
    }
    let n = n / 9;
    let mut v = [0u8; 8];
    v[8 - n..].copy_from_slice(b.get(at + 1..at + 1 + n)?);
    Some((f64::from_le_bytes(v), at + 1 + n))
}

/// The scale stands between a 0 byte and `00 01`, with a property tag 0x13 a few bytes on.
/// The object's layout around it is not decoded, so all three numbers have to make an axis.
fn scale_in(b: &[u8]) -> Option<[f64; 3]> {
    (0..b.len()).filter(|&p| b[p] == 0).find_map(|p| {
        let (from, at) = number(b, p + 1)?;
        let (to, at) = number(b, at)?;
        let (step, at) = number(b, at)?;
        let ends = b.get(at..at + 8)?;
        let axis = from.is_finite()
            && to.is_finite()
            && step.is_finite()
            && from != to
            && step.abs() > 1e-300
            && ((to - from) / step).abs() <= 1000.0;
        (axis && ends[0] == 0 && ends[1] == 1 && ends[3..].contains(&0x13))
            .then_some([from, to, step])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_is_read_from_its_bytes() {
        // -8 to 10 by 2 (`23257341__D3.opju` Graph1), and a From left out as zero.
        let b = [
            0, 0x1A, 0x20, 0xC0, 0x1A, 0x24, 0x40, 0x11, 0x40, 0, 1, 0x0A, 0xFF, 0x13, 0, 0, 0,
        ];
        assert_eq!(scale_in(&b), Some([-8.0, 10.0, 2.0]));
        let b = [
            0, 0x64, 0x23, 0xC0, 0x72, 0x40, 0x1A, 0x49, 0x40, 0, 1, 7, 0x13, 0, 0, 0, 0,
        ];
        assert_eq!(scale_in(&b), Some([0.0, 300.0, 50.0]));
    }

    #[test]
    fn other_bytes_are_no_scale() {
        assert_eq!(range(b"no object here"), None);
        assert_eq!(
            range(b"_cart_object\x05\x01\xff\xff\xff\xff\xff\xff\xff\xff"),
            None
        );
        assert_eq!(scale_in(&[0; 64]), None);
    }
}
