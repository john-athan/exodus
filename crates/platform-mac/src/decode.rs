//! Picture files read for their numbers: the stored samples of a PNG, JPEG or TIFF, not what a
//! screen would show of them. No colour profile, no gamma, no scaling.

use crate::Error;
use crate::ffi::{Picture, Samples};

/// The largest picture read as values.
pub const MAX_PIXELS: usize = 1 << 25;

/// A picture's values: one channel for grey, three (red, green, blue) for colour, row-major
/// from the top. Alpha is left out.
#[derive(Debug)]
pub struct Decoded {
    pub width: usize,
    pub height: usize,
    pub channels: Vec<Vec<f64>>,
}

/// The first picture of a PNG, JPEG or TIFF file as numbers. The error says in plain words why
/// a picture cannot be read without changing its values.
pub fn decode_image(file: &[u8]) -> Result<Decoded, String> {
    let picture = Picture::open(file)
        .map_err(|_| "this is not a picture file the system can read".to_string())?;
    let (width, height) = picture.size();
    if width == 0 || height == 0 {
        return Err("the picture has no pixels".into());
    }
    if width.checked_mul(height).is_none_or(|n| n > MAX_PIXELS) {
        return Err(format!(
            "{width} x {height} pixels is more than the {} million Exodus reads as values",
            MAX_PIXELS / 1_000_000
        ));
    }
    let s = picture.samples().map_err(|e| e.to_string())?;
    channels(&s, width, height).map(|channels| Decoded {
        width,
        height,
        channels,
    })
}

/// The picture reduced to at most `max_side` pixels on its longer side, as 8-bit RGBA for the
/// screen, with its full size: `(width, height, rgba, full)`.
#[allow(clippy::type_complexity)]
pub fn decode_preview(
    file: &[u8],
    max_side: usize,
) -> Result<(usize, usize, Vec<u8>, (usize, usize)), Error> {
    let picture = Picture::open(file)?;
    let full = picture.size();
    let long = full.0.max(full.1).max(1);
    let shrink = |n: usize| {
        if long > max_side {
            (n * max_side / long).max(1)
        } else {
            n
        }
    };
    let (w, h) = (shrink(full.0), shrink(full.1));
    let rgba = picture.draw_into(w, h)?.pixels()?;
    Ok((w, h, rgba, full))
}

