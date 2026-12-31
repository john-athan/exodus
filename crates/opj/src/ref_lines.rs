//! The reference lines of a layer's axes and the shading between them (the axis dialog's
//! "Reference Lines" tab), as `.opju` keeps them: the `_cart_object` entry of the layer's
//! extra record is an LZ4 block of length-prefixed records, one per line, after one block of
//! settings per axis. See `docs/format/graph-objects.md`, "Reference lines".

use exodus_model::{Anchor, Axis, Rgba, Shape, ShapeKind};

/// Every line's record holds these bytes after its length and first tag, around one byte
/// that says which of its properties are stored.
const RECORD: [&[u8]; 2] = [&[0x04], &[0x01, 0x04, 0x80, 0x02, 0xC0, 0x01]];
const ENTRY: &[u8] = b"_cart_object\x05\x01";
/// Larger than any list of reference lines; a size read from a file is bounded by it.
const MAX_BLOCK: usize = 1 << 20;

const BEGIN: u8 = 2;
const END: u8 = 4;

#[derive(Debug, PartialEq)]
struct Line {
    value: f64,
    /// 0 a line of the user's, 2 the axis begin, 4 the axis end.
    kind: u8,
    /// The line has a format of its own, with which it is drawn; the others are not.
    drawn: bool,
    /// Line style (0 solid), colour and width in 1/500 pt.
    style: u64,
    stroke: u64,
    width: u64,
    /// The line of the same axis up to which the shading goes.
    fill_to: Option<usize>,
    /// The shading's opacity, 0 to 255: 64 shows magenta as (255, 191, 255).
    alpha: u8,
    colour: u64,
}

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..63).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= u64::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some(v);
        }
    }
    None
}

/// A record after its fixed head: `<style> <colour> <width> <own format> <4 bytes> <value>
/// <?> <fill to> <alpha> <fill colour> <kind> .. "All"`.
fn line(record: &[u8]) -> Option<Line> {
    const FIXED: &[u8] = &[0xF8, 0x00, 0x00, 0x03, 0x04];
    let mut at = record.windows(FIXED.len()).position(|w| w == FIXED)? + FIXED.len();
    // A colour with no style of its own has a zero byte for the style.
    let style = varint(record, &mut at)?;
    let stroke = varint(record, &mut at)?;
    let width = varint(record, &mut at)?;
    let drawn = *record.get(at)? == 1;
    at += 1;
    // Four more bytes of zero, which some records leave out.
    at += record
        .get(at..)?
        .iter()
        .take(4)
        .take_while(|&&b| b == 0)
        .count();
    // The value: a tag `9 n + 8` and the top `n` bytes of the double; 0 is `64` or nothing.
    let tag = *record.get(at)?;
    let mut value = 0.0;
    if tag == 0x64 {
        at += 1;
    } else if (17..=80).contains(&tag) && (tag - 8) % 9 == 0 {
        let n = usize::from((tag - 8) / 9);
        let mut le = [0u8; 8];
        le[8 - n..].copy_from_slice(record.get(at + 1..at + 1 + n)?);
        value = f64::from_le_bytes(le);
        at += 1 + n;
    }
    varint(record, &mut at)?;
    let fill = varint(record, &mut at)?;
    let alpha = *record.get(at)?;
    at += 1;
    let colour = varint(record, &mut at)?;
    let kind = *record.get(at)?;
    if record.get(at + 2..at + 7)? != b"\x00\x03All" || !value.is_finite() {
        return None;
    }
    Some(Line {
        value,
        kind,
        drawn,
        style,
        stroke,
        width,
        // Zigzag: -1 (stored 1) is no shading.
        fill_to: (fill % 2 == 0)
            .then(|| usize::try_from(fill / 2).ok())
            .flatten(),
        alpha,
        colour,
    })
}

/// The lines of each axis that has any.
fn axes(block: &[u8]) -> Vec<Vec<Line>> {
    let mut out: Vec<Vec<Line>> = Vec::new();
    let [mark, head] = RECORD;
    for (at, _) in block
        .windows(2 + head.len())
        .enumerate()
        .filter(|(_, w)| w.starts_with(mark) && w.ends_with(head))
    {
        let Some(start) = at.checked_sub(1) else {
            continue;
        };
        let Some(length) = start.checked_sub(1).map(|i| usize::from(block[i])) else {
            continue;
        };
        let Some(l) = block.get(start..start + length).and_then(line) else {
            continue;
        };
        match out.last_mut() {
            Some(axis) if l.kind != BEGIN => axis.push(l),
            _ => out.push(vec![l]),
        }
    }
    out
}

