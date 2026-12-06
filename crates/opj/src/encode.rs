//! Encoders for what an `.opju` edit writes: value blobs, token-coded records, and the
//! checksum of a dataset's data record. Each mirrors a decoder in this crate, and each rule
//! follows what Origin itself writes (see `docs/format/opju.md`, "Writing").
//!
//! Nothing here reads a file, so nothing here needs a bound on a size taken from one; the
//! callers bound what they encode.

use crate::blob::{CODE_MISSING, CODE_ZERO, Stored};
use crate::fpc;
use ordinate_model::MISSING;

/// FPC table level Origin writes in every corpus file.
pub const FPC_LEVEL: u8 = 12;
/// A run of this many equal cells or more is stored once and repeated.
pub const MIN_REPEAT: usize = 4;
/// A group of this many cells of one kind or more is one segment; shorter groups are single
/// items, one per cell.
pub const MIN_SEGMENT: usize = 4;
/// The two bytes after the last item of a text and numeric column.
pub const END_MARK: [u8; 2] = [0xCE, 0xFA];

/// Appends `v` as a varint (7 bits per byte, low first).
pub fn put_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// One value code: `0x64` for `+0.0`, `0x65` for the missing value, else `9n + 8` and the top
/// `n` bytes of the double, `n` as small as the zero low bytes allow.
pub fn value_code(v: f64, out: &mut Vec<u8>) {
    let bits = v.to_bits();
    if bits == MISSING.to_bits() {
        out.push(CODE_MISSING);
        return;
    }
    if bits == 0 {
        out.push(CODE_ZERO);
        return;
    }
    let le = bits.to_le_bytes();
    let n = 8 - (bits.trailing_zeros() / 8) as usize;
    out.push((9 * n + 8) as u8);
    out.extend_from_slice(&le[8 - n..]);
}

/// A stored piece in front of a repeat is never shorter than this: Origin takes the missing
/// cells from the start of the repeat, or stores the whole run when the repeat would fall
/// below [`MIN_REPEAT`].
pub const MIN_STORED: usize = 3;

/// Splits a segment's cells into runs as Origin does: `(start, end, repeated)`. A maximal run
/// of [`MIN_REPEAT`] or more equal cells is repeated, unless taking the cells the stored piece
/// before it lacks ([`MIN_STORED`]) leaves fewer than that; the rest is stored, except a
/// stored piece of exactly two equal cells, which is a repeat of two. Three equal cells that end
/// the segment right after a repeat (or start it) are a repeat of three: Origin writes `06` and
/// one value code there (31 blobs of the corpus, e.g. `R4 R3 ce fa` in
/// `15275780__24_07_05_Exp3_300mV.opju` `iCO_B@3`).
fn split_runs<T>(cells: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < cells.len() {
        let mut j = i + 1;
        while j < cells.len() && same(&cells[j], &cells[i]) {
            j += 1;
        }
        let stored = i - start;
        let need = if stored == 0 {
            0
        } else {
            MIN_STORED.saturating_sub(stored)
        };
        let last_three = j == cells.len() && stored == 0 && j - i == 3;
        if j - i >= MIN_REPEAT + need || last_three {
            if i + need > start {
                out.push((start, i + need, false));
            }
            out.push((i + need, j, true));
            start = j;
        }
        i = j;
    }
    if start < cells.len() {
        out.push((start, cells.len(), false));
    }
    // A stored piece of two equal cells is a repeat of two (`R6(13) R2(12)` in
    // `13959907__NF_GapRadDam_Data.opju`); three equal cells stay stored.
    for r in &mut out {
        let (a, b, _) = *r;
        if b - a == 2 && same(&cells[a + 1], &cells[a]) {
            r.2 = true;
        }
    }
    out
}

