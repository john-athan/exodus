//! Layout pages (`docs/format/layout.md`): a window of one layer without axes or plots, whose
//! annotations of kind 0x23 are windows and pictures placed on the page. Its texts, lines and
//! boxes are annotations like a graph's and are decoded with them (`graph.rs`).

use crate::decode::Decoder;
use crate::error::Result;
use crate::fields::Fields;
use crate::records::{Block2, LayerRec, WindowRec};
use exodus_model::{Picture, Placed, Rect, Window, WindowId};

/// The window header's state byte says a layout page (its two state bits cleared). It agrees
/// with the template name `LAYOUT` or `Layout` in all 9 615 windows of the corpus, and holds
/// for a template saved under another name.
pub(crate) fn is_layout(w: &WindowRec) -> bool {
    w.header
        .payload
        .get(0x32)
        .is_some_and(|b| b & !0x03 == 0x18)
}

/// The page and layer frame of the layout being decoded, in page units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Page {
    size: [f64; 2],
    /// Left, top, width, height.
    frame: [f64; 4],
}

impl Page {
    pub(crate) fn new(layer: &LayerRec, size: [f64; 2]) -> Page {
        let h = Fields::new(&layer.header, "layout layer header");
        let at = |o| h.i16(o).map_or(0.0, f64::from);
        let (l, t) = (at(0x71), at(0x73));
        Page {
            size,
            frame: [l, t, past(l, at(0x75)) - l, past(t, at(0x77)) - t],
        }
    }
}

/// The far edge of a rectangle whose near edge is `near`, stored as an i16 that wraps around
/// on pages of more than 32 767 units (`23953876__Single  body comparison.opju` Layout1 is
/// 44 608 wide).
pub(crate) fn past(near: f64, far: f64) -> f64 {
    near + (far - near).rem_euclid(65536.0)
}

/// Left, top, right, bottom of an annotation in page units (header 0x03). On a layout page the
/// stored i16 may have wrapped; the position fractions at 0x13 and 0x1B say which turn is meant.
pub(crate) fn rect(h: &Fields<'_>, page: Option<&Page>) -> Result<[f64; 4]> {
    let mut r = [0.0; 4];
    for (v, at) in r.iter_mut().zip([0x03, 0x05, 0x07, 0x09]) {
        *v = f64::from(h.i16(at)?);
    }
    let Some(p) = page else {
        return Ok(r);
    };
    let attach = h.u8(0x28).map_or(0, |a| a & 0x0F);
    let fraction = [h.f64(0x13), h.f64(0x1B)];
    for k in 0..2 {
        let far = r[k + 2] - r[k];
        if let Ok(f) = fraction[k]
            && f.is_finite()
            && matches!(attach, 0 | 1)
        {
            let near = match attach {
                1 => f * p.size[k],
                _ => p.frame[k] + f * p.frame[k + 2],
            };
            let turns = ((near - r[k]) / 65536.0).round().clamp(-4.0, 4.0);
            r[k] += turns * 65536.0;
        }
        r[k + 2] = r[k] + far.rem_euclid(65536.0);
    }
    Ok(r)
}