/// The unpacked block of the layer's reference lines, if the extra record has one.
fn unpack(extra: &[u8]) -> Option<Vec<u8>> {
    let mut at = extra.windows(ENTRY.len()).position(|w| w == ENTRY)? + ENTRY.len();
    let stored = usize::try_from(varint(extra, &mut at)?).ok()?;
    at += 1;
    let want = u32::from_le_bytes(extra.get(at..at + 4)?.try_into().ok()?) as usize;
    let block = extra.get(at + 4..at.checked_add(stored)?)?;
    if want > MAX_BLOCK {
        return None;
    }
    crate::opju_tree::lz4(block, want, at).ok()
}

/// The reference lines of a layer, by axis.
#[derive(Debug, Default)]
pub(crate) struct RefLines(Vec<Vec<Line>>);

impl RefLines {
    pub(crate) fn read(extra: &[u8]) -> Option<RefLines> {
        let lines = axes(&unpack(extra)?);
        (!lines.is_empty()).then_some(RefLines(lines))
    }

    /// The shaded regions as rectangles on the axis values (to the frame where they end at
    /// an end of an axis), and what is not drawn.
    pub(crate) fn shapes(&self, x: &Axis, y: &Axis) -> (Vec<Shape>, Vec<String>) {
        let (mut shapes, mut warnings) = (Vec::new(), Vec::new());
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-300);
        for (index, lines) in self.0.iter().enumerate() {
            // The first two lines of an axis stand at its ends and so name it.
            let ends_of = |a: &Axis| {
                matches!(lines.as_slice(), [b, e, ..]
                    if b.kind == BEGIN && e.kind == END
                        && near(b.value, a.from) && near(e.value, a.to))
            };
            // An axis range edited since leaves the stored ends behind: of two groups the
            // first is x, a single one belongs to the axis whose ends are nearer.
            let off = |a: &Axis| match lines.as_slice() {
                [b, e, ..] => {
                    ((b.value - a.from).abs() + (e.value - a.to).abs()) / (a.to - a.from).abs()
                }
                _ => f64::INFINITY,
            };
            let vertical = match (ends_of(x), ends_of(y)) {
                (true, false) => true,
                (false, true) => false,
                _ if self.0.len() > 1 => index == 0,
                _ => off(x) <= off(y),
            };
            let name = if vertical { "x" } else { "y" };
            // The axis's own begin and end lines stand on the frame whatever the range.
            let place = |l: &Line| match l.kind {
                BEGIN => f64::NEG_INFINITY,
                END => f64::INFINITY,
                _ => l.value,
            };
            for l in lines {
                let corner = |v: f64, o: f64| if vertical { (v, o) } else { (o, v) };
                // A line beyond the range is kept: the layout leaves it out until the range
                // reaches it.
                if l.kind == 0 && l.drawn {
                    match stroke(l) {
                        Some((colour, width, dash)) => shapes.push(Shape {
                            kind: ShapeKind::Line,
                            anchor: Anchor::Data,
                            from: corner(l.value, f64::NEG_INFINITY),
                            to: corner(l.value, f64::INFINITY),
                            color: Some(colour),
                            width,
                            dash,
                            ..Shape::default()
                        }),
                        None => warnings.push(format!(
                            "the reference line of the {name} axis at {} is not drawn",
                            l.value
                        )),
                    }
                }
                let Some(to) = l.fill_to.and_then(|i| lines.get(i)) else {
                    continue;
                };
                let Some(colour) = direct(l.colour) else {
                    warnings.push(format!(
                        "the shading of the {name} axis from {} to {} is not drawn",
                        l.value, to.value
                    ));
                    continue;
                };
                let Rgba(r, g, b, _) = colour;
                shapes.push(Shape {
                    kind: ShapeKind::Rectangle,
                    anchor: Anchor::Data,
                    from: corner(place(l), f64::NEG_INFINITY),
                    to: corner(place(to), f64::INFINITY),
                    fill: Some(Rgba(r, g, b, l.alpha)),
                    ..Shape::default()
                });
            }
        }
        (shapes, warnings)
    }
}

