//! How a colour scale is laid out and labelled, from the second block of its `SPECTRUM`
//! annotation: the head (`obz4` ...) and the settings [`crate::graph`] takes the title from.
//!
//! | Field | Where | Proof |
//! | --- | --- | --- |
//! | Upright | head 0x18, bit 0x01 | clear in `21819240__Raman_data.opju` Graph5 alone, whose bar lies above the map |
//! | Levels chosen by Origin | head 0x18, bit 0x02 | see the next row |
//! | Levels from one label to the next | head u16 0x26, when that bit is clear | `20121878__Fig 4 ... D0 1` Graph6: 10 of its 50 levels, labelled 0.1000, 1.750, 7.200, 16.67, 26.13, 35.60 |
//! | Title above the bar, not along it | head 0x18, bit 0x10 | set in `21819240` Graph5 and all of `20121878` |
//! | First and last level only | the byte before `80 a0 c7 01 00 02`, bit 0x40 | seen in four graphs of one unpublished file; no public file has it |
//! | Title size | settings, a varint at 17 (hidden title) or 19, in 1/20 pt | 440, 22 pt, in all public proofs above, whose titles stand larger than the tick labels |
//! | Title hidden | settings 14 to 16 are zero | `20405232__original data.opju` Graph24 stores `%(?R,@LM)` and shows none |
//! | Tick labels | from `82 80 <varint flags> ff ff 03 50 00 f4 03 00`: flags bit 0x04 right of or below the bar, bit 0x20000 fixed decimals; then a string (divide by), u16, u32 decimals, a string (number format: `*4` four significant digits, `.0` no decimals), `10 00`, a string (formula in x) | `20405232` Graph24: flags 0x2280C, 2 decimals, "P*2", labelled -0.77 to 1.00; `21819240` Graph5: 0x280C, `*4`, labelled -0.4850 to 1.005 |

use crate::blob::varint;
use crate::function::Formula;

const TICKS: [u8; 8] = [0xFF, 0xFF, 0x03, 0x50, 0x00, 0xF4, 0x03, 0x00];
const ENDS: [u8; 6] = [0x80, 0xA0, 0xC7, 0x01, 0x00, 0x02];
/// Decimals a label can have; a larger count is not one.
const MAX_DECIMALS: u32 = 15;

/// The number format of the labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Digits {
    Significant(usize),
    Decimals(usize),
}

#[derive(Debug, Default)]
pub(crate) struct ScaleStyle {
    pub horizontal: bool,
    pub labels_left: bool,
    pub title_beside: bool,
    pub title_hidden: bool,
    /// In points; 0 when not found.
    pub title_size: f64,
    every: Option<usize>,
    ends_only: bool,
    divide_by: Option<f64>,
    formula: Option<Formula>,
    digits: Option<Digits>,
    /// The significant digits of the format, also where the decimals are fixed.
    significant: Option<usize>,
}

fn find(b: &[u8], needle: &[u8]) -> Option<usize> {
    b.windows(needle.len()).position(|w| w == needle)
}

/// A string with its length byte.
fn text(b: &[u8], at: usize) -> Option<&str> {
    let n = usize::from(*b.get(at)?);
    std::str::from_utf8(b.get(at + 1..at + 1 + n)?).ok()
}

