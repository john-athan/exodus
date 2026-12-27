//! The record of a plain line, arrow, rectangle or ellipse, built from what every such record
//! of the corpus shares (`docs/format/graph-objects.md`, "A new object without one to copy").
//!
//! A record's layout follows the program version that wrote the file, and every annotation of
//! a file has a header of the same length (0 of 72 versions showed two lengths). A layout is
//! built only for the header lengths a plain object of that kind was seen with.

/// The header, block 1 and block 3 of a new object, with every field of the object unset.
pub(super) struct Plain {
    pub header: Vec<u8>,
    pub block1: Vec<u8>,
    pub block3: Vec<u8>,
}

/// Header byte 0x71 and, in two layouts, 0x89 and 0x9F: bytes every record of the layout
/// holds, of no known meaning.
type Extra = &'static [(usize, u8)];

/// `None` when no plain object of this kind was seen in a file of this layout.
pub(super) fn plain(opju: bool, line: bool, header_len: usize) -> Option<Plain> {
    const A: Extra = &[(0x71, 0x08)];
    const B: Extra = &[(0x71, 0x28)];
    let extra: Extra = match (opju, line, header_len) {
        (false, true, 111 | 115 | 123) | (false, false, 103 | 111 | 123) => &[],
        (false, true, 131 | 133) => A,
        (false, true, 155) => B,
        (false, true, 138) => &[(0x71, 0x28), (0x89, 0xFF)],
        (true, true, 133 | 137 | 138 | 154 | 155 | 159 | 161) => B,
        (true, false, 133 | 137 | 138 | 155 | 159) => B,
        (true, false, 161) => &[(0x71, 0x08), (0x89, 0xFF), (0x9F, 0x14)],
        _ => return None,
    };
    let old_box = !line && !opju;
    let mut header = vec![0u8; header_len];
    header[0x23] = if line {
        0x90
    } else if old_box {
        0x68
    } else {
        0x88
    };
    for (at, v) in [
        (0x29, 0x01),
        (0x2A, 0x3E),
        (0x2C, 0x3E),
        (0x2E, 0xC2),
        (0x2F, 0xFF),
        (0x30, 0xC2),
        (0x31, 0xFF),
        (0x3F, 0x10),
    ]
    .iter()
    .chain(extra)
    {
        // The oldest layouts end before the last of these.
        if let Some(b) = header.get_mut(*at) {
            *b = *v;
        }
    }
    let block1 = if line {
        line_block(opju, header_len)
    } else if old_box {
        old_box_block(header_len)
    } else {
        box_block(header_len)
    };
    // A box in a recent .opju says `01 00` in its third block, every other object nothing.
    let block3 = if opju && !line && matches!(header_len, 133 | 138 | 155 | 159) {
        vec![1, 0]
    } else {
        Vec::new()
    };
    Some(Plain {
        header,
        block1,
        block3,
    })
}

fn set(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}

/// 120 bytes: two points, and the sizes an arrow head takes when there is one (5 pt wide,
/// 10 pt long).
fn line_block(opju: bool, header_len: usize) -> Vec<u8> {
    let mut b = vec![0u8; 0x78];
    b[0] = 2;
    if matches!(
        (opju, header_len),
        (false, 123 | 133 | 155) | (true, 138 | 155 | 159)
    ) {
        set(&mut b, 0x11, &[0x02]);
        set(&mut b, 0x15, &[0x3D, 0x1C]);
    }
    if opju || matches!(header_len, 131 | 138 | 155) {
        b[0x1A] = 1;
    }
    for at in [0x64, 0x70] {
        set(&mut b, at, &2500u32.to_le_bytes());
        set(&mut b, at + 4, &5000u32.to_le_bytes());
    }
    b
}

/// 130 bytes: a rectangle or ellipse as .opju files hold it.
fn box_block(header_len: usize) -> Vec<u8> {
    let mut b = vec![0u8; 0x82];
    b[0x09] = 1;
    set(&mut b, 0x2A, &1.0f32.to_le_bytes());
    set(&mut b, 0x36, &1.0f32.to_le_bytes());
    set(&mut b, 0x46, &500u16.to_le_bytes());
    b[0x52] = 1;
    set(&mut b, 0x62, &1.0f32.to_le_bytes());
    set(&mut b, 0x66, &1.0f32.to_le_bytes());
    b[0x72] = 2;
    match header_len {
        133 | 137 | 161 => set(&mut b, 0x5A, &[0xFC, 0xFF, 0xFF, 0xFF]),
        159 => {
            b[0x57] = 0x80;
            b[0x5D] = 1;
        }
        _ => b[0x57] = 0x80,
    }
    b
}

