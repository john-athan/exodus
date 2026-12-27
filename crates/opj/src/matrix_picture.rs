//! The picture of an image matrix. A matrix window that shows an imported picture keeps it as a
//! PNG behind the name `LeadBitmap`, and its value block can be empty (one zero). See
//! `docs/format/matrix-images.md`.
//!
//! Only a PNG whose every chunk passes its CRC is returned, so a wrong unescape or a wrong
//! place gives nothing instead of a wrong picture.

use crate::codepage::CodePage;

/// The picture stored with one sheet of a matrix window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatrixPicture {
    pub window: String,
    /// The sheet (layer) of the window, from 0.
    pub sheet: usize,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

const MARK: &[u8] = b"LeadBitmap";
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The largest PNG taken out of a file.
const MAX_PNG: usize = 64 << 20;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The length of the PNG at the start of `d`, when its chunks run to `IEND` and each CRC
/// holds; with its width and height.
fn png_at(d: &[u8]) -> Option<(usize, u32, u32)> {
    if !d.starts_with(SIGNATURE) {
        return None;
    }
    let (mut at, mut size) = (SIGNATURE.len(), None);
    loop {
        let len = u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize;
        let body = d.get(at + 4..at.checked_add(8)?.checked_add(len)?)?;
        let crc = u32::from_be_bytes(d.get(at + 8 + len..at + 12 + len)?.try_into().ok()?);
        if crate::png::crc32(body) != crc {
            return None;
        }
        let kind = body.get(..4)?;
        if kind == b"IHDR" {
            let w = u32::from_be_bytes(body.get(4..8)?.try_into().ok()?);
            let h = u32::from_be_bytes(body.get(8..12)?.try_into().ok()?);
            size = Some((w, h));
        }
        at += 12 + len;
        if kind == b"IEND" {
            let (w, h) = size?;
            return Some((at, w, h));
        }
    }
}

/// Origin writes a PNG into a text record of an `.opj` with control bytes escaped: `\0` to `\9`
/// and `\A` to `\V` are 0 to 31, `\Z` is 0xFF and `\\` is a backslash.
fn unescape(text: &[u8]) -> Option<Vec<u8>> {
    const END: &[u8] = b"IEND\xaeB`\x82";
    let mut out = Vec::new();
    let mut bytes = text.iter().copied();
    while let Some(b) = bytes.next() {
        out.push(if b != b'\\' {
            b
        } else {
            match bytes.next()? {
                d @ b'0'..=b'9' => d - b'0',
                d @ b'A'..=b'V' => d - b'A' + 10,
                b'Z' => 0xFF,
                b'\\' => b'\\',
                _ => return None,
            }
        });
        if out.ends_with(END) {
            return Some(out);
        }
        if out.len() > MAX_PNG {
            return None;
        }
    }
    None
}

/// The `.opju` form after the mark: `04 03`, a varint length, `02`, then that many bytes: the
/// unpacked size in four bytes and one LZ4 block that unpacks to the PNG.
fn packed(d: &[u8]) -> Option<Vec<u8>> {
    let mut rest = d.strip_prefix(&[0x04, 0x03])?;
    let (mut len, mut shift) = (0usize, 0);
    loop {
        let (&b, tail) = rest.split_first()?;
        rest = tail;
        len |= usize::from(b & 0x7f) << shift;
        shift += 7;
        if b < 0x80 {
            break;
        }
        if shift > 28 {
            return None;
        }
    }
    let block = rest.strip_prefix(&[0x02])?.get(..len)?;
    let size = u32::from_le_bytes(block.get(..4)?.try_into().ok()?) as usize;
    if size > MAX_PNG {
        return None;
    }
    crate::opju_tree::lz4(block.get(4..)?, size, 0).ok()
}

/// The PNG after a `LeadBitmap` mark: in an LZ4 block or as it is in an `.opju`, escaped after
/// the `|length|number]}` that follows the mark in an `.opj`.
fn after_mark(d: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if let Some(png) = packed(d) {
        let (len, w, h) = png_at(&png)?;
        return (len == png.len()).then_some((png, w, h));
    }
    let near = &d[..d.len().min(64)];
    if let Some(at) = find(near, SIGNATURE) {
        let (len, w, h) = png_at(&d[at..])?;
        return (len <= MAX_PNG).then(|| (d[at..at + len].to_vec(), w, h));
    }
    let start = find(near, b"]}")? + 2;
    let png = unescape(&d[start..])?;
    let (len, w, h) = png_at(&png)?;
    (len == png.len()).then_some((png, w, h))
}