/// Reads the layout and the labels; `None` when the block is not laid out as described.
pub(crate) fn style(block: &[u8], settings: &[u8]) -> Option<ScaleStyle> {
    if !block.starts_with(b"obz4") {
        return None;
    }
    let kind = *block.get(0x18)?;
    let every = usize::from(u16::from_le_bytes([*block.get(0x26)?, *block.get(0x27)?]));
    let t = find(settings, &TICKS)?;
    // The flags take 2 or 3 bytes.
    let flags = (4..=5).find_map(|n| {
        let at = t.checked_sub(n)?;
        let (v, end) = varint(settings, at + 2)?;
        (settings.get(at..at + 2)? == [0x82, 0x80] && end == t).then_some(v)
    })?;
    let mut s = ScaleStyle {
        horizontal: kind & 1 == 0,
        labels_left: flags & 4 == 0,
        title_beside: kind & 0x10 == 0,
        title_hidden: settings.get(14..17) == Some(&[0, 0, 0]),
        title_size: [17, 19]
            .into_iter()
            .find_map(|at| {
                let (v, end) = varint(settings, at)?;
                (settings.get(end..end + 3)? == [0xF1, 0xC0, 0x01]).then_some(v as f64 / 20.0)
            })
            .filter(|s| (1.0..=500.0).contains(s))
            .unwrap_or(0.0),
        every: (kind & 2 == 0 && every > 0).then_some(every),
        ends_only: find(settings, &ENDS)
            .and_then(|p| settings.get(p.checked_sub(1)?))
            .is_some_and(|b| b & 0x40 != 0),
        ..ScaleStyle::default()
    };
    let factor = text(settings, t + TICKS.len())?;
    s.divide_by = crate::graph::eval_factor(factor).filter(|f| f.is_finite() && *f != 0.0);
    let at = t + TICKS.len() + 1 + factor.len();
    // The format stands behind the decimals; its place moves by a byte or two.
    let format = (at + 4..at + 9).find_map(|p| {
        let f = text(settings, p)?.trim_start_matches('P');
        let n = f.strip_prefix(['*', '.'])?.parse::<usize>().ok()?;
        (n <= MAX_DECIMALS as usize).then_some((p, f.starts_with('*'), n))
    });
    if let Some((p, significant, n)) = format {
        s.digits = Some(if significant {
            s.significant = Some(n.max(1));
            Digits::Significant(n.max(1))
        } else {
            Digits::Decimals(n)
        });
        let p = p + 1 + usize::from(settings[p]);
        if settings.get(p..p + 2) == Some(&[0x10, 0]) {
            s.formula = text(settings, p + 2)
                .filter(|f| !f.is_empty())
                .and_then(|f| Formula::parse(f).ok());
        }
    }
    if flags & 0x2_0000 != 0 {
        let d = settings.get(at + 2..at + 6)?;
        let d = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
        if d <= MAX_DECIMALS {
            s.digits = Some(Digits::Decimals(d as usize));
        }
    }
    Some(s)
}

impl ScaleStyle {
    /// The labelled levels, by index, with their texts.
    pub fn labels(&self, levels: &[f64], decimal_comma: bool) -> Vec<(usize, String)> {
        let Some(last) = levels.len().checked_sub(1).filter(|&n| n > 0) else {
            return Vec::new();
        };
        let every = match self.every {
            _ if self.ends_only => last,
            Some(n) => n,
            None => last.div_ceil(5),
        };
        let shown = |v: f64| {
            let v = v / self.divide_by.unwrap_or(1.0);
            self.formula.as_ref().map_or(v, |f| f.eval(v))
        };
        let picked: Vec<(usize, f64)> = (0..=last)
            .filter(|&i| i % every == 0 || i == last)
            .map(|i| (i, shown(levels[i])))
            .collect();
        let largest = picked.iter().map(|(_, v)| v.abs()).fold(0.0, f64::max);
        let scientific = largest > 0.0 && !(1e-3..1e6).contains(&largest);
        picked
            .into_iter()
            .map(|(i, v)| {
                let t = if scientific {
                    exponent(v, self.significant.unwrap_or(4))
                } else {
                    number(v, self.digits)
                };
                (
                    i,
                    if decimal_comma {
                        t.replace('.', ",")
                    } else {
                        t
                    },
                )
            })
            .collect()
    }
}

/// `v` with halves rounded away from zero, as on the axes; Rust's formatting rounds them to even.
fn half_up(v: f64, decimals: usize) -> f64 {
    let k = 10f64.powi(decimals as i32);
    let r = (v * k).round() / k;
    if r.is_finite() { r } else { v }
}

/// `2.1406E-09`: this many decimals and a two-digit exponent; zero is `0`.
fn exponent(v: f64, decimals: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let e = v.abs().log10().floor() as i32;
    let v = half_up(v / 10f64.powi(e), decimals) * 10f64.powi(e);
    let s = format!("{v:.decimals$e}");
    let (mantissa, e) = s.split_once('e').unwrap_or((&s, "0"));
    let (sign, digits) = e.strip_prefix('-').map_or(('+', e), |d| ('-', d));
    format!("{mantissa}E{sign}{digits:0>2}")
}

