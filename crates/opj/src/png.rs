//! Bounded PNG decoder: 8-bit grey, RGB, palette, grey+alpha and RGBA,
//! not interlaced. Everything else is refused with a readable error.

use crate::inflate::zlib_decompress;
use std::fmt;

/// Largest accepted width or height.
pub(crate) const MAX_DIMENSION: u32 = 8192;
/// Largest accepted pixel count (width times height).
pub(crate) const MAX_PIXELS: usize = 16_777_216;
/// Largest accepted file size.
pub(crate) const MAX_PNG_BYTES: usize = 64 * 1024 * 1024;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// A decoded image: 8-bit RGBA, straight alpha, row-major, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Why a PNG was refused or could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PngError(pub(crate) &'static str);

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for PngError {}

impl From<crate::inflate::InflateError> for PngError {
    fn from(e: crate::inflate::InflateError) -> Self {
        PngError(e.0)
    }
}

type Res<T> = Result<T, PngError>;

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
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

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = usize::from((c as u8) ^ b);
        let t = CRC_TABLE.get(idx).copied().unwrap_or(0);
        c = t ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn be32(b: &[u8]) -> Option<u32> {
    match b {
        [a, b, c, d] => Some(u32::from_be_bytes([*a, *b, *c, *d])),
        _ => None,
    }
}

struct Header {
    width: usize,
    height: usize,
    color_type: u8,
}