/// The runs of a kind 0 segment ([`split_runs`]): a repeat is one value code, a stored piece
/// of one cell a value code, a longer one an FPC piece at [`FPC_LEVEL`].
pub fn number_runs(vals: &[f64], out: &mut Vec<u8>) {
    for (a, b, repeated) in split_runs(vals, |x, y| x.to_bits() == y.to_bits()) {
        let m = (b - a) as u64;
        if repeated {
            put_varint(2 * m, out);
            value_code(vals[a], out);
        } else if m == 1 {
            put_varint(1, out);
            value_code(vals[a], out);
        } else {
            put_varint(2 * m - 1, out);
            out.push(FPC_LEVEL);
            out.extend(fpc::encode(&vals[a..b], FPC_LEVEL));
        }
    }
}

fn put_text(s: &[u8], out: &mut Vec<u8>) {
    put_varint(s.len() as u64, out);
    out.extend_from_slice(s);
}

/// The runs of a kind 1 segment ([`split_runs`]): a repeat is one text, a stored piece its
/// texts one by one. An empty text is an empty cell.
pub fn text_runs(texts: &[&[u8]], out: &mut Vec<u8>) {
    for (a, b, repeated) in split_runs(texts, |x, y| x == y) {
        let m = (b - a) as u64;
        if repeated {
            put_varint(2 * m, out);
            put_text(texts[a], out);
        } else {
            put_varint(2 * m - 1, out);
            for t in &texts[a..b] {
                put_text(t, out);
            }
        }
    }
}

fn text_of(c: &Stored) -> &[u8] {
    match c {
        Stored::Text(s) => s.as_bytes(),
        _ => &[],
    }
}

/// A text and numeric column (`Layout::Items`): `05 <rows>`, then per group of cells of one
/// kind (numbers; texts and empty cells) either one segment (groups of [`MIN_SEGMENT`] or
/// more) or one single item per cell, then `ce fa`.
pub fn items_blob(cells: &[Stored]) -> Vec<u8> {
    items_blob_as(cells, 0)
}

/// [`items_blob`] whose number segments are of `number_kind`: 0, or 3 for the dates of a date
/// column (see `blob::NumberForms`).
pub fn items_blob_as(cells: &[Stored], number_kind: u8) -> Vec<u8> {
    let mut out = vec![0x05];
    put_varint(cells.len() as u64, &mut out);
    let is_num = |c: &Stored| matches!(c, Stored::Num(_));
    let mut i = 0;
    while i < cells.len() {
        let num = is_num(&cells[i]);
        let mut j = i + 1;
        while j < cells.len() && is_num(&cells[j]) == num {
            j += 1;
        }
        let group = &cells[i..j];
        if group.len() < MIN_SEGMENT {
            for c in group {
                match c {
                    Stored::Num(v) => {
                        out.extend([0x00, 0x00]);
                        value_code(*v, &mut out);
                    }
                    _ => {
                        out.extend([0x01, 0x00]);
                        put_text(text_of(c), &mut out);
                    }
                }
            }
        } else {
            out.extend([0xFF, 0xFF]);
            put_varint(group.len() as u64, &mut out);
            if num {
                out.push(number_kind);
                let vals: Vec<f64> = group
                    .iter()
                    .map(|c| match c {
                        Stored::Num(v) => *v,
                        _ => MISSING,
                    })
                    .collect();
                number_runs(&vals, &mut out);
            } else {
                out.push(1);
                let texts: Vec<&[u8]> = group.iter().map(text_of).collect();
                text_runs(&texts, &mut out);
            }
        }
        i = j;
    }
    out.extend(END_MARK);
    out
}

/// A numeric column without items (`Layout::Numbers`): `05 <rows>` and the runs of one kind 0
/// segment over all rows, no end mark.
pub fn numbers_blob(vals: &[f64]) -> Vec<u8> {
    let mut out = vec![0x05];
    put_varint(vals.len() as u64, &mut out);
    number_runs(vals, &mut out);
    out
}

/// A text column without items (`Layout::Texts`): `05 <rows>` and every row
/// `<varint len> <bytes>`, no end mark.
pub fn texts_blob(texts: &[&str]) -> Vec<u8> {
    let mut out = vec![0x05];
    put_varint(texts.len() as u64, &mut out);
    for t in texts {
        put_text(t.as_bytes(), &mut out);
    }
    out
}

