//! A PNG encoder: 8-bit RGB or RGBA, no interlace, filter none, deflate with fixed Huffman
//! codes and runs (a match one pixel back), which is all a figure's flat white and flat colour
//! need to shrink to a few percent. Pure, so it is tested on any machine.

/// The CRC-32 of PNG chunks.
fn crc32(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut table = [0_u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    !bytes.into_iter().fold(!0_u32, |c, b| {
        table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8)
    })
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for chunk in bytes.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    out.extend(crc32(kind.iter().chain(data).copied()).to_be_bytes());
}

/// Writes bits least significant first, as deflate packs them.
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= u64::from(value) << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code goes in most significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        let mut rev = 0;
        for i in 0..len {
            rev |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.put(rev, len);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// The fixed Huffman code of literal/length symbol `sym` (RFC 1951, 3.2.6).
fn fixed(bits: &mut Bits, sym: u32) {
    match sym {
        0..=143 => bits.code(0x30 + sym, 8),
        144..=255 => bits.code(0x190 + sym - 144, 9),
        256..=279 => bits.code(sym - 256, 7),
        _ => bits.code(0xC0 + sym - 280, 8),
    }
}

/// Length codes: (symbol, extra bits, smallest length).
const LENGTHS: [(u32, u32, usize); 29] = [
    (257, 0, 3),
    (258, 0, 4),
    (259, 0, 5),
    (260, 0, 6),
    (261, 0, 7),
    (262, 0, 8),
    (263, 0, 9),
    (264, 0, 10),
    (265, 1, 11),
    (266, 1, 13),
    (267, 1, 15),
    (268, 1, 17),
    (269, 2, 19),
    (270, 2, 23),
    (271, 2, 27),
    (272, 2, 31),
    (273, 3, 35),
    (274, 3, 43),
    (275, 3, 51),
    (276, 3, 59),
    (277, 4, 67),
    (278, 4, 83),
    (279, 4, 99),
    (280, 4, 115),
    (281, 5, 131),
    (282, 5, 163),
    (283, 5, 195),
    (284, 5, 227),
    (285, 0, 258),
];

fn length(bits: &mut Bits, len: usize) {
    let &(sym, extra, base) = LENGTHS
        .iter()
        .rev()
        .find(|l| l.2 <= len)
        .unwrap_or(&LENGTHS[0]);
    fixed(bits, sym);
    bits.put((len - base) as u32, extra);
}

/// Distance codes for 1..=8 (what runs of pixels of 1 to 4 bytes use): the symbol is
/// `distance - 1` for 1..=4, then 4 (5-6) and 5 (7-8) with one extra bit.
fn distance(bits: &mut Bits, dist: usize) {
    match dist {
        1..=4 => bits.code(dist as u32 - 1, 5),
        5 | 6 => {
            bits.code(4, 5);
            bits.put(dist as u32 - 5, 1);
        }
        _ => {
            bits.code(5, 5);
            bits.put(dist as u32 - 7, 1);
        }
    }
}

/// Raw deflate of `data`, where a byte that equals the one `step` bytes before it (a pixel
/// like the one on its left) starts a match.
fn deflate(data: &[u8], step: usize) -> Vec<u8> {
    let mut bits = Bits {
        out: Vec::with_capacity(data.len() / 4 + 16),
        acc: 0,
        n: 0,
    };
    // One final block with fixed codes.
    bits.put(1, 1);
    bits.put(1, 2);
    let mut i = 0;
    while i < data.len() {
        let mut run = 0;
        if i >= step {
            while i + run < data.len() && run < 258 && data[i + run] == data[i + run - step] {
                run += 1;
            }
        }
        if run >= 3 {
            length(&mut bits, run);
            distance(&mut bits, step);
            i += run;
        } else {
            fixed(&mut bits, u32::from(data[i]));
            i += 1;
        }
    }
    fixed(&mut bits, 256);
    bits.finish()
}

/// A PNG file of `rgba` (`4 * width * height` bytes, straight alpha), recording `dpi` when given.
/// A picture with no transparent pixel is written as RGB, which is a quarter smaller.
pub fn encode(rgba: &[u8], width: usize, height: usize, dpi: Option<f64>) -> Vec<u8> {
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    let bpp = if opaque { 3 } else { 4 };
    let mut raw = Vec::with_capacity((width * bpp + 1) * height);
    for row in rgba.chunks_exact(width * 4).take(height) {
        raw.push(0);
        if opaque {
            for p in row.chunks_exact(4) {
                raw.extend(&p[..3]);
            }
        } else {
            raw.extend(row);
        }
    }
    let mut z = vec![0x78, 0x01];
    z.extend(deflate(&raw, bpp));
    z.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, if opaque { 2 } else { 6 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &head);
    if let Some(dpi) = dpi {
        let per_metre = (dpi / 0.0254).round() as u32;
        let mut phys = Vec::new();
        phys.extend(per_metre.to_be_bytes());
        phys.extend(per_metre.to_be_bytes());
        phys.push(1);
        chunk(&mut out, b"pHYs", &phys);
    }
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixels of a PNG this encoder wrote: chunks, CRCs, zlib, then the filter bytes.
    type Decoded = (usize, usize, u8, Vec<u8>, Vec<(String, Vec<u8>)>);

    fn decode(png: &[u8]) -> Decoded {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let mut at = 8;
        let (mut w, mut h, mut kind) = (0, 0, 0);
        let mut idat = Vec::new();
        let mut others = Vec::new();
        while at < png.len() {
            let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            let name = &png[at + 4..at + 8];
            let data = &png[at + 8..at + 8 + len];
            let crc = u32::from_be_bytes(png[at + 8 + len..at + 12 + len].try_into().unwrap());
            assert_eq!(
                crc,
                crc32(name.iter().chain(data).copied()),
                "crc of {name:?}"
            );
            match name {
                b"IHDR" => {
                    w = u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;
                    h = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
                    kind = data[9];
                }
                b"IDAT" => idat.extend(data),
                n => others.push((String::from_utf8_lossy(n).into_owned(), data.to_vec())),
            }
            at += 12 + len;
        }
        assert_eq!(&idat[..2], &[0x78, 0x01]);
        let raw = exodus_opj::inflate_raw(&idat[2..idat.len() - 4], 1 << 28).unwrap();
        assert_eq!(
            u32::from_be_bytes(idat[idat.len() - 4..].try_into().unwrap()),
            adler32(&raw)
        );
        (w, h, kind, raw, others)
    }

    #[test]
    fn the_crc_and_adler_match_their_published_values() {
        assert_eq!(crc32(b"123456789".iter().copied()), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn an_opaque_picture_round_trips_as_rgb_and_flat_areas_shrink() {
        let (w, h) = (300, 200);
        let mut rgba = vec![255_u8; w * h * 4];
        for y in 50..60 {
            for x in 20..250 {
                let k = (y * w + x) * 4;
                rgba[k..k + 3].copy_from_slice(&[(x % 251) as u8, 7, (y % 13) as u8]);
            }
        }
        let png = encode(&rgba, w, h, Some(300.0));
        let (pw, ph, kind, raw, others) = decode(&png);
        assert_eq!((pw, ph, kind), (w, h, 2));
        for (y, row) in raw.chunks(w * 3 + 1).enumerate() {
            assert_eq!(row[0], 0);
            for x in 0..w {
                assert_eq!(&row[1 + x * 3..4 + x * 3], &rgba[(y * w + x) * 4..][..3]);
            }
        }
        assert_eq!(others[0].0, "pHYs");
        assert_eq!(&others[0].1[..4], &11811_u32.to_be_bytes());
        assert!(png.len() < w * h * 3 / 10, "{} bytes", png.len());
    }

    #[test]
    fn a_picture_with_transparency_keeps_its_alpha() {
        let (w, h) = (17, 9);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 256) as u8).collect();
        let (_, _, kind, raw, _) = decode(&encode(&rgba, w, h, None));
        assert_eq!(kind, 6);
        for (y, row) in raw.chunks(w * 4 + 1).enumerate() {
            assert_eq!(&row[1..], &rgba[y * w * 4..(y + 1) * w * 4]);
        }
    }

    #[test]
    fn long_runs_use_the_longest_match() {
        let rgba = vec![9_u8; 1000 * 4];
        let (_, _, _, raw, _) = decode(&encode(&rgba, 1000, 1, None));
        assert_eq!(raw.len(), 1 + 4000);
        assert!(raw[1..].iter().all(|&b| b == 9));
    }
}