/// 94 bytes: the box of the old .opj layouts.
fn old_box_block(header_len: usize) -> Vec<u8> {
    let mut b = vec![0u8; 0x5E];
    b[0x09] = if header_len == 103 { 1 } else { 2 };
    set(&mut b, 0x2A, &1.0f32.to_le_bytes());
    set(&mut b, 0x36, &(-1.0f32).to_le_bytes());
    match header_len {
        103 => b[0x57] = 0x10,
        111 => {
            set(&mut b, 0x46, &[0xF4, 0x01, 0xFF, 0xFF]);
            b[0x52] = 1;
        }
        _ => {
            set(&mut b, 0x46, &500u16.to_le_bytes());
            b[0x52] = 1;
            set(&mut b, 0x5A, &[0xFC, 0xFF, 0xFF, 0xFF]);
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::Block2;
    use crate::write::{Backend, ProjectEdit};
    use std::collections::BTreeMap;

    /// What an object's own values are: its place, colour, name, identifier and the like.
    fn fields(line: bool) -> (Vec<std::ops::Range<usize>>, Vec<std::ops::Range<usize>>) {
        let header = vec![2..11, 0x28..0x29, 0x33..0x37, 0x46..0x69, 0x6B..0x70];
        if line {
            let block = vec![0..1, 0x12..0x15, 0x20..0x30, 0x40..0x50, 0x60..0x78];
            (header, block)
        } else {
            let mut header = header;
            header.push(0x13..0x23);
            (header, vec![0..1, 5..7, 8..9, 0x0A..0x2A, 0x42..0x46])
        }
    }

    #[derive(Default)]
    struct Tally {
        seen: usize,
        refused: usize,
        header_equal: usize,
        block_equal: usize,
        block_but_unknown: usize,
        block3_equal: usize,
        header_differs: BTreeMap<usize, usize>,
        block_differs: BTreeMap<usize, usize>,
    }

    fn compare(
        own: &[u8],
        mut built: Vec<u8>,
        fields: &[std::ops::Range<usize>],
        d: &mut BTreeMap<usize, usize>,
    ) -> bool {
        if own.len() != built.len() {
            *d.entry(usize::MAX).or_default() += 1;
            return false;
        }
        for r in fields {
            let r = r.start.min(own.len())..r.end.min(own.len());
            built[r.clone()].copy_from_slice(&own[r]);
        }
        let mut same = true;
        for (at, (a, b)) in own.iter().zip(&built).enumerate() {
            if a != b {
                *d.entry(at).or_default() += 1;
                same = false;
            }
        }
        same
    }

    #[test]
    fn built_records_against_origins_own() {
        let dir = std::env::var_os("EXODUS_CORPUS").map(std::path::PathBuf::from);
        let Some(dir) = dir.filter(|d| d.is_dir()) else {
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .expect("corpus")
            .filter_map(|e| Some(e.ok()?.path()))
            .collect();
        files.sort();
        let step = if cfg!(debug_assertions) { 8 } else { 1 };
        let mut tally: BTreeMap<(&str, &str), Tally> = BTreeMap::new();
        for path in files.iter().step_by(step) {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            if bytes.len() > 60_000_000 {
                continue;
            }
            let Ok(pe) = ProjectEdit::open(bytes) else {
                continue;
            };
            let opju = matches!(pe.backend, Backend::Opju(..));
            for win in &pe.graph.windows {
                for l in &win.layers {
                    // Members of groups are left out: none is a model of a new object.
                    for a in &l.annotations {
                        let h = &a.header.payload;
                        let line = match h.get(2) {
                            Some(0x22) => true,
                            Some(0x21) => false,
                            _ => continue,
                        };
                        let plain_rest = matches!(a.block3.payload.as_slice(), [] | [1, 0])
                            && matches!(&a.block2, Block2::Data(r) if r.payload.is_empty());
                        if !plain_rest {
                            continue;
                        }
                        let key = (
                            if opju { "opju" } else { "opj" },
                            if line { "line" } else { "box" },
                        );
                        let t = tally.entry(key).or_default();
                        t.seen += 1;
                        let Some(built) = plain(opju, line, h.len()) else {
                            t.refused += 1;
                            continue;
                        };
                        let (fh, fb) = fields(line);
                        t.header_equal +=
                            usize::from(compare(h, built.header, &fh, &mut t.header_differs));
                        t.block_equal += usize::from(compare(
                            &a.block1.payload,
                            built.block1.clone(),
                            &fb,
                            &mut t.block_differs,
                        ));
                        // Bytes that differ between objects of one version with no
                        // relation to anything they show.
                        let mut known = fb.clone();
                        known.extend(if line {
                            vec![1..0x12, 0x15..0x20]
                        } else {
                            vec![1..5, 7..8, 0x35..0x36, 0x3D..0x42]
                        });
                        t.block_but_unknown += usize::from(compare(
                            &a.block1.payload,
                            built.block1,
                            &known,
                            &mut BTreeMap::new(),
                        ));
                        t.block3_equal += usize::from(a.block3.payload == built.block3);
                    }
                }
            }
        }
        for ((format, kind), t) in &tally {
            println!(
                "{format} {kind}: {} records, {} of a layout not built, header equal {}, \
                 block 1 equal {} ({} but for bytes of no known meaning), block 3 equal {}",
                t.seen,
                t.refused,
                t.header_equal,
                t.block_equal,
                t.block_but_unknown,
                t.block3_equal
            );
            for (name, d) in [("header", &t.header_differs), ("block 1", &t.block_differs)] {
                let mut d: Vec<_> = d.iter().collect();
                d.sort_by_key(|x| std::cmp::Reverse(*x.1));
                let top: Vec<String> = d
                    .iter()
                    .take(12)
                    .map(|(at, n)| format!("0x{at:02X}:{n}"))
                    .collect();
                println!("  {name} differs ({} offsets): {}", d.len(), top.join(" "));
            }
        }
    }
}
