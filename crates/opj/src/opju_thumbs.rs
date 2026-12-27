//! The thumbnail Origin draws of each window: the raw tail record that closes every `.opju`
//! window holds a 24-byte head and then one plain PNG, signature to `IEND` (200 px wide in
//! `13959907__NF_GapRadDam_Data.opju`). See `docs/format/opju.md`.

use crate::codepage::CodePage;
use crate::opju_tree::Tree;

/// The PNG signature.
const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
/// At most this many thumbnails are returned (one per window; the corpus's largest file has
/// a few hundred windows).
pub const MAX_THUMBNAILS: usize = 10_000;

/// The end of the PNG that starts at `d[p]`: its chunks are walked to `IEND`, and every chunk
/// length is checked against the bytes left, so a bad length ends the walk instead of
/// reaching past the record.
fn png_end(d: &[u8], p: usize) -> Option<usize> {
    if d.get(p..p + 8)? != SIG {
        return None;
    }
    let mut q = p + 8;
    loop {
        let head = d.get(q..q + 8)?;
        let len = usize::try_from(u32::from_be_bytes(head[..4].try_into().ok()?)).ok()?;
        let kind = &head[4..8];
        if !kind.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        // length, type, data, CRC
        let end = q.checked_add(12)?.checked_add(len)?;
        if end > d.len() {
            return None;
        }
        q = end;
        if kind == b"IEND" {
            return Some(q);
        }
    }
}

/// The PNG in one window tail record: it starts at the first signature and must end inside
/// the record.
pub(crate) fn png_in(tail: &[u8]) -> Option<&[u8]> {
    let at = tail.windows(SIG.len()).position(|w| w == SIG)?;
    let end = png_end(tail, at)?;
    Some(&tail[at..end])
}

/// The PNG of every window of the tree by its index (`None` where the tail holds none), at
/// most [`MAX_THUMBNAILS`] windows.
pub(crate) fn by_window(t: &Tree) -> Vec<Option<Vec<u8>>> {
    t.windows
        .iter()
        .take(MAX_THUMBNAILS)
        .map(|w| png_in(&w.tail.payload).map(<[u8]>::to_vec))
        .collect()
}

/// `(window name, PNG bytes)` for every window whose tail holds a thumbnail, in file order.
pub(crate) fn thumbnails(t: &Tree) -> Vec<(String, Vec<u8>)> {
    t.windows
        .iter()
        .filter_map(|w| {
            let png = png_in(&w.tail.payload)?;
            let name = CodePage::Utf8.decode_cstr(w.header.payload.get(2..27).unwrap_or_default());
            Some((name, png.to_vec()))
        })
        .take(MAX_THUMBNAILS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(kind);
        c.extend_from_slice(data);
        c.extend_from_slice(&[0; 4]);
        c
    }

    fn png() -> Vec<u8> {
        let mut p = SIG.to_vec();
        p.extend(chunk(b"IHDR", &[0; 13]));
        p.extend(chunk(b"IEND", &[]));
        p
    }

    #[test]
    fn the_png_after_the_head_is_found_to_iend() {
        let mut tail = vec![7u8; 24];
        tail.extend(png());
        tail.extend_from_slice(b"after");
        assert_eq!(png_in(&tail), Some(&png()[..]));
    }

    #[test]
    fn a_chunk_longer_than_the_record_is_refused() {
        let mut tail = vec![0u8; 24];
        tail.extend_from_slice(SIG);
        tail.extend_from_slice(&u32::MAX.to_be_bytes());
        tail.extend_from_slice(b"IDAT");
        tail.extend_from_slice(&[0; 32]);
        assert_eq!(png_in(&tail), None);
    }

    #[test]
    fn at_most_the_cap_is_returned() {
        use crate::opju_tree::{Frame, Rec, WindowNode};
        let rec = |payload: Vec<u8>| Rec {
            offset: 0,
            frame: Frame::Raw,
            payload,
            end: 0,
        };
        let mut tail = vec![0u8; 24];
        tail.extend(png());
        let mut header = b"\0\0Graph1".to_vec();
        header.resize(30, 0);
        let w = WindowNode {
            header: rec(header),
            label: Vec::new(),
            storage: rec(Vec::new()),
            extra: rec(Vec::new()),
            layers: Vec::new(),
            tail: rec(tail),
        };
        let t = Tree {
            size_at: 0,
            windows: vec![w; MAX_THUMBNAILS + 3],
            ..Tree::default()
        };
        let th = thumbnails(&t);
        assert_eq!(th.len(), MAX_THUMBNAILS);
        assert_eq!(th[0].0, "Graph1");
    }

    #[test]
    fn a_png_without_iend_is_refused() {
        let mut tail = SIG.to_vec();
        tail.extend(chunk(b"IHDR", &[0; 13]));
        assert_eq!(png_in(&tail), None);
    }
}
