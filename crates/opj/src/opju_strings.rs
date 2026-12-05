//! The string set of a codec 04 column: the texts its cells point at.
//!
//! It sits in the first record after the value blob, an attribute tree that also holds
//! `SYSTEM`, `FitCurve` or `_Storage_Cell_Ref_Data_` nodes. The node is the name
//! `_MSER_STRINGS_PSET` (with its length varint), then `05 01 <varint c> 00 <u32 d>` and an
//! LZ4 block of `c - 4` bytes that expands to `d`: 16 bytes whose meaning is not known,
//! `u32 n`, `u32 count`, then `n` bytes of `count` NUL-ended strings. Proven on
//! `10056580__Gtf2b_..._truncated_and_fit.opju` `Book1_B@4` (one string, `Bigaussian`) and
//! `11043571__Figure_3.opju` `Book1_A@2` (`1 min`, `27 min`, `35 min`, `60 min`, `24 hrs` at
//! indices 1, 7, 14, 21, 28), and `11181663__LocakThickness.opju` `Table1_A` (six
//! `cell://` links, `c` = 136 written `88 01`).

use crate::blob::varint;
use crate::opju_tree::{Rec, lz4};

const NAME: &[u8] = b"_MSER_STRINGS_PSET";
/// Bytes before the string region in the expanded node.
const HEAD: usize = 16;

/// The strings region of the first record holding a string set, or `None`.
pub(crate) fn string_set(records: &[Rec]) -> Option<Vec<u8>> {
    records.iter().find_map(|r| parse(&r.payload))
}

fn parse(p: &[u8]) -> Option<Vec<u8>> {
    let at = p.windows(NAME.len()).position(|w| w == NAME)? + NAME.len();
    if p.get(at..at + 2)? != [0x05, 0x01] {
        return None;
    }
    let (c, q) = varint(p, at + 2)?;
    let h = p.get(q..q + 5)?;
    if h[0] != 0 {
        return None;
    }
    let d = u32::from_le_bytes([h[1], h[2], h[3], h[4]]) as usize;
    // `c` counts `d` and the block.
    let c = usize::try_from(c).ok()?.checked_sub(4)?;
    let src = p.get(q + 5..(q + 5).checked_add(c)?)?;
    // `lz4` refuses a size the input cannot hold before it allocates.
    let out = lz4(src, d, 0).ok()?;
    let n = u32::from_le_bytes(out.get(HEAD..HEAD + 4)?.try_into().ok()?) as usize;
    let count = u32::from_le_bytes(out.get(HEAD + 4..HEAD + 8)?.try_into().ok()?) as usize;
    let strings = out.get(HEAD + 8..(HEAD + 8).checked_add(n)?)?;
    // `count` strings, each ended by NUL, must fit the region.
    if strings.iter().filter(|&&b| b == 0).count() < count {
        return None;
    }
    Some(strings.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opju_tree::Frame;

    fn node(strings: &[u8], count: u32) -> Vec<u8> {
        // The LZ4 block stores everything as literals: a token of 15 + extra length.
        let mut plain = vec![0u8; HEAD];
        plain.extend((strings.len() as u32).to_le_bytes());
        plain.extend(count.to_le_bytes());
        plain.extend(strings);
        let mut block = vec![0xF0];
        let mut extra = plain.len() - 15;
        while extra >= 255 {
            block.push(255);
            extra -= 255;
        }
        block.push(extra as u8);
        block.extend(&plain);
        let mut p = vec![0x23];
        p.extend(NAME);
        p.extend([0x05, 0x01]);
        let mut c = block.len() + 4;
        while c >= 0x80 {
            p.push((c as u8) | 0x80);
            c >>= 7;
        }
        p.push(c as u8);
        p.push(0);
        p.extend((plain.len() as u32).to_le_bytes());
        p.extend(block);
        p
    }

    fn rec(payload: Vec<u8>) -> Rec {
        Rec {
            offset: 0,
            frame: Frame::Raw,
            payload,
            end: 0,
        }
    }

    #[test]
    fn reads_the_strings() {
        let s = string_set(&[rec(node(b"1 min\x0027 min\x00", 2))]).unwrap();
        assert_eq!(s, b"1 min\x0027 min\x00");
    }

    #[test]
    fn reads_a_set_whose_length_takes_two_bytes() {
        let long: Vec<u8> = b"cell://[Book1]nlfitpeaks1!Notes.Model.row_label\x00".repeat(4);
        assert_eq!(string_set(&[rec(node(&long, 4))]).unwrap(), long);
    }

    #[test]
    fn refuses_a_count_the_region_cannot_hold() {
        assert!(string_set(&[rec(node(b"a\x00b\x00", 3))]).is_none());
    }

    #[test]
    fn refuses_a_size_the_block_cannot_make() {
        let mut p = node(b"a\x00", 1);
        let at = NAME.len() + 1 + 2 + 1 + 1;
        p[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(string_set(&[rec(p)]).is_none());
    }
}