fn channels(s: &Samples, width: usize, height: usize) -> Result<Vec<Vec<f64>>, String> {
    let colours = match s.model {
        0 => 1,
        1 => 3,
        5 => return Err("it has a colour palette: save it as grey or RGB first".into()),
        _ => return Err("its colour model is not grey or RGB".into()),
    };
    if s.mapped {
        return Err("its samples are mapped by a decode array".into());
    }
    let bits = s.bits_per_component;
    let float = s.info & 0x100 != 0;
    let alpha = s.info & 0x1f;
    let order = s.info & 0x7000;
    let (bytes, packed) = match (bits, float) {
        (8 | 16 | 32, false) | (32, true) => (bits / 8, false),
        (1 | 2 | 4, false) if colours == 1 && s.bits_per_pixel == bits => (1, true),
        _ => return Err(format!("{bits} bit samples are not read")),
    };
    // Samples per pixel as stored, alpha or filler among them.
    let stored = s.bits_per_pixel / bits.max(1);
    let has_extra = alpha != 0;
    if !packed
        && (stored != colours + usize::from(has_extra) || !s.bits_per_pixel.is_multiple_of(bits))
    {
        return Err("its pixels are laid out in a way Exodus does not read".into());
    }
    let need = (width * s.bits_per_pixel).div_ceil(8);
    if s.bytes_per_row < need || s.bytes.len() < s.bytes_per_row * (height - 1) + need {
        return Err("the decoded picture is cut short".into());
    }
    // 8-bit samples stored as little-endian 32-bit words lie in reverse in each pixel.
    let reversed = bytes == 1 && order == 0x2000 && stored == 4;
    if bytes == 1 && order != 0 && !reversed && order != 0x4000 {
        return Err("its byte order is not one Exodus reads".into());
    }
    let little = match order {
        0x1000 | 0x2000 => true,
        0 | 0x3000 | 0x4000 => false,
        _ => return Err("its byte order is not one Exodus reads".into()),
    };
    // Where the colours and the alpha sit among a pixel's samples.
    let alpha_first = matches!(alpha, 2 | 4 | 6);
    let skip = usize::from(alpha_first);
    let at = |k: usize| if reversed { stored - 1 - k } else { k };
    let value = |p: &[u8]| -> f64 {
        match (bytes, float) {
            (1, _) => f64::from(p[0]),
            (2, _) => {
                let b = [p[0], p[1]];
                f64::from(if little {
                    u16::from_le_bytes(b)
                } else {
                    u16::from_be_bytes(b)
                })
            }
            _ => {
                let b = [p[0], p[1], p[2], p[3]];
                let word = if little {
                    u32::from_le_bytes(b)
                } else {
                    u32::from_be_bytes(b)
                };
                if float {
                    f64::from(f32::from_bits(word))
                } else {
                    f64::from(word)
                }
            }
        }
    };
    let mut out = vec![Vec::with_capacity(width * height); colours];
    for row in 0..height {
        let line = &s.bytes[row * s.bytes_per_row..];
        for x in 0..width {
            if packed {
                let bit = x * bits;
                let v = (line[bit / 8] >> (8 - bits - bit % 8)) & ((1 << bits) - 1);
                out[0].push(f64::from(v));
                continue;
            }
            let pixel = &line[x * stored * bytes..(x + 1) * stored * bytes];
            let sample = |k: usize| value(&pixel[at(k) * bytes..(at(k) + 1) * bytes]);
            // Colours multiplied by a partial alpha are no longer the stored values.
            if matches!(alpha, 1 | 2) {
                let a = sample(if alpha_first { 0 } else { colours });
                let full = if float {
                    1.0
                } else {
                    f64::from(u32::MAX >> (32 - bits))
                };
                if a != full {
                    return Err("its colours are multiplied by a transparency".into());
                }
            }
            for (c, channel) in out.iter_mut().enumerate() {
                channel.push(sample(c + skip));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crc(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
            }
        }
        !c
    }

    /// A PNG with the pixel bytes `rows` (filter byte added here) in stored deflate blocks.
    fn png(width: u32, depth: u8, colour: u8, rows: &[Vec<u8>]) -> Vec<u8> {
        let raw: Vec<u8> = rows
            .iter()
            .flat_map(|r| std::iter::once(0).chain(r.iter().copied()))
            .collect();
        let (mut a, mut b) = (1u32, 0u32);
        for &v in &raw {
            a = (a + u32::from(v)) % 65521;
            b = (b + a) % 65521;
        }
        let n = raw.len() as u16;
        let mut z = vec![0x78, 0x01, 0x01];
        z.extend(n.to_le_bytes());
        z.extend((!n).to_le_bytes());
        z.extend(&raw);
        z.extend(((b << 16) | a).to_be_bytes());
        let mut head = width.to_be_bytes().to_vec();
        head.extend((rows.len() as u32).to_be_bytes());
        head.extend([depth, colour, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in [(b"IHDR", head), (b"IDAT", z), (b"IEND", Vec::new())] {
            out.extend((data.len() as u32).to_be_bytes());
            let body = [kind.as_slice(), &data].concat();
            out.extend(&body);
            out.extend(crc(&body).to_be_bytes());
        }
        out
    }

    /// An uncompressed little-endian grey TIFF of 16-bit samples.
    fn tiff16(width: u16, values: &[u16]) -> Vec<u8> {
        let height = (values.len() / usize::from(width)) as u16;
        let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let entries: [(u16, u32); 8] = [
            (256, u32::from(width)),
            (257, u32::from(height)),
            (258, 16),
            (259, 1),
            (262, 1),
            (273, 8),
            (278, u32::from(height)),
            (279, data.len() as u32),
        ];
        let mut out = b"II*\0".to_vec();
        out.extend((8 + data.len() as u32).to_le_bytes());
        out.extend(&data);
        out.extend((entries.len() as u16).to_le_bytes());
        for (tag, v) in entries {
            out.extend(tag.to_le_bytes());
            out.extend(4u16.to_le_bytes());
            out.extend(1u32.to_le_bytes());
            out.extend(v.to_le_bytes());
        }
        out.extend(0u32.to_le_bytes());
        out
    }

    // The values written into the file are the values read, for 16-bit grey (where an 8-bit
    // reader would lose the low byte), 8-bit grey and RGB.
    #[test]
    fn samples_come_back_unchanged() {
        let values = [0u16, 1, 255, 256, 4095, 65535];
        let rows: Vec<Vec<u8>> = values
            .chunks(3)
            .map(|r| r.iter().flat_map(|v| v.to_be_bytes()).collect())
            .collect();
        let want: Vec<f64> = values.iter().map(|&v| f64::from(v)).collect();
        for (name, file) in [("png", png(3, 16, 0, &rows)), ("tiff", tiff16(3, &values))] {
            let d = decode_image(&file).expect(name);
            assert_eq!((d.width, d.height, d.channels.len()), (3, 2, 1), "{name}");
            assert_eq!(d.channels[0], want, "{name}");
        }
        let grey = png(2, 8, 0, &[vec![7, 200], vec![0, 255]]);
        assert_eq!(
            decode_image(&grey).unwrap().channels[0],
            [7.0, 200.0, 0.0, 255.0]
        );
        let rgb = png(2, 8, 2, &[vec![1, 2, 3, 250, 128, 0]]);
        let d = decode_image(&rgb).unwrap();
        assert_eq!(
            d.channels,
            [vec![1.0, 250.0], vec![2.0, 128.0], vec![3.0, 0.0]]
        );
        let rgba = png(1, 8, 6, &[vec![10, 20, 30, 40]]);
        assert_eq!(decode_image(&rgba).unwrap().channels[0], [10.0]);
        assert!(decode_image(b"not a picture").is_err());
    }

    // The preview keeps the top row at the top.
    #[test]
    fn preview_is_upright() {
        let grey = png(1, 8, 0, &[vec![0], vec![255]]);
        let (w, h, rgba, full) = decode_preview(&grey, 64).unwrap();
        assert_eq!((w, h, full), (1, 2, (1, 2)));
        assert!(rgba[0] < 30 && rgba[4] > 225, "{rgba:?}");
    }
}