fn number(v: f64, digits: Option<Digits>) -> String {
    let decimals = match digits {
        Some(Digits::Decimals(d)) => d,
        // "0.000" beside "50.00" and "250.0" in 22207821 Graph4.
        Some(Digits::Significant(n)) if v == 0.0 => n - 1,
        Some(Digits::Significant(n)) => {
            let e = v.abs().log10().floor() as i64;
            usize::try_from(n as i64 - 1 - e).unwrap_or(0)
        }
        // As many as the value needs, at most four.
        None => (0..4)
            .find(|&d| {
                let k = 10f64.powi(d as i32);
                ((v * k).round() - v * k).abs() < 1e-6 * k
            })
            .unwrap_or(4),
    };
    let t = format!("{:.decimals$}", half_up(v, decimals));
    // No "-0".
    match t.strip_prefix('-') {
        Some(p) if p.bytes().all(|b| matches!(b, b'0' | b'.')) => p.to_string(),
        _ => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block with the head byte 0x18 and the level count, and settings with the tick labels.
    fn read(kind: u8, every: u8, flags: &[u8], factor: &str, rest: &[u8]) -> ScaleStyle {
        let mut b = b"obz4".to_vec();
        b.resize(0x40, 0);
        (b[0x18], b[0x26]) = (kind, every);
        let mut s = vec![1; 20];
        s.extend([0x88]);
        s.extend(ENDS);
        s.extend([0x82, 0x80]);
        s.extend(flags);
        s.extend(TICKS);
        s.push(factor.len() as u8);
        s.extend(factor.as_bytes());
        s.extend(rest);
        for n in 0..s.len() {
            let _ = style(&b, &s[..n]);
        }
        style(&b, &s).expect("a style")
    }

    fn texts(s: &ScaleStyle, levels: &[f64]) -> Vec<String> {
        s.labels(levels, false).into_iter().map(|l| l.1).collect()
    }

    #[test]
    fn labels_as_origin_writes_them() {
        // Every second level, divided, no decimals, left of an upright bar.
        let rest = b"\0\0\0\0\0\0\x02*2\x10\0\0";
        let s = read(0x61, 2, &[0x88, 0xD0, 0x08], "2E-12", rest);
        assert!(s.labels_left && s.title_beside && !s.horizontal && !s.title_hidden);
        let l = [1.6e-11, 9e-11, 1.725e-10, 4e-10, 6.42e-10];
        assert_eq!(texts(&s, &l), ["8", "86", "321"]);
        // Four significant digits, below a lying bar, levels chosen here.
        let s = read(0x72, 1, &[0x8C, 0x50], "", b"\0\0\0\0\x05\x02*4\x10\0\0");
        assert!(s.horizontal && !s.labels_left && !s.title_beside);
        assert_eq!(
            texts(&s, &[-0.485, 0.111, 1.005]),
            ["-0.4850", "0.1110", "1.005"]
        );
        assert_eq!(texts(&s, &[0.0, 2.1406e-9]), ["0", "2.1406E-09"]);
        assert_eq!(texts(&s, &[0.0, 50.0, 250.0]), ["0.000", "50.00", "250.0"]);
        // Halves go up, but only halves.
        let s = read(
            0x61,
            1,
            &[0x88, 0xD0, 0x08],
            "",
            b"\0\0\0\0\0\0\x02*2\x10\0\0",
        );
        assert_eq!(texts(&s, &[126.5, 164.49999999999997]), ["127", "164"]);
        assert_eq!(texts(&s, &[3.5e15, 7.425e16]), ["3.50E+15", "7.43E+16"]);
        // A formula.
        let rest = b"\0\0\0\0\0\0\x02*4\x10\0\x061.5*x \x01";
        let s = read(0x63, 1, &[0x8C, 0xD0, 0x08], "", rest);
        assert_eq!(texts(&s, &[-0.1, 100.0]), ["0", "150"]);
    }

    #[test]
    fn a_block_of_another_shape_has_no_style() {
        assert!(style(b"", b"").is_none());
        assert!(style(&[0; 64], &TICKS).is_none());
        assert!(ScaleStyle::default().labels(&[], false).is_empty());
    }
}