/// An index into Origin's colour list, or a direct colour `0x01BBGGRR`.
fn direct(c: u64) -> Option<Rgba> {
    match u8::try_from(c) {
        Ok(index) => exodus_model::indexed_color(index),
        Err(_) => {
            let [r, g, b, 1] = u32::try_from(c).ok()?.to_le_bytes() else {
                return None;
            };
            Some(Rgba(r, g, b, 255))
        }
    }
}

/// Colour, width in points and dashes of a line that is drawn.
fn stroke(l: &Line) -> Option<(Rgba, f64, Vec<f64>)> {
    const AUTOMATIC: u64 = 0xFFFF_FFF7;
    let colour = match l.stroke {
        AUTOMATIC => Rgba(0, 0, 0, 255),
        c => direct(c)?,
    };
    // The two stored forms seen for a dashed line: `17864264` Graph68 and the `24531040`
    // typhoon windows. Other styles are not known.
    let code = match l.style {
        0 => 0,
        0x4_0000 | 0x200_0000 => 1,
        _ => return None,
    };
    let dash = crate::graph::dash_pattern(code)?;
    let width = u16::try_from(l.width).ok().filter(|&w| w > 0)?;
    Some((colour, f64::from(width) / 500.0, dash.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(value: &[u8], own: u8, fill: u8, colour: u8, kind: u8) -> Vec<u8> {
        let mut r = vec![0x0D];
        r.extend([0x04, 0x17]);
        r.extend(RECORD[1]);
        // Style 1 (dashed), colour 3 (blue), 0.5 pt.
        r.extend([0x0D, 0x80, 0x05, 0xF8, 0x00, 0x00, 0x03, 0x04]);
        r.extend([0x80, 0x80, 0x10, 3, 0xFA, 0x01, own, 0, 0, 0, 0]);
        r.extend(value);
        r.extend([1, fill, 0x40, colour, kind, 1, 0, 3]);
        r.extend(b"All\0");
        let mut out = vec![r.len() as u8];
        out.extend(r);
        out
    }

    #[test]
    fn shading_between_two_lines_of_an_axis() {
        // 0 to 100 with a line at 30, shaded back to the begin in red.
        let mut block = record(&[], 0, 1, 18, BEGIN);
        block.extend(record(&[0x1A, 0x59, 0x40], 0, 1, 18, END));
        block.extend(record(&[0x1A, 0x3E, 0x40], 0, 0, 1, 0));
        let lines = RefLines(axes(&block));
        let axis = |from, to| Axis {
            from,
            to,
            ..Axis::default()
        };
        let (shapes, warnings) = lines.shapes(&axis(0.0, 100.0), &axis(-1.0, 1.0));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(shapes.len(), 1);
        let (low, high) = (f64::NEG_INFINITY, f64::INFINITY);
        // The begin line stands on the frame, and so do the sides across.
        assert_eq!((shapes[0].from, shapes[0].to), ((30.0, low), (low, high)));
        assert_eq!(shapes[0].fill, Some(Rgba(255, 0, 0, 0x40)));

        // A line with its own format at 50 is drawn.
        block.extend(record(&[0x1A, 0x49, 0x40], 1, 1, 18, 0));
        let (shapes, _) = RefLines(axes(&block)).shapes(&axis(0.0, 100.0), &axis(-1.0, 1.0));
        let line = shapes.last().unwrap();
        assert_eq!(
            (line.kind, line.from, line.to),
            (ShapeKind::Line, (50.0, low), (50.0, high))
        );
        assert_eq!(line.color, exodus_model::indexed_color(3));
        assert_eq!((line.width, line.dash.as_slice()), (0.5, &[4.0, 2.0][..]));
    }

    #[test]
    fn sizes_from_the_file_are_bounded() {
        let mut extra = ENTRY.to_vec();
        extra.extend([9, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0]);
        assert!(unpack(&extra).is_none());
        assert!(RefLines::read(&extra[..ENTRY.len() + 1]).is_none());
    }
}
