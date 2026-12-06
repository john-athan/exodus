//! Labels attached to a data point: Origin's "Annotation" tool and data labels made with the
//! Data Reader write a text whose `$(x)` and `$(y)` show the point's values, and a leader line
//! from the point to the text.
//!
//! The link is not in the text. It sits in the graph window's storage record (the raw record
//! after the window header), an attribute tree with a `Connectors` node: the name with its
//! length byte (`13 "Connectors"`), then `04 01 <varint c> <u8> <u32 d>` and an LZ4 block of
//! `c - 4` bytes that expands to `d` (the shape of the `_MSER_STRINGS_PSET` node, see
//! [`crate::opju_strings`]). Expanded, it is a list of tagged records (`u32 size`, `u32 tag`
//! of the form `xx 11 11 11`). Each connector starts with tag `3a 11 11 11` (`06 00 01 00`
//! after it) and holds two ends, tag `39 11 11 11` (`02 00 01 00`, then u32 object, u32 row,
//! u32 curve): the data point (object the layer's id, header u32 0x101; row from 0; curve the
//! index of the curve record in the layer from 0, hidden curves counted) and the text (object
//! the text's id, header u32 0x67; row and curve `ff ff ff ff`). Tag `14 11 11 11` holds the
//! line as drawn: u32 0x0C the count of values (4), then from 0x14 the two ends as fractions of
//! the layer frame from its top-left corner, x then y.
//!
//! Proof: `17598552__Figure S3 + Figure 4.opju` Graph41 links `Text`, `Text1`, `Text2` to rows
//! 9083, 12804 and 15929 of its only curve (`PENTPLAOHL33A` J and K: (3010, 527.2455743),
//! (4065.46, 68423.01474), (5074.77, 103645.499008)); the thumbnail shows "(3010, 527.24557)",
//! "(4065.46, 68423.01474)" and "(5074.77, 103645.49901)". `15485514__Abs_Spectrum_...opju`
//! Graph5 links 22 texts across two layers to curves 1 to 3 (curve 0 is hidden): row 25 of
//! curve 1 (`Book1` A) is 215, row 24 of curve 2 (`Book2` A) is 214, labelled "215" and "214".

use crate::blob::varint;
use crate::opju_tree::lz4;

const NAME: &[u8] = b"\x13Connectors";
const CONNECTOR: [u8; 8] = [0x3A, 0x11, 0x11, 0x11, 0x06, 0x00, 0x01, 0x00];
const END: [u8; 8] = [0x39, 0x11, 0x11, 0x11, 0x02, 0x00, 0x01, 0x00];
const LINE: [u8; 4] = [0x14, 0x11, 0x11, 0x11];
/// More expanded bytes than any window needs: the corpus's largest node is 10 752 bytes.
const MAX_EXPANDED: usize = 1 << 22;
const NONE: u32 = u32::MAX;

/// One leader: a data point, the text it labels and the line between them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Connector {
    /// The id of the point's layer (layer header u32 0x101).
    pub layer: u32,
    /// The point's row, from 0.
    pub row: u32,
    /// The index of the point's curve record in the layer, from 0.
    pub curve: u32,
    /// The id of the text (text header u32 0x67).
    pub text: u32,
    /// The line's ends as frame fractions from the top-left, when stored.
    pub line: Option<((f64, f64), (f64, f64))>,
}

