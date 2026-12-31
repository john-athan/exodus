//! Bounded decoder for baseline JPEG (sequential Huffman, 8 bit, grey or colour), the form of
//! the photographs pasted into graphs. Progressive and arithmetic files are refused.

use crate::png::{Image, MAX_DIMENSION, MAX_PIXELS};

#[derive(Default, Clone)]
struct Huffman {
    /// Per length 1..=16: the first code, the index of its symbol, and how many there are.
    first: [(u32, u32, u32); 17],
    symbols: Vec<u8>,
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    quant: usize,
    dc: usize,
    ac: usize,
    last_dc: i32,
    /// Samples, `stride` to a row.
    plane: Vec<u8>,
    stride: usize,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    acc: u32,
    n: u32,
}

impl Bits<'_> {
    /// The next bit; zeros once a marker or the end is reached, as other decoders pad.
    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            let byte = match self.data.get(self.at) {
                Some(0xFF) if self.data.get(self.at + 1) == Some(&0) => {
                    self.at += 2;
                    0xFF
                }
                Some(0xFF) | None => 0,
                Some(&b) => {
                    self.at += 1;
                    b
                }
            };
            self.acc = u32::from(byte);
            self.n = 8;
        }
        self.n -= 1;
        (self.acc >> self.n) & 1
    }

    fn symbol(&mut self, t: &Huffman) -> Result<u8, &'static str> {
        let mut code = 0;
        for &(first, index, count) in &t.first[1..] {
            code = (code << 1) | self.bit();
            if code >= first && code - first < count {
                return t
                    .symbols
                    .get((index + code - first) as usize)
                    .copied()
                    .ok_or("its Huffman table is short");
            }
        }
        Err("a code is in no Huffman table")
    }

    /// `n` bits read as JPEG's signed magnitude.
    fn value(&mut self, n: u32) -> i32 {
        let mut v = 0i32;
        for _ in 0..n {
            v = (v << 1) | self.bit() as i32;
        }
        if n > 0 && v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The inverse cosine transform of one block, by rows then columns.
fn idct(block: &[f32; 64], cos: &[[f32; 8]; 8], out: &mut [u8], stride: usize) {
    let mut mid = [0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            mid[y * 8 + x] = (0..8).map(|u| cos[x][u] * block[y * 8 + u]).sum();
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let v: f32 = (0..8).map(|u| cos[y][u] * mid[u * 8 + x]).sum();
            out[y * stride + x] = (v + 128.5).clamp(0.0, 255.0) as u8;
        }
    }
}

