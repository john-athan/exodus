//! A PNG writer for screen captures: 8 bit RGB, filter 0, stored (uncompressed) deflate blocks.
//! The files are only looked at and kept as CI artifacts, so size does not matter; being pure
//! it is tested on every machine.

use std::collections::HashSet;

const CRC_TABLE: [u32; 256] = {
    let mut t = [0_u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
};

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFF_u32;
    for &b in data {
        c = CRC_TABLE[usize::from((c as u8) ^ b)] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// A PNG of `width` by `height` pixels from `bgra` (4 bytes a pixel, rows from the top); the
/// alpha channel is ignored.
pub fn encode_rgb(width: usize, height: usize, bgra: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in bgra.chunks_exact(width * 4).take(height) {
        raw.push(0);
        for px in row.chunks_exact(4) {
            raw.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let parts: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(65535).collect()
    };
    let n = parts.len();
    for (i, p) in parts.into_iter().enumerate() {
        z.push(u8::from(i + 1 == n));
        z.extend_from_slice(&(p.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(p.len() as u16)).to_le_bytes());
        z.extend_from_slice(p);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = (width as u32).to_be_bytes().to_vec();
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// How many different colours `bgra` has, counting up to `cap`: a window that drew nothing has
/// one.
pub fn distinct_colors(bgra: &[u8], cap: usize) -> usize {
    let mut seen = HashSet::new();
    for px in bgra.chunks_exact(4) {
        seen.insert([px[0], px[1], px[2]]);
        if seen.len() >= cap {
            break;
        }
    }
    seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_their_known_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn a_png_has_signature_header_data_and_end() {
        // 2 x 2: blue, green / red, white in BGRA.
        let px = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let png = encode_rgb(2, 2, &px);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 2]);
        assert_eq!(&png[24..29], &[8, 2, 0, 0, 0]);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        // One stored block with the 4 + 2 filter bytes and 12 colour bytes.
        let raw = [0, 0, 0, 255, 0, 255, 0, 0, 255, 0, 0, 255, 255, 255];
        assert!(png.windows(raw.len()).any(|w| w == raw));
    }

    #[test]
    fn large_images_split_into_stored_blocks() {
        let px = vec![7_u8; 300 * 300 * 4];
        let png = encode_rgb(300, 300, &px);
        assert!(png.len() > 300 * 300 * 3);
    }

    #[test]
    fn colours_are_counted_up_to_the_cap() {
        let blank = vec![9_u8; 400];
        assert_eq!(distinct_colors(&blank, 6), 1);
        let mut px = Vec::new();
        for i in 0..20_u8 {
            px.extend_from_slice(&[i, 0, 0, 255]);
        }
        assert_eq!(distinct_colors(&px, 6), 6);
        assert_eq!(distinct_colors(&px, 100), 20);
    }
}