fn u32_at(p: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        p.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn f64_at(p: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(
        p.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

/// The expanded `Connectors` node of a window storage record, or `None`.
fn node(storage: &[u8]) -> Option<Vec<u8>> {
    let at = storage.windows(NAME.len()).position(|w| w == NAME)? + NAME.len();
    if storage.get(at..at + 2)? != [0x04, 0x01] {
        return None;
    }
    let (c, q) = varint(storage, at + 2)?;
    let d = u32_at(storage, q + 1)? as usize;
    if d > MAX_EXPANDED {
        return None;
    }
    // `c` counts `d` and the block.
    let c = usize::try_from(c).ok()?.checked_sub(4)?;
    let start = q + 5;
    let src = storage.get(start..start.checked_add(c)?)?;
    // `lz4` refuses a size the input cannot hold before it allocates.
    lz4(src, d, 0).ok()
}

/// Every connector of a window whose two ends are a data point and a text.
pub(crate) fn connectors(storage: &[u8]) -> Vec<Connector> {
    let Some(n) = node(storage) else {
        return Vec::new();
    };
    let starts: Vec<usize> = n
        .windows(CONNECTOR.len())
        .enumerate()
        .filter(|(_, w)| *w == CONNECTOR)
        .map(|(i, _)| i)
        .collect();
    let mut out = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let e = starts.get(k + 1).copied().unwrap_or(n.len());
        let part = &n[s..e];
        let ends: Vec<(u32, u32, u32)> = part
            .windows(END.len())
            .enumerate()
            .filter(|(_, w)| *w == END)
            .filter_map(|(i, _)| {
                Some((
                    u32_at(part, i + 8)?,
                    u32_at(part, i + 12)?,
                    u32_at(part, i + 16)?,
                ))
            })
            .take(2)
            .collect();
        let point = ends.iter().find(|e| e.1 != NONE);
        let text = ends.iter().find(|e| e.1 == NONE);
        let (Some(&(layer, row, curve)), Some(&(text, _, _))) = (point, text) else {
            continue;
        };
        let line = part
            .windows(LINE.len())
            .position(|w| w == LINE)
            .filter(|&i| u32_at(part, i + 0x0C) == Some(4))
            .and_then(|i| {
                let v = [0, 8, 16, 24].map(|o| f64_at(part, i + 0x14 + o));
                match v {
                    [Some(a), Some(b), Some(c), Some(d)]
                        if [a, b, c, d].iter().all(|x| x.is_finite()) =>
                    {
                        Some(((a, b), (c, d)))
                    }
                    _ => None,
                }
            });
        out.push(Connector {
            layer,
            row,
            curve,
            text,
            line,
        });
    }
    out
}

/// Origin's `$(x)` and `$(y)` of a point label: rounded to 5 decimals, trailing zeros
/// dropped. Proof: Graph41 above, "527.24557" for 527.2455743, "3010" for 3010, "103645.49901"
/// for 103645.499008; `20443906__Figure 6 _ DSC.opju` Graph2 "180.5".
fn point_value(v: f64) -> String {
    let s = format!("{v:.5}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// `text` with `$(x)`, `$(y)` (and `$(x, fmt)`, `$(y, fmt)` in a format
/// [`crate::graph`]'s label variables know) replaced by the point's values; a value that is
/// `None` keeps its variable.
pub(crate) fn substitute_point(
    text: &str,
    x: Option<f64>,
    y: Option<f64>,
    format: &dyn Fn(f64, &str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find("$(") {
        out.push_str(&rest[..p]);
        let tail = &rest[p..];
        let Some(close) = tail.find(')') else {
            rest = tail;
            break;
        };
        let body = &tail[2..close];
        let (var, fmt) = match body.split_once(',') {
            Some((v, f)) => (v.trim(), f.trim()),
            None => (body.trim(), ""),
        };
        let value = match var {
            "x" | "X" => x,
            "y" | "Y" => y,
            _ => None,
        };
        let s = value.and_then(|v| {
            if fmt.is_empty() {
                Some(point_value(v))
            } else {
                format(v, fmt)
            }
        });
        match s {
            Some(s) => out.push_str(&s),
            None => out.push_str(&tail[..=close]),
        }
        rest = &tail[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A storage record holding `expanded` as a `Connectors` node, the LZ4 block all literals.
    fn storage(expanded: &[u8]) -> Vec<u8> {
        let mut block = vec![0xF0];
        let mut extra = expanded.len() - 15;
        while extra >= 255 {
            block.push(255);
            extra -= 255;
        }
        block.push(extra as u8);
        block.extend(expanded);
        let mut p = b"\x01\x0bSYSTEM\x00\x00\x00".to_vec();
        p.extend(NAME);
        p.extend([0x04, 0x01]);
        let mut c = block.len() + 4;
        while c >= 0x80 {
            p.push((c as u8) | 0x80);
            c >>= 7;
        }
        p.push(c as u8);
        p.push(0x02);
        p.extend((expanded.len() as u32).to_le_bytes());
        p.extend(block);
        p
    }

    fn end(obj: u32, row: u32, curve: u32) -> Vec<u8> {
        let mut v = END.to_vec();
        for x in [obj, row, curve, 1, 8, 0, 0] {
            v.extend(x.to_le_bytes());
        }
        v
    }

    fn connector(layer: u32, row: u32, curve: u32, text: u32, line: [f64; 4]) -> Vec<u8> {
        let mut v = CONNECTOR.to_vec();
        v.extend([0; 12]);
        v.extend(end(layer, row, curve));
        v.extend(end(text, NONE, NONE));
        v.extend(LINE);
        v.extend([0, 0, 1, 0, 0, 0, 0, 0, 4, 0, 0, 0, 2, 0, 0, 0]);
        for x in line {
            v.extend(x.to_le_bytes());
        }
        v
    }

    #[test]
    fn reads_point_text_and_line() {
        // Graph41's third connector.
        let mut n = vec![0x3B, 0x11, 0x11, 0x11, 1, 0, 1, 0, 3, 0, 0, 0];
        n.extend(connector(0x5EF, 0x237B, 0, 0x5F2, [0.23, 0.91, 0.17, 0.44]));
        n.extend(connector(
            0x5EF,
            15929,
            0,
            0x9FA,
            [0.4505, 0.1132, 0.4507, 0.1053],
        ));
        let c = connectors(&storage(&n));
        assert_eq!(c.len(), 2);
        assert_eq!(
            c[1],
            Connector {
                layer: 0x5EF,
                row: 15929,
                curve: 0,
                text: 0x9FA,
                line: Some(((0.4505, 0.1132), (0.4507, 0.1053))),
            }
        );
    }

    #[test]
    fn a_size_past_the_bound_or_the_input_is_refused() {
        let mut s = storage(&connector(1, 2, 0, 3, [0.0; 4]));
        let at = s.windows(NAME.len()).position(|w| w == NAME).unwrap() + NAME.len() + 2;
        // The varint of `c` takes two bytes here; `d` follows a flag byte.
        let d_at = at + 2 + 1;
        s[d_at..d_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(connectors(&s).is_empty());
        let mut s = storage(&connector(1, 2, 0, 3, [0.0; 4]));
        s[d_at..d_at + 4].copy_from_slice(&((MAX_EXPANDED as u32) - 1).to_le_bytes());
        assert!(connectors(&s).is_empty());
        // A block length past the record.
        let mut s = storage(&connector(1, 2, 0, 3, [0.0; 4]));
        s[at] = 0xFF;
        s[at + 1] = 0x7F;
        assert!(connectors(&s).is_empty());
    }

    #[test]
    fn a_connector_without_a_text_end_is_skipped() {
        let mut v = CONNECTOR.to_vec();
        v.extend(end(1, 2, 0));
        v.extend(end(1, 3, 0));
        v.extend([0; 16]);
        assert!(connectors(&storage(&v)).is_empty());
    }

    #[test]
    fn point_values_as_origin_writes_them() {
        assert_eq!(point_value(527.2455743012974), "527.24557");
        assert_eq!(point_value(3010.0), "3010");
        assert_eq!(point_value(103645.49900759794), "103645.49901");
        assert_eq!(point_value(-0.000001), "0");
        let f = |_: f64, _: &str| None;
        assert_eq!(
            substitute_point("($(x), $(Y)) $(z) $(x, %q)", Some(215.0), Some(3.05), &f),
            "(215, 3.05) $(z) $(x, %q)"
        );
        assert_eq!(substitute_point("$(x)", None, Some(1.0), &f), "$(x)");
    }
}