pub(crate) fn decode(b: &[u8]) -> Result<Image, &'static str> {
    if b.get(..2) != Some(&[0xFF, 0xD8][..]) {
        return Err("it is not a JPEG file");
    }
    let mut quant = [[0u16; 64]; 4];
    let mut huff: [Huffman; 8] = Default::default();
    let mut comps: Vec<Component> = Vec::new();
    let (mut width, mut height, mut restart) = (0usize, 0usize, 0usize);
    let mut at = 2;
    loop {
        let marker = *b.get(at + 1).ok_or("it is cut short")?;
        if b[at] != 0xFF {
            return Err("a marker is missing");
        }
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let len = b
            .get(at + 2..at + 4)
            .map(|x| usize::from(u16::from_be_bytes([x[0], x[1]])))
            .filter(|&n| n >= 2)
            .ok_or("it is cut short")?;
        let seg = b.get(at + 4..at + 2 + len).ok_or("it is cut short")?;
        at += 2 + len;
        match marker {
            0xDB => {
                let mut s = seg;
                while let Some((&info, rest)) = s.split_first() {
                    let wide = info >> 4 != 0;
                    let size = if wide { 128 } else { 64 };
                    let data = rest.get(..size).ok_or("a quantisation table is cut")?;
                    let table = &mut quant[usize::from(info & 3)];
                    for (i, q) in table.iter_mut().enumerate() {
                        *q = if wide {
                            u16::from_be_bytes([data[2 * i], data[2 * i + 1]])
                        } else {
                            u16::from(data[i])
                        };
                    }
                    s = &rest[size..];
                }
            }
            0xC4 => {
                let mut s = seg;
                while let Some((&info, rest)) = s.split_first() {
                    let counts = rest.get(..16).ok_or("a Huffman table is cut")?;
                    let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
                    let symbols = rest.get(16..16 + total).ok_or("a Huffman table is cut")?;
                    let mut t = Huffman {
                        symbols: symbols.to_vec(),
                        ..Default::default()
                    };
                    let (mut code, mut index) = (0u32, 0u32);
                    for (l, &c) in counts.iter().enumerate() {
                        t.first[l + 1] = (code, index, u32::from(c));
                        code = (code + u32::from(c)) << 1;
                        index += u32::from(c);
                    }
                    huff[usize::from((info >> 4) & 1) * 4 + usize::from(info & 3)] = t;
                    s = &rest[16 + total..];
                }
            }
            0xC0 | 0xC1 => {
                if seg.len() < 6 || seg[0] != 8 {
                    return Err("its samples are not 8 bit");
                }
                height = usize::from(u16::from_be_bytes([seg[1], seg[2]]));
                width = usize::from(u16::from_be_bytes([seg[3], seg[4]]));
                let n = usize::from(seg[5]);
                if !matches!(n, 1 | 3) || seg.len() < 6 + 3 * n {
                    return Err("it is neither grey nor three colours");
                }
                if width == 0
                    || height == 0
                    || width > MAX_DIMENSION as usize
                    || height > MAX_DIMENSION as usize
                    || width * height > MAX_PIXELS
                {
                    return Err("its size is out of range");
                }
                comps = seg[6..6 + 3 * n]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| Component {
                        id: c[0],
                        h: usize::from(c[1] >> 4),
                        v: usize::from(c[1] & 15),
                        quant: usize::from(c[2] & 3),
                        dc: 0,
                        ac: 4,
                        last_dc: 0,
                        plane: Vec::new(),
                        stride: 0,
                    })
                    .collect();
                if comps
                    .iter()
                    .any(|c| !(1..=4).contains(&c.h) || !(1..=4).contains(&c.v))
                {
                    return Err("its sampling factors are out of range");
                }
            }
            0xC2..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return Err("it is a progressive or arithmetic JPEG");
            }
            0xDD => {
                restart = seg
                    .get(..2)
                    .map_or(0, |x| usize::from(u16::from_be_bytes([x[0], x[1]])));
            }
            0xDA => {
                let n = usize::from(*seg.first().ok_or("its scan is cut")?);
                if comps.is_empty() || n != comps.len() || seg.len() < 1 + 2 * n {
                    return Err("its scan does not hold every component");
                }
                for s in seg[1..1 + 2 * n].as_chunks::<2>().0 {
                    let c = comps
                        .iter_mut()
                        .find(|c| c.id == s[0])
                        .ok_or("its scan names an unknown component")?;
                    c.dc = usize::from(s[1] >> 4 & 3);
                    c.ac = 4 + usize::from(s[1] & 3);
                }
                break;
            }
            _ => {}
        }
    }
    let (hmax, vmax) = comps
        .iter()
        .fold((1, 1), |(h, v), c| (h.max(c.h), v.max(c.v)));
    // A scan of one component is not interleaved: its blocks stand for themselves.
    if comps.len() == 1 {
        (comps[0].h, comps[0].v) = (1, 1);
    }
    let (hmax, vmax) = if comps.len() == 1 {
        (1, 1)
    } else {
        (hmax, vmax)
    };
    let (across, down) = (width.div_ceil(8 * hmax), height.div_ceil(8 * vmax));
    for c in &mut comps {
        c.stride = across * c.h * 8;
        c.plane = vec![0; c.stride * down * c.v * 8];
    }
    let mut cos = [[0f32; 8]; 8];
    for (x, row) in cos.iter_mut().enumerate() {
        for (u, v) in row.iter_mut().enumerate() {
            let scale = if u == 0 {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            let angle = (2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0;
            *v = 0.5 * scale * angle.cos();
        }
    }
    let mut bits = Bits {
        data: b,
        at,
        acc: 0,
        n: 0,
    };
    let mut mcu = 0usize;
    for my in 0..down {
        for mx in 0..across {
            if restart > 0 && mcu > 0 && mcu.is_multiple_of(restart) {
                bits.n = 0;
                // Past the `RSTn` marker.
                if bits.data.get(bits.at) == Some(&0xFF) {
                    bits.at += 2;
                }
                comps.iter_mut().for_each(|c| c.last_dc = 0);
            }
            mcu += 1;
            for c in &mut comps {
                for by in 0..c.v {
                    for bx in 0..c.h {
                        let q = &quant[c.quant];
                        let mut block = [0f32; 64];
                        let n = bits.symbol(&huff[c.dc])?;
                        c.last_dc = c.last_dc.wrapping_add(bits.value(u32::from(n.min(15))));
                        block[0] = c.last_dc as f32 * f32::from(q[0]);
                        let mut k = 1;
                        while k < 64 {
                            let s = bits.symbol(&huff[c.ac])?;
                            let (run, size) = (usize::from(s >> 4), u32::from(s & 15));
                            if size == 0 {
                                if run != 15 {
                                    break;
                                }
                                k += 16;
                                continue;
                            }
                            k += run;
                            if k >= 64 {
                                return Err("a block runs over");
                            }
                            block[ZIGZAG[k]] = bits.value(size) as f32 * f32::from(q[k]);
                            k += 1;
                        }
                        let at = (my * c.v + by) * 8 * c.stride + (mx * c.h + bx) * 8;
                        idct(&block, &cos, &mut c.plane[at..], c.stride);
                    }
                }
            }
        }
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let sample = |c: &Component| c.plane[y * c.v / vmax * c.stride + x * c.h / hmax];
            let luma = f32::from(sample(&comps[0]));
            let rgb = if comps.len() == 1 {
                [luma; 3]
            } else {
                let cb = f32::from(sample(&comps[1])) - 128.0;
                let cr = f32::from(sample(&comps[2])) - 128.0;
                [
                    luma + 1.402 * cr,
                    luma - 0.344_136 * cb - 0.714_136 * cr,
                    luma + 1.772 * cb,
                ]
            };
            rgba.extend(rgb.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8));
            rgba.push(255);
        }
    }
    Ok(Image {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One grey block of 8 by 8: every coefficient zero, so every pixel is 128.
    fn tiny() -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
        b.extend([1; 64]);
        b.extend([0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0]);
        for class in [0x00, 0x10] {
            b.extend([0xFF, 0xC4, 0, 20, class, 1]);
            b.extend([0; 15]);
            b.push(0);
        }
        b.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0, 0x3F, 0xFF, 0xD9]);
        b
    }

    #[test]
    fn a_grey_block_and_its_truncations() {
        let b = tiny();
        let img = decode(&b).unwrap();
        assert_eq!((img.width, img.height), (8, 8));
        assert!(img.rgba.chunks(4).all(|p| p == [128, 128, 128, 255]));
        (0..b.len()).for_each(|n| {
            let _ = decode(&b[..n]);
        });
        // A progressive frame is refused.
        let mut p = b;
        p[72] = 0xC2;
        assert!(decode(&p).is_err());
    }
}