/// The checksum in the last 8 bytes of a dataset's data record: the blob read as little-endian
/// `u32` words (the last one padded with zero bytes), `s1` their sum and `s2` the sum of every
/// running `s1`, both modulo 2^32, written `s1`, `s2`.
pub fn checksum(blob: &[u8]) -> [u8; 8] {
    let (mut s1, mut s2) = (0u32, 0u32);
    for w in blob.chunks(4) {
        let mut b = [0u8; 4];
        b[..w.len()].copy_from_slice(w);
        s1 = s1.wrapping_add(u32::from_le_bytes(b));
        s2 = s2.wrapping_add(s1);
    }
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&s1.to_le_bytes());
    out[4..].copy_from_slice(&s2.to_le_bytes());
    out
}

/// The data record of a dataset whose blob length is known: `u64 24`, `u64` blob length,
/// [`checksum`].
pub fn trailer(blob: &[u8]) -> [u8; 24] {
    let mut t = [0u8; 24];
    t[..8].copy_from_slice(&24u64.to_le_bytes());
    t[8..16].copy_from_slice(&(blob.len() as u64).to_le_bytes());
    t[16..].copy_from_slice(&checksum(blob));
    t
}

/// Longest zero or repeat run one token carries.
const MAX_RUN: usize = 66;
/// Longest literal run one token carries.
const MAX_LITERALS: usize = 127;

/// Token bytes for `data`: a run of 3 or more equal bytes is one token (`0x80 | n - 3` for
/// zeros, `0xC0 | n - 3` and the byte for any other), every other stretch literal runs of at
/// most 127 bytes.
pub fn tokens(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 64 + 2);
    let mut lit = 0;
    let flush = |from: usize, to: usize, out: &mut Vec<u8>| {
        for chunk in data[from..to].chunks(MAX_LITERALS) {
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
    };
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut j = i + 1;
        while j < data.len() && data[j] == b && j - i < MAX_RUN {
            j += 1;
        }
        if j - i >= 3 {
            flush(lit, i, &mut out);
            let n = (j - i - 3) as u8;
            if b == 0 {
                out.push(0x80 | n);
            } else {
                out.extend([0xC0 | n, b]);
            }
            lit = j;
        }
        i = if j - i >= 3 { j } else { i + 1 };
    }
    flush(lit, data.len(), &mut out);
    out
}

/// Literal tokens only: every byte as it is, in runs of at most 127.
pub fn literal_tokens(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / MAX_LITERALS + 1);
    for chunk in data.chunks(MAX_LITERALS) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out
}

/// A token record: `80 <varint n>` and `n` token bytes.
pub fn token_record(payload: &[u8]) -> Vec<u8> {
    let t = tokens(payload);
    let mut out = vec![0x80];
    put_varint(t.len() as u64, &mut out);
    out.extend(t);
    out
}