impl Header {
    fn channels(&self) -> usize {
        match self.color_type {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }
}

fn parse_ihdr(d: &[u8], max_dimension: u32, max_pixels: usize) -> Res<Header> {
    let [
        w0,
        w1,
        w2,
        w3,
        h0,
        h1,
        h2,
        h3,
        depth,
        ctype,
        comp,
        filt,
        interlace,
    ] = *d
    else {
        return Err(PngError("IHDR chunk has the wrong length"));
    };
    let width = u32::from_be_bytes([w0, w1, w2, w3]);
    let height = u32::from_be_bytes([h0, h1, h2, h3]);
    if width == 0 || height == 0 {
        return Err(PngError("image width or height is zero"));
    }
    if width > max_dimension || height > max_dimension {
        return Err(PngError("image dimension exceeds 8192 pixels"));
    }
    let (width, height) = (width as usize, height as usize);
    match width.checked_mul(height) {
        Some(p) if p <= max_pixels => {}
        _ => return Err(PngError("image has too many pixels")),
    }
    match depth {
        8 => {}
        16 => return Err(PngError("unsupported: 16-bit samples")),
        1 | 2 | 4 => return Err(PngError("unsupported: bit depth below 8")),
        _ => return Err(PngError("invalid bit depth")),
    }
    if !matches!(ctype, 0 | 2 | 3 | 4 | 6) {
        return Err(PngError("unsupported or invalid colour type"));
    }
    if comp != 0 {
        return Err(PngError("unsupported compression method"));
    }
    if filt != 0 {
        return Err(PngError("unsupported filter method"));
    }
    match interlace {
        0 => {}
        1 => return Err(PngError("unsupported: interlaced (Adam7) image")),
        _ => return Err(PngError("invalid interlace method")),
    }
    Ok(Header {
        width,
        height,
        color_type: ctype,
    })
}

/// Transparency information from tRNS, already shaped for the colour type.
#[derive(Default)]
struct Trns {
    grey: Option<u8>,
    rgb: Option<[u8; 3]>,
    alpha: Vec<u8>,
}

fn parse_trns(color_type: u8, d: &[u8]) -> Res<Trns> {
    let mut t = Trns::default();
    match color_type {
        0 => match d {
            [0, g] => t.grey = Some(*g),
            [_, _] => {}
            _ => return Err(PngError("tRNS chunk has the wrong length")),
        },
        2 => match d {
            [0, r, 0, g, 0, b] => t.rgb = Some([*r, *g, *b]),
            [_, _, _, _, _, _] => {}
            _ => return Err(PngError("tRNS chunk has the wrong length")),
        },
        3 => {
            if d.len() > 256 {
                return Err(PngError("tRNS chunk has too many entries"));
            }
            t.alpha = d.to_vec();
        }
        _ => {}
    }
    Ok(t)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Undoes one scanline filter in place; `prev` is the unfiltered row above.
fn unfilter(ft: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Res<()> {
    for i in 0..row.len() {
        let left = i.checked_sub(bpp);
        let a = left.and_then(|j| row.get(j)).copied().unwrap_or(0);
        let b = prev.get(i).copied().unwrap_or(0);
        let c = left.and_then(|j| prev.get(j)).copied().unwrap_or(0);
        let add = match ft {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
            4 => paeth(a, b, c),
            _ => return Err(PngError("invalid scanline filter type")),
        };
        if let Some(x) = row.get_mut(i) {
            *x = x.wrapping_add(add);
        }
    }
    Ok(())
}

/// Decodes a PNG file held in memory.
pub(crate) fn decode_png(bytes: &[u8]) -> Result<Image, PngError> {
    decode(bytes, MAX_DIMENSION, MAX_PIXELS, u64::MAX)
}

/// Decodes a picture that is only shown, and may be larger than [`MAX_DIMENSION`] (a pasted
/// scan of 9648 x 7385, `19550276__Figures_v19`): it is reduced to `keep` pixels while it is
/// unfiltered, so the whole of it is never held as RGBA.
pub(crate) fn decode_png_reduced(bytes: &[u8], keep: u64) -> Result<Image, PngError> {
    decode(bytes, 2 * MAX_DIMENSION, 6 * MAX_PIXELS, keep)
}

fn decode(bytes: &[u8], max_dimension: u32, max_pixels: usize, keep: u64) -> Res<Image> {
    if bytes.len() > MAX_PNG_BYTES {
        return Err(PngError("PNG file is larger than 64 MiB"));
    }
    if bytes.get(..8) != Some(&SIGNATURE[..]) {
        return Err(PngError("not a PNG file (bad signature)"));
    }
    let mut pos = 8usize;
    let mut header: Option<Header> = None;
    let mut palette: Option<Vec<u8>> = None;
    let mut trns_raw: Option<Vec<u8>> = None;
    let mut idat: Vec<u8> = Vec::new();
    let mut seen_iend = false;
    while !seen_iend {
        let head = pos
            .checked_add(8)
            .and_then(|e| bytes.get(pos..e))
            .ok_or(PngError("truncated chunk header"))?;
        let len = head
            .get(..4)
            .and_then(be32)
            .and_then(|l| usize::try_from(l).ok())
            .ok_or(PngError("truncated chunk header"))?;
        let ty = head.get(4..8).ok_or(PngError("truncated chunk header"))?;
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .ok_or(PngError("chunk length exceeds the file"))?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or(PngError("chunk length exceeds the file"))?;
        if crc_end > bytes.len() {
            return Err(PngError("chunk length exceeds the file"));
        }
        let data = bytes
            .get(data_start..data_end)
            .ok_or(PngError("chunk length exceeds the file"))?;
        let stored = bytes
            .get(data_end..crc_end)
            .and_then(be32)
            .ok_or(PngError("truncated chunk CRC"))?;
        let body = bytes
            .get(pos + 4..data_end)
            .ok_or(PngError("truncated chunk"))?;
        if crc32(body) != stored {
            return Err(PngError("chunk CRC mismatch"));
        }
        pos = crc_end;
        if header.is_none() && ty != b"IHDR" {
            return Err(PngError("IHDR is not the first chunk"));
        }
        match ty {
            b"IHDR" => {
                if header.is_some() {
                    return Err(PngError("duplicate IHDR chunk"));
                }
                header = Some(parse_ihdr(data, max_dimension, max_pixels)?);
            }
            b"PLTE" => {
                if !idat.is_empty() {
                    return Err(PngError("PLTE chunk after image data"));
                }
                if data.len() % 3 != 0 || data.is_empty() || data.len() > 768 {
                    return Err(PngError("PLTE chunk has an invalid length"));
                }
                palette = Some(data.to_vec());
            }
            b"tRNS" => trns_raw = Some(data.to_vec()),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => seen_iend = true,
            _ => {
                // Bit 5 of the first letter clear means a critical chunk.
                if ty.first().is_some_and(|c| c & 0x20 == 0) {
                    return Err(PngError("unknown critical chunk"));
                }
            }
        }
    }
    let hdr = header.ok_or(PngError("missing IHDR chunk"))?;
    if idat.is_empty() {
        return Err(PngError("missing image data"));
    }
    let channels = hdr.channels();
    if hdr.color_type == 3 && palette.is_none() {
        return Err(PngError("palette image without PLTE chunk"));
    }
    let trns = match &trns_raw {
        Some(d) => parse_trns(hdr.color_type, d)?,
        None => Trns::default(),
    };
    let pal: &[u8] = palette.as_deref().unwrap_or(&[]);
    if trns.alpha.len() > pal.len() / 3 {
        return Err(PngError("tRNS has more entries than the palette"));
    }
    let stride = hdr
        .width
        .checked_mul(channels)
        .ok_or(PngError("image row size overflows"))?;
    let expected = stride
        .checked_add(1)
        .and_then(|r| r.checked_mul(hdr.height))
        .ok_or(PngError("image size overflows"))?;
    if expected > 8 * MAX_PIXELS {
        return Err(PngError("image has too many bytes"));
    }
    let mut raw = zlib_decompress(&idat, expected)?;
    drop(idat);
    if raw.len() != expected {
        return Err(PngError("decompressed image has the wrong length"));
    }
    // The whole factor [`reduce`] would take, applied a band of rows at a time.
    let mut f = 1;
    while (hdr.width.div_ceil(f) * hdr.height.div_ceil(f)) as u64 > keep {
        f += 1;
    }
    let (w, h) = (hdr.width.div_ceil(f), hdr.height.div_ceil(f));
    let mut rgba: Vec<u8> = Vec::with_capacity(w * h * 4);
    let mut band: Vec<u8> = Vec::new();
    let mut prev = vec![0u8; stride];
    for (y, line) in raw.chunks_exact_mut(stride + 1).enumerate() {
        let Some((ft, row)) = line.split_first_mut() else {
            return Err(PngError("image row is empty"));
        };
        unfilter(*ft, row, &prev, channels)?;
        push_row(hdr.color_type, row, &trns, pal, &mut band)?;
        prev.clear();
        prev.extend_from_slice(row);
        if f == 1 {
            rgba.append(&mut band);
        } else if (y + 1) % f == 0 || y + 1 == hdr.height {
            let full = Image {
                width: hdr.width as u32,
                height: (band.len() / (hdr.width * 4)) as u32,
                rgba: std::mem::take(&mut band),
            };
            rgba.extend(reduce_by(&full, f as u64).rgba);
        }
    }
    Ok(Image {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

fn push_row(ct: u8, row: &[u8], trns: &Trns, pal: &[u8], out: &mut Vec<u8>) -> Res<()> {
    match ct {
        0 => {
            for &g in row {
                let a = if trns.grey == Some(g) { 0 } else { 255 };
                out.extend_from_slice(&[g, g, g, a]);
            }
        }
        2 => {
            for &[r, g, b] in row.as_chunks::<3>().0 {
                let a = if trns.rgb == Some([r, g, b]) { 0 } else { 255 };
                out.extend_from_slice(&[r, g, b, a]);
            }
        }
        3 => {
            for &i in row {
                let at = usize::from(i) * 3;
                let Some(&[r, g, b]) = pal.get(at..at + 3).and_then(|s| s.first_chunk::<3>())
                else {
                    return Err(PngError("palette index out of range"));
                };
                let a = trns.alpha.get(usize::from(i)).copied().unwrap_or(255);
                out.extend_from_slice(&[r, g, b, a]);
            }
        }
        4 => {
            for &[g, a] in row.as_chunks::<2>().0 {
                out.extend_from_slice(&[g, g, g, a]);
            }
        }
        _ => out.extend_from_slice(row),
    }
    Ok(())
}

/// The most pixels kept of a decoded picture: 4 Mpixel, 16 MiB of RGBA.
pub(crate) const KEEP_PIXELS: u64 = 1 << 22;

/// `img` reduced by the smallest whole factor that brings it to at most `max_pixels`, each
/// pixel the mean of its block (alpha-weighted, so transparent pixels lend no colour).
pub(crate) fn reduce(img: Image, max_pixels: u64) -> Image {
    let (w, h) = (u64::from(img.width), u64::from(img.height));
    if w * h <= max_pixels || max_pixels == 0 {
        return img;
    }
    let mut f = 2u64;
    while w.div_ceil(f) * h.div_ceil(f) > max_pixels {
        f += 1;
    }
    reduce_by(&img, f)
}

/// `img` with each block of `f` by `f` pixels as its mean.
fn reduce_by(img: &Image, f: u64) -> Image {
    let (w, h) = (u64::from(img.width), u64::from(img.height));
    let (nw, nh) = (w.div_ceil(f), h.div_ceil(f));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for by in 0..nh {
        for bx in 0..nw {
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for y in by * f..((by + 1) * f).min(h) {
                for x in bx * f..((bx + 1) * f).min(w) {
                    let i = ((y * w + x) * 4) as usize;
                    let a = u64::from(img.rgba[i + 3]);
                    for c in 0..3 {
                        sum[c] += u64::from(img.rgba[i + c]) * a;
                    }
                    sum[3] += a;
                    n += 1;
                }
            }
            for c in 0..3 {
                out.push(sum[c].checked_div(sum[3]).unwrap_or(0) as u8);
            }
            out.push((sum[3] / n.max(1)) as u8);
        }
    }
    Image {
        width: nw as u32,
        height: nh as u32,
        rgba: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inflate::adler32;

    fn chunk(ty: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = (data.len() as u32).to_be_bytes().to_vec();
        v.extend_from_slice(ty);
        v.extend_from_slice(data);
        let mut body = ty.to_vec();
        body.extend_from_slice(data);
        v.extend_from_slice(&crc32(&body).to_be_bytes());
        v
    }

    fn zlib_stored(data: &[u8]) -> Vec<u8> {
        let mut v = vec![0x78, 0x01];
        let parts: Vec<&[u8]> = if data.is_empty() {
            vec![&[]]
        } else {
            data.chunks(65535).collect()
        };
        let n = parts.len();
        for (i, p) in parts.into_iter().enumerate() {
            v.push(u8::from(i + 1 == n));
            v.extend_from_slice(&(p.len() as u16).to_le_bytes());
            v.extend_from_slice(&(!(p.len() as u16)).to_le_bytes());
            v.extend_from_slice(p);
        }
        v.extend_from_slice(&adler32(data).to_be_bytes());
        v
    }

    fn ihdr(w: u32, h: u32, depth: u8, ct: u8, interlace: u8) -> Vec<u8> {
        let mut d = w.to_be_bytes().to_vec();
        d.extend_from_slice(&h.to_be_bytes());
        d.extend_from_slice(&[depth, ct, 0, 0, interlace]);
        d
    }

    fn assemble(ihdr_data: &[u8], middle: &[Vec<u8>], filtered: &[u8]) -> Vec<u8> {
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IHDR", ihdr_data));
        for c in middle {
            v.extend_from_slice(c);
        }
        v.extend(chunk(b"IDAT", &zlib_stored(filtered)));
        v.extend(chunk(b"IEND", &[]));
        v
    }

    fn forward(ft: u8, row: &[u8], prev: &[u8], bpp: usize) -> Vec<u8> {
        (0..row.len())
            .map(|i| {
                let a = if i >= bpp { row[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                let sub = match ft {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    _ => paeth(a, b, c),
                };
                row[i].wrapping_sub(sub)
            })
            .collect()
    }

    /// Filters every row with `pick(row index)` and prefixes the filter byte.
    fn filtered(raw: &[u8], stride: usize, bpp: usize, pick: impl Fn(usize) -> u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut prev = vec![0u8; stride];
        for (y, row) in raw.chunks(stride).enumerate() {
            let ft = pick(y);
            out.push(ft);
            out.extend(forward(ft, row, &prev, bpp));
            prev = row.to_vec();
        }
        out
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn noise(rng: &mut Rng, n: usize) -> Vec<u8> {
        (0..n).map(|_| rng.next() as u8).collect()
    }

    fn build(w: u32, h: u32, ct: u8, raw: &[u8], pick: impl Fn(usize) -> u8) -> Vec<u8> {
        let ch = match ct {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        };
        let mut mid = Vec::new();
        if ct == 3 {
            mid.push(chunk(b"PLTE", &palette16()));
        }
        let f = filtered(raw, w as usize * ch, ch, pick);
        assemble(&ihdr(w, h, 8, ct, 0), &mid, &f)
    }

    fn palette16() -> Vec<u8> {
        (0..16u8).flat_map(|i| [i * 10, i * 5, 255 - i]).collect()
    }

    fn expected(ct: u8, raw: &[u8]) -> Vec<u8> {
        let pal = palette16();
        match ct {
            0 => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            2 => raw
                .chunks(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            3 => raw
                .iter()
                .flat_map(|&i| {
                    let k = usize::from(i) * 3;
                    [pal[k], pal[k + 1], pal[k + 2], 255]
                })
                .collect(),
            4 => raw
                .chunks(2)
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            _ => raw.to_vec(),
        }
    }

    fn sample(rng: &mut Rng, ct: u8, n: usize) -> Vec<u8> {
        if ct == 3 {
            (0..n).map(|_| rng.below(16) as u8).collect()
        } else {
            noise(rng, n)
        }
    }

    fn chans(ct: u8) -> usize {
        match ct {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    #[test]
    fn crc_known() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn every_colour_type_and_filter() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        for ct in [0u8, 2, 3, 4, 6] {
            for ft in 0..=4u8 {
                let (w, h) = (7u32, 5u32);
                let raw = sample(&mut rng, ct, w as usize * h as usize * chans(ct));
                let png = build(w, h, ct, &raw, |_| ft);
                let img = decode_png(&png).unwrap_or_else(|e| panic!("ct {ct} ft {ft}: {e}"));
                assert_eq!((img.width, img.height), (w, h));
                assert_eq!(img.rgba, expected(ct, &raw), "ct {ct} ft {ft}");
            }
            // mixed filters row by row
            let raw = sample(&mut rng, ct, 9 * 11 * chans(ct));
            let png = build(9, 11, ct, &raw, |y| (y % 5) as u8);
            assert_eq!(decode_png(&png).unwrap().rgba, expected(ct, &raw));
        }
    }

    #[test]
    fn exact_pixels() {
        let raw = [10, 20, 30, 40, 50, 60];
        let png = build(2, 1, 2, &raw, |_| 0);
        assert_eq!(
            decode_png(&png).unwrap().rgba,
            [10, 20, 30, 255, 40, 50, 60, 255]
        );
        let png = build(1, 2, 4, &[7, 100, 9, 5], |_| 2);
        assert_eq!(decode_png(&png).unwrap().rgba, [7, 7, 7, 100, 9, 9, 9, 5]);
    }

    #[test]
    fn transparency_chunks() {
        // palette alpha for the first two entries only
        let mut mid = vec![chunk(b"PLTE", &palette16()), chunk(b"tRNS", &[0, 128])];
        let png = assemble(&ihdr(3, 1, 8, 3, 0), &mid, &[0, 0, 1, 2]);
        let img = decode_png(&png).unwrap();
        assert_eq!(img.rgba[3], 0);
        assert_eq!(img.rgba[7], 128);
        assert_eq!(img.rgba[11], 255);
        // too many alpha entries
        mid[1] = chunk(b"tRNS", &[0u8; 17]);
        let png = assemble(&ihdr(1, 1, 8, 3, 0), &mid, &[0, 0]);
        assert!(decode_png(&png).is_err());
        // grey key colour
        let mid = vec![chunk(b"tRNS", &[0, 42])];
        let png = assemble(&ihdr(2, 1, 8, 0, 0), &mid, &[0, 42, 43]);
        let img = decode_png(&png).unwrap();
        assert_eq!((img.rgba[3], img.rgba[7]), (0, 255));
        // 16-bit key that cannot match 8-bit samples
        let mid = vec![chunk(b"tRNS", &[1, 42])];
        let png = assemble(&ihdr(1, 1, 8, 0, 0), &mid, &[0, 42]);
        assert_eq!(decode_png(&png).unwrap().rgba[3], 255);
        // RGB key colour
        let mid = vec![chunk(b"tRNS", &[0, 1, 0, 2, 0, 3])];
        let png = assemble(&ihdr(2, 1, 8, 2, 0), &mid, &[0, 1, 2, 3, 1, 2, 4]);
        let img = decode_png(&png).unwrap();
        assert_eq!((img.rgba[3], img.rgba[7]), (0, 255));
        // wrong length
        let mid = vec![chunk(b"tRNS", &[0, 1, 0])];
        let png = assemble(&ihdr(1, 1, 8, 2, 0), &mid, &[0, 1, 2, 3]);
        assert!(decode_png(&png).is_err());
    }

    #[test]
    fn oversize_input_refused() {
        let big = vec![0u8; MAX_PNG_BYTES + 1];
        assert!(decode_png(&big).unwrap_err().0.contains("64 MiB"));
    }

    #[test]
    fn dimension_bounds() {
        let e = |w, h| {
            let mut v = SIGNATURE.to_vec();
            v.extend(chunk(b"IHDR", &ihdr(w, h, 8, 6, 0)));
            decode_png(&v).unwrap_err().0
        };
        assert!(e(8193, 1).contains("8192"));
        assert!(e(1, 8193).contains("8192"));
        assert!(e(8192, 8192).contains("pixels"));
        assert!(e(8192, 2049).contains("pixels"));
        assert!(e(0, 5).contains("zero"));
        assert!(e(5, 0).contains("zero"));
        assert!(e(u32::MAX, u32::MAX).contains("8192"));
    }

    #[test]
    fn max_pixels_boundary_is_not_a_pixel_error() {
        // 8192 x 2048 is exactly MAX_PIXELS: passes the header, fails later
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IHDR", &ihdr(8192, 2048, 8, 6, 0)));
        v.extend(chunk(b"IEND", &[]));
        assert!(decode_png(&v).unwrap_err().0.contains("missing image data"));
    }

    #[test]
    fn unsupported_formats_say_so() {
        let msg = |depth, ct, il| {
            let mut v = SIGNATURE.to_vec();
            v.extend(chunk(b"IHDR", &ihdr(2, 2, depth, ct, il)));
            decode_png(&v).unwrap_err().0
        };
        assert!(msg(16, 6, 0).contains("16-bit"));
        assert!(msg(4, 3, 0).contains("below 8"));
        assert!(msg(8, 6, 1).contains("Adam7"));
        assert!(msg(8, 5, 0).contains("colour type"));
        assert!(msg(8, 6, 2).contains("interlace"));
        let mut d = ihdr(2, 2, 8, 6, 0);
        d[10] = 1;
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IHDR", &d));
        assert!(decode_png(&v).unwrap_err().0.contains("compression"));
        d[10] = 0;
        d[11] = 1;
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IHDR", &d));
        assert!(decode_png(&v).unwrap_err().0.contains("filter method"));
    }

    #[test]
    fn framing_errors() {
        let good = build(2, 2, 6, &[1; 16], |_| 0);
        assert!(decode_png(&good).is_ok());
        // bad signature
        let mut v = good.clone();
        v[1] = b'X';
        assert!(decode_png(&v).unwrap_err().0.contains("signature"));
        // bad CRC in IHDR (byte 29 is its last CRC byte)
        let mut v = good.clone();
        v[29] ^= 1;
        assert!(decode_png(&v).unwrap_err().0.contains("CRC"));
        // chunk length past the end
        let mut v = good.clone();
        v[8..12].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
        assert!(decode_png(&v).unwrap_err().0.contains("length"));
        // truncated at every point
        for n in 0..good.len() {
            assert!(decode_png(&good[..n]).is_err(), "cut {n}");
        }
        // IHDR not first
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IEND", &[]));
        assert!(decode_png(&v).unwrap_err().0.contains("IHDR"));
        // unknown critical chunk
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IHDR", &ihdr(1, 1, 8, 0, 0)));
        v.extend(chunk(b"ABCD", &[]));
        assert!(decode_png(&v).unwrap_err().0.contains("critical"));
        // unknown ancillary chunk is skipped
        let png = assemble(&ihdr(1, 1, 8, 0, 0), &[chunk(b"tEXt", b"k\0v")], &[0, 9]);
        assert!(decode_png(&png).is_ok());
        // missing IEND
        let mut v = good.clone();
        v.truncate(v.len() - 12);
        assert!(decode_png(&v).unwrap_err().0.contains("truncated"));
    }

    #[test]
    fn palette_errors() {
        // index 16 with a 16 entry palette
        let png = assemble(
            &ihdr(1, 1, 8, 3, 0),
            &[chunk(b"PLTE", &palette16())],
            &[0, 16],
        );
        assert!(decode_png(&png).unwrap_err().0.contains("palette index"));
        // no PLTE
        let png = assemble(&ihdr(1, 1, 8, 3, 0), &[], &[0, 0]);
        assert!(decode_png(&png).unwrap_err().0.contains("PLTE"));
        // PLTE of length 4
        let png = assemble(
            &ihdr(1, 1, 8, 3, 0),
            &[chunk(b"PLTE", &[1, 2, 3, 4])],
            &[0, 0],
        );
        assert!(decode_png(&png).is_err());
    }

    #[test]
    fn data_length_must_match() {
        let png = assemble(&ihdr(2, 2, 8, 0, 0), &[], &[0, 1, 2, 0, 3]);
        let e = decode_png(&png).unwrap_err();
        assert!(e.0.contains("size limit") || e.0.contains("length"));
        let png = assemble(&ihdr(2, 2, 8, 0, 0), &[], &[0, 1, 2, 0]);
        assert!(decode_png(&png).unwrap_err().0.contains("wrong length"));
        let png = assemble(&ihdr(2, 2, 8, 0, 0), &[], &[0, 1, 2, 0, 3, 4]);
        assert!(decode_png(&png).is_ok());
        // bad filter type
        let png = assemble(&ihdr(1, 1, 8, 0, 0), &[], &[5, 0]);
        assert!(decode_png(&png).unwrap_err().0.contains("filter type"));
    }

    #[test]
    fn concatenated_idat() {
        let z = zlib_stored(&[0, 1, 2, 3, 4, 5, 6, 7]);
        let (a, b) = z.split_at(5);
        let mut v = SIGNATURE.to_vec();
        v.extend(chunk(b"IHDR", &ihdr(7, 1, 8, 0, 0)));
        v.extend(chunk(b"IDAT", a));
        v.extend(chunk(b"IDAT", b));
        v.extend(chunk(b"IEND", &[]));
        let img = decode_png(&v).unwrap();
        assert_eq!(img.rgba.len(), 28);
        assert_eq!(&img.rgba[24..], &[7, 7, 7, 255]);
    }

    fn fix_crcs(v: &mut [u8]) {
        let mut pos = 8usize;
        while pos + 12 <= v.len() {
            let len = u32::from_be_bytes([v[pos], v[pos + 1], v[pos + 2], v[pos + 3]]) as usize;
            let Some(end) = (pos + 8).checked_add(len) else {
                break;
            };
            if end + 4 > v.len() {
                break;
            }
            let c = crc32(&v[pos + 4..end]).to_be_bytes();
            v[end..end + 4].copy_from_slice(&c);
            pos = end + 4;
        }
    }

    fn mutate(rng: &mut Rng, src: &[u8]) -> Vec<u8> {
        let mut v = src.to_vec();
        for _ in 0..=rng.below(3) {
            if v.is_empty() {
                v.push(rng.next() as u8);
                continue;
            }
            let at = rng.below(v.len());
            match rng.below(5) {
                0 => v[at] = rng.next() as u8,
                1 => v[at] ^= 1 << rng.below(8),
                2 => v.truncate(at),
                3 => v.insert(at, rng.next() as u8),
                _ => {
                    let end = (at + 1 + rng.below(8)).min(v.len());
                    v.drain(at..end);
                }
            }
        }
        v
    }

    #[test]
    fn mutation_fuzz_never_panics() {
        let mut rng = Rng(0xD1B5_4A32_D192_ED03);
        // (width, height, colour type, filtered rows)
        let mut specs: Vec<(u32, u32, u8, Vec<u8>)> = Vec::new();
        let mut seeds: Vec<Vec<u8>> = Vec::new();
        for ct in [0u8, 2, 3, 4, 6] {
            let (w, h) = (6u32, 5u32);
            let ch = chans(ct);
            let raw = sample(&mut rng, ct, w as usize * h as usize * ch);
            let f = filtered(&raw, w as usize * ch, ch, |y| (y % 5) as u8);
            seeds.push(build(w, h, ct, &raw, |y| (y % 5) as u8));
            specs.push((w, h, ct, f));
        }
        let (mut ok, mut err) = (0usize, 0usize);
        let iterations = 10_000;
        for i in 0..iterations {
            let k = i % seeds.len();
            let png = match i % 4 {
                0 | 1 => {
                    let mut m = mutate(&mut rng, &seeds[k]);
                    if i % 4 == 1 {
                        fix_crcs(&mut m);
                    }
                    m
                }
                _ => {
                    // mutate the filtered rows, keep zlib and CRCs valid
                    let (w, h, ct, f) = &specs[k];
                    let mut f2 = mutate(&mut rng, f);
                    if let Some(b) = f2.get_mut(rng.below(f.len())) {
                        *b = (rng.next() % 7) as u8;
                    }
                    let mut mid = Vec::new();
                    if *ct == 3 {
                        mid.push(chunk(b"PLTE", &palette16()));
                    }
                    assemble(&ihdr(*w, *h, 8, *ct, 0), &mid, &f2)
                }
            };
            match decode_png(&png) {
                Ok(img) => {
                    ok += 1;
                    assert_eq!(img.rgba.len(), img.width as usize * img.height as usize * 4);
                }
                Err(_) => err += 1,
            }
        }
        assert_eq!(ok + err, iterations);
        assert!(ok > 0 && err > 0);
    }

    #[test]
    fn large_pictures_are_reduced_to_the_ceiling() {
        let img = Image {
            width: 5,
            height: 3,
            rgba: (0..15)
                .flat_map(|i| [i as u8 * 10, 0, 0, if i == 0 { 0 } else { 255 }])
                .collect(),
        };
        assert_eq!(reduce(img.clone(), 15), img);
        let r = reduce(img, 6);
        assert_eq!((r.width, r.height), (3, 2));
        assert_eq!(r.rgba.len(), 3 * 2 * 4);
        // Block (0,0) holds pixels 0, 1, 5, 6; pixel 0 is transparent and lends no red.
        assert_eq!(r.rgba[0], ((10 + 50 + 60) / 3) as u8);
        assert_eq!(r.rgba[3], (3 * 255 / 4) as u8);
        // The last column's blocks are one pixel wide: pixels 4 and 9.
        assert_eq!(r.rgba[8], 65);
        let one = reduce(r, 1);
        assert_eq!((one.width, one.height), (1, 1));
    }
}