/// A device independent bitmap as Origin stores a pasted picture (block 1 byte 0 is 4): the
/// 40 byte header, the palette, then rows from the bottom, each padded to four bytes.
pub(crate) fn dib(b: &[u8]) -> std::result::Result<crate::png::Image, String> {
    let u32_at = |o: usize| {
        b.get(o..o + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
            .ok_or("it is shorter than its header")
    };
    let (header, w, h) = (u32_at(0)?, u32_at(4)? as i32, u32_at(8)? as i32);
    let bits = (u32_at(14)? & 0xFFFF) as usize;
    // Compression 3 (`BI_BITFIELDS`) with the usual masks of 32 bits says nothing new: three
    // masks stand between the header and the pixels (`19533297__BandAlignment` Graph12).
    let masks = match u32_at(16)? {
        0 => 0,
        3 if bits == 32
            && [u32_at(40)?, u32_at(44)?, u32_at(48)?] == [0x00FF_0000, 0xFF00, 0xFF] =>
        {
            12
        }
        _ => return Err("its bitmap is compressed or of a kind not read".into()),
    };
    if header != 40 || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err("its bitmap is compressed or of a kind not read".into());
    }
    let (top_down, w, h) = (h < 0, w.unsigned_abs(), h.unsigned_abs());
    if w == 0
        || h == 0
        || w > crate::png::MAX_DIMENSION
        || h > crate::png::MAX_DIMENSION
        || u64::from(w) * u64::from(h) > crate::png::MAX_PIXELS as u64
    {
        return Err(format!("its size of {w} x {h} pixels is out of range"));
    }
    let (w, h) = (w as usize, h as usize);
    let colours = if bits <= 8 {
        match u32_at(32)? as usize {
            0 => 1 << bits,
            n if n <= 1 << bits => n,
            _ => return Err("its palette is too long".into()),
        }
    } else {
        0
    };
    let pixels = 40 + masks + colours * 4;
    let palette = b
        .get(40..40 + colours * 4)
        .ok_or("its palette is cut off")?;
    let stride = (w * bits).div_ceil(32) * 4;
    let rows = b
        .get(pixels..pixels + stride * h)
        .ok_or("its pixels are cut off")?;
    // The fourth byte of a 32 bit pixel is its alpha where any pixel has one set
    // (`22937353__AchE_docking.opju` Layout1: a structure on a clear ground, white in
    // Origin's preview); all zero, it is unused.
    let alpha = bits == 32 && rows.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let at = if top_down { y } else { h - 1 - y };
        let row = &rows[at * stride..(at + 1) * stride];
        for x in 0..w {
            // Five bits each of red, green and blue.
            if bits == 16 {
                let v = u16::from_le_bytes([row[2 * x], row[2 * x + 1]]);
                let five = |s: u16| {
                    let c = (v >> s) & 31;
                    ((c << 3) | (c >> 2)) as u8
                };
                rgba.extend_from_slice(&[five(10), five(5), five(0), 255]);
                continue;
            }
            let bgr = match bits {
                24 => &row[x * 3..x * 3 + 3],
                32 => &row[x * 4..x * 4 + 3],
                _ => {
                    let per = 8 / bits;
                    let shift = (per - 1 - x % per) * bits;
                    let i = usize::from(row[x / per] >> shift) & ((1 << bits) - 1);
                    palette
                        .get(i * 4..i * 4 + 3)
                        .ok_or("a pixel is outside its palette")?
                }
            };
            let a = if alpha { row[x * 4 + 3] } else { 255 };
            rgba.extend_from_slice(&[bgr[2], bgr[1], bgr[0], a]);
        }
    }
    Ok(crate::png::reduce(
        crate::png::Image {
            width: w as u32,
            height: h as u32,
            rgba,
        },
        crate::png::KEEP_PIXELS,
    ))
}