fn in_record(d: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let at = find(d, MARK)?;
    after_mark(&d[at + MARK.len()..])
}

/// The pictures of the matrix windows of `.opj` or `.opju` bytes; `matrices` are the names of
/// the matrix windows the reader found.
pub(crate) fn matrix_pictures(
    bytes: &[u8],
    matrices: &[String],
) -> crate::Result<Vec<MatrixPicture>> {
    let mut out = Vec::new();
    let is = |name: &str| matrices.iter().any(|m| m.eq_ignore_ascii_case(name));
    let mut push = |window: &str, sheet: usize, found: Option<(Vec<u8>, u32, u32)>| {
        if let Some((png, width, height)) = found {
            out.push(MatrixPicture {
                window: window.to_string(),
                sheet,
                width,
                height,
                png,
            });
        }
    };
    let name_of = |header: &[u8]| CodePage::Utf8.decode_cstr(header.get(2..27).unwrap_or_default());
    if crate::is_opju(bytes) {
        let opju = crate::opju::Opju::parse(bytes)?;
        for w in &opju.tree().windows {
            let name = name_of(&w.header.payload);
            if !is(&name) {
                continue;
            }
            // The mark is in one of the records of a layer's curve, unpacked by the reader.
            for (k, l) in w.layers.iter().enumerate() {
                let found = l
                    .curves
                    .iter()
                    .flat_map(|c| [&c.header, &c.storage, &c.data, &c.extra])
                    .find_map(|r| in_record(&r.payload));
                push(&name, k, found);
            }
        }
    } else {
        for w in &crate::read_records(bytes)?.windows {
            let name = name_of(&w.header.payload);
            if !is(&name) {
                continue;
            }
            for (k, l) in w.layers.iter().enumerate() {
                push(
                    &name,
                    k,
                    l.curves.iter().find_map(|c| in_record(&c.data.payload)),
                );
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        let body = [kind.as_slice(), data].concat();
        c.extend_from_slice(&body);
        c.extend_from_slice(&crate::png::crc32(&body).to_be_bytes());
        c
    }

    fn png() -> Vec<u8> {
        let head = [0, 0, 0, 2, 0, 0, 0, 1, 8, 0, 0, 0, 0];
        let data = [0x0d, 0x5c, 0xff, 0x01, 0x20];
        [
            SIGNATURE,
            &chunk(b"IHDR", &head),
            &chunk(b"IDAT", &data),
            &chunk(b"IEND", b""),
        ]
        .concat()
    }

    fn escape(d: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in d {
            match b {
                0..=9 => out.extend([b'\\', b'0' + b]),
                10..=31 => out.extend([b'\\', b'A' + b - 10]),
                0xFF => out.extend(*b"\\Z"),
                b'\\' => out.extend(*b"\\\\"),
                _ => out.push(b),
            }
        }
        out
    }

    // The same picture in the packed form: a token with the literal length, then the literals.
    #[test]
    fn a_packed_picture_is_unpacked() {
        let png = png();
        let mut block = Vec::new();
        block.extend((png.len() as u32).to_le_bytes());
        block.extend([0xF0, (png.len() - 15) as u8]);
        block.extend(&png);
        let mut d = vec![4, 3, block.len() as u8, 2];
        d.extend(&block);
        assert_eq!(after_mark(&d), Some((png, 2, 1)));
    }

    #[test]
    fn plain_and_escaped_pictures_are_the_same_bytes() {
        let png = png();
        let plain = [b"xx LeadBitmap\x04\x03".as_slice(), &png, b"S.png"].concat();
        assert_eq!(in_record(&plain), Some((png.clone(), 2, 1)));
        let text = [b"LeadBitmap|9|8]}".as_slice(), &escape(&png), b"@${"].concat();
        assert_eq!(in_record(&text), Some((png.clone(), 2, 1)));
        // One changed byte fails its CRC.
        let mut bad = plain.clone();
        let at = plain.len() - 30;
        bad[at] ^= 1;
        assert_eq!(in_record(&bad), None);
        assert_eq!(in_record(b"LeadBitmap"), None);
    }
}