/// A raw record: `<varint n> <n bytes> 0a`, or the empty record `00`.
pub fn raw_record(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 11);
    put_varint(payload.len() as u64, &mut out);
    if !payload.is_empty() {
        out.extend_from_slice(payload);
        out.push(b'\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blob::{Layout, MAX_FILE_BYTES, decode_stored};
    use crate::opju_tree::tokens as expand;

    fn round(cells: Vec<Stored>) {
        let b = items_blob(&cells);
        let (back, used) =
            decode_stored(&b, cells.len() as u32, MAX_FILE_BYTES, Layout::Items).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(back, cells);
    }

    #[test]
    fn items_round_trip() {
        round(vec![]);
        round(vec![Stored::Num(1.5)]);
        round(vec![
            Stored::Empty,
            Stored::Text("a".into()),
            Stored::Num(MISSING),
        ]);
        let mut v: Vec<Stored> = (0..100).map(|i| Stored::Num(i as f64 * 0.1)).collect();
        v.extend(std::iter::repeat_n(Stored::Num(4095.0), 9));
        v.extend(std::iter::repeat_n(Stored::Empty, 30));
        v.push(Stored::Text("2\u{3b8}".into()));
        v.extend([Stored::Num(-0.0), Stored::Num(0.0), Stored::Num(f64::NAN)]);
        v.extend(std::iter::repeat_n(Stored::Text("x".into()), 5));
        round(v);
    }

    #[test]
    fn three_equal_cells_after_a_repeat_end_the_segment_as_a_repeat() {
        // `22828403__Solubility Data.opju` `Book1BAAHALA_G@5`: R5 and R3, as Origin wrote it.
        let (a, b) = (
            f64::from_bits(0x3F50_624D_D2F1_A9FC),
            f64::from_bits(0x3F84_7AE1_47AE_147B),
        );
        let mut cells = vec![Stored::Num(a); 5];
        cells.extend(vec![Stored::Num(b); 3]);
        let mut want = vec![0x05, 0x08, 0xFF, 0xFF, 0x08, 0x00, 0x0A, 0x50];
        want.extend(a.to_bits().to_le_bytes());
        want.extend([0x06, 0x50]);
        want.extend(b.to_bits().to_le_bytes());
        want.extend(END_MARK);
        assert_eq!(items_blob(&cells), want);
        // Three equal cells after stored ones stay stored.
        let mut cells = vec![Stored::Num(1.0), Stored::Num(2.0), Stored::Num(3.0)];
        cells.extend(vec![Stored::Num(b); 3]);
        let blob = items_blob(&cells);
        assert_eq!(blob[6], 11, "one stored piece of six cells: {blob:02x?}");
    }

    #[test]
    fn value_codes_take_the_fewest_bytes() {
        let code = |v: f64| {
            let mut o = Vec::new();
            value_code(v, &mut o);
            o
        };
        assert_eq!(code(0.0), [CODE_ZERO]);
        assert_eq!(code(MISSING), [CODE_MISSING]);
        assert_eq!(code(4095.0), [0x23, 0xFE, 0xAF, 0x40]);
        assert_eq!(code(1.0), [0x1A, 0xF0, 0x3F]);
        assert_eq!(code(-0.0), [0x11, 0x80]);
        assert_eq!(code(0.085).len(), 9);
    }

    #[test]
    fn numbers_and_texts_without_items() {
        let v = [1.5, 2.5, MISSING, MISSING, MISSING, MISSING];
        let b = numbers_blob(&v);
        let (back, used) = decode_stored(&b, 6, MAX_FILE_BYTES, Layout::Numbers).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(back, v.map(Stored::Num));
        let t = ["500 \u{b0}C", "", "x"];
        let b = texts_blob(&t);
        let (back, _) = decode_stored(&b, 3, MAX_FILE_BYTES, Layout::Texts).unwrap();
        assert_eq!(
            back,
            [
                Stored::Text(t[0].into()),
                Stored::Empty,
                Stored::Text("x".into())
            ]
        );
    }

    #[test]
    fn checksum_of_a_blob_origin_wrote() {
        // 11 empty cells: `05 0b ff ff 0b 01 16 00 ce fa`, trailer `de 06 16 00 f3 1d 2a 00`
        // (`10056580__Gtf2b_..._truncated_and_fit.opju`).
        let b = [0x05, 0x0B, 0xFF, 0xFF, 0x0B, 0x01, 0x16, 0x00, 0xCE, 0xFA];
        assert_eq!(
            checksum(&b),
            [0xDE, 0x06, 0x16, 0x00, 0xF3, 0x1D, 0x2A, 0x00]
        );
        assert_eq!(
            items_blob(&vec![Stored::Empty; 11]),
            b,
            "the same blob as Origin's"
        );
    }

    #[test]
    fn tokens_expand_to_their_input() {
        let mut data = b"Wavelength\r\n\n\n\nx".to_vec();
        data.extend([0u8; 200]);
        data.extend([7u8; 70]);
        data.extend((0..=255u8).cycle().take(400));
        for enc in [tokens(&data), literal_tokens(&data)] {
            assert_eq!(expand(&enc, 0).unwrap(), data);
        }
        assert_eq!(tokens(&[0, 0, 0]), [0x80]);
        assert_eq!(tokens(b"aaab"), [0xC0, b'a', 1, b'b']);
        assert!(tokens(&[]).is_empty());
    }
}