impl Decoder<'_> {
    /// The windows placed on a layout layer and the bitmaps pasted on it. Block 1 byte 0 of an
    /// annotation of kind 0x23 says what it is: 6 a window, named at the start of block 2; 4 a
    /// bitmap; 7 an enhanced metafile; 8 a PNG (decoded with a graph's) or
    /// settings. Windows are resolved by [`Decoder::resolve_layouts`].
    pub(crate) fn placed(
        &mut self,
        layer: &LayerRec,
        gname: &str,
        to_pt: &dyn Fn(f64) -> f64,
    ) -> Result<(Vec<Placed>, Vec<Picture>)> {
        let mut windows = Vec::new();
        let mut pictures = Vec::new();
        let page = self.layout;
        let frame = page.map_or([0.0; 4], |p| p.frame);
        for a in &layer.annotations {
            let h = Fields::new(&a.header, "layout object header");
            let kind = h.u8(0x02).unwrap_or(0);
            if !matches!(kind, 0x23 | 0x33) || h.u8(0x28).is_ok_and(|b| b & 0x10 != 0) {
                continue;
            }
            let name = self.annotation_name(a)?;
            let [l, t, r, b] = rect(&h, page.as_ref())?;
            let at = Rect {
                x: to_pt(l),
                y: to_pt(t),
                width: to_pt(r - l),
                height: to_pt(b - t),
            };
            let Block2::Data(data) = &a.block2 else {
                continue;
            };
            match a.block1.payload.first() {
                Some(6) => windows.push(Placed {
                    frame: at,
                    name: self.cp.decode_cstr(&data.payload),
                    window: None,
                }),
                // A bitmap (4) or a metafile (7).
                Some(4 | 7) if frame[2] > 0.0 && frame[3] > 0.0 => {
                    let frac =
                        |x: f64, y: f64| ((x - frame[0]) / frame[2], (y - frame[1]) / frame[3]);
                    match crate::picture::read(&data.payload) {
                        Ok(content) => {
                            let (picture, missed) = content.place(frac(l, t), frac(r, b));
                            if !missed.is_empty() {
                                let missed = missed.join(", ");
                                self.warn(
                                    a.header.offset,
                                    gname,
                                    format!(
                                        "embedded picture {name:?} not drawn in full: {missed}"
                                    ),
                                );
                            }
                            pictures.push(picture);
                        }
                        Err(why) => {
                            self.warn(
                                a.header.offset,
                                gname,
                                format!("embedded picture {name:?} not drawn: {why}"),
                            );
                            windows.push(undrawn(at, &name));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok((windows, pictures))
    }

    /// Whether the reader left a part of the window `name` out.
    fn left_out(&self, name: &str) -> bool {
        use crate::fidelity::{Fidelity, classify_warning};
        self.warnings.iter().any(|w| {
            w.severity == exodus_model::Severity::Gap
                && w.subject.eq_ignore_ascii_case(name)
                && matches!(
                    classify_warning(&w.message).0,
                    Fidelity::Incomplete | Fidelity::Unsupported
                )
        })
    }

    /// Points every placed window of every layout page at the window of its name, and warns
    /// about what is not drawn as Origin draws it. A name the project does not have keeps its
    /// frame.
    pub(crate) fn resolve_layouts(&mut self, windows: &mut [Option<Window>]) {
        let known: Vec<(String, WindowId, Target)> = windows
            .iter()
            .flatten()
            .map(|w| {
                let target = match w {
                    Window::Graph(g) if g.layout.is_none() && !g.layers.is_empty() => {
                        Target::Graph(g.width / g.height)
                    }
                    Window::Graph(g) if g.layout.is_none() => Target::Undecoded,
                    Window::Workbook(_) => Target::Sheet,
                    _ => Target::Other,
                };
                (w.name().to_ascii_lowercase(), w.id(), target)
            })
            .collect();
        let mut notes = Vec::new();
        for w in windows.iter_mut().flatten() {
            let Window::Graph(g) = w else { continue };
            for p in g.layout.iter_mut().flatten() {
                // An object that is not a window says so in its name (see `undrawn`).
                if p.name.ends_with(UNDRAWN) {
                    continue;
                }
                let key = p.name.to_ascii_lowercase();
                let found = known.iter().find(|k| k.0 == key);
                p.window = found.map(|k| k.1);
                let why = match found.map(|k| k.2) {
                    // The place of a graph has its page's shape unless the page changed
                    // since, or the name is an old one that another graph has now
                    // (`18746519__source data.opju` Layout5: `Graph29A` is stored for the
                    // graph now named Graph29).
                    Some(Target::Graph(shape)) => {
                        let ratio = p.frame.width / p.frame.height / shape;
                        if (ratio - 1.0).abs() > 0.02 {
                            "drawn in a place of another shape than its page: it may not be the one Origin shows"
                        } else if self.left_out(&p.name) {
                            "a graph with parts left out, so not drawn whole (see its warnings)"
                        } else {
                            continue;
                        }
                    }
                    Some(Target::Undecoded) => "a graph Exodus cannot draw; not drawn",
                    Some(Target::Sheet) => "a worksheet table, which is not drawn yet",
                    Some(Target::Other) => "a window that cannot be shown on a page; not drawn",
                    None => "not a window of this project; not drawn",
                };
                notes.push((g.name.clone(), format!("layout object {:?}: {why}", p.name)));
            }
        }
        for (name, message) in notes {
            let at = self
                .rf
                .windows
                .iter()
                .find(|w| self.window_name(w).is_ok_and(|n| n == name))
                .map_or(0, |w| w.header.offset);
            self.warn(at, &name, message);
        }
    }
}

/// What a placed name turns out to be.
#[derive(Clone, Copy)]
enum Target {
    /// A graph, with its page's width over height.
    Graph(f64),
    Undecoded,
    Sheet,
    Other,
}

const UNDRAWN: &str = " (not drawn)";

fn undrawn(frame: Rect, name: &str) -> Placed {
    Placed {
        frame,
        name: format!("{name}{UNDRAWN}"),
        window: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(w: i32, h: i32, bits: u16) -> Vec<u8> {
        let mut b = vec![0u8; 40];
        b[0] = 40;
        b[4..8].copy_from_slice(&w.to_le_bytes());
        b[8..12].copy_from_slice(&h.to_le_bytes());
        b[12] = 1;
        b[14..16].copy_from_slice(&bits.to_le_bytes());
        b
    }

    #[test]
    fn a_bitmap_reads_from_the_bottom_row_up_and_keeps_a_set_alpha() {
        let mut b = header(1, 2, 24);
        b.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        assert_eq!(dib(&b).unwrap().rgba, [6, 5, 4, 255, 3, 2, 1, 255]);
        let mut b = header(2, 1, 32);
        b.extend([1, 2, 3, 0, 4, 5, 6, 9]);
        assert_eq!(dib(&b).unwrap().rgba, [3, 2, 1, 0, 6, 5, 4, 9]);
        let mut b = header(1, 1, 32);
        b.extend([1, 2, 3, 0]);
        assert_eq!(dib(&b).unwrap().rgba, [3, 2, 1, 255]);
    }

    #[test]
    fn a_bitmap_cut_off_or_too_large_is_refused() {
        assert!(dib(&header(100_000, 100_000, 24)).is_err());
        assert!(dib(&header(2, 2, 24)).is_err());
        assert!(dib(&header(2, 2, 8)).is_err());
        assert!(dib(&[40, 0]).is_err());
    }

    #[test]
    fn a_rectangle_past_32767_units_is_unwrapped() {
        assert_eq!(past(0.0, -20928.0), 44608.0);
        assert_eq!(past(10.0, 20.0), 20.0);
    }
}
