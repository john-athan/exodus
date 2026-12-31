//! The polygons, polylines and significance brackets drawn on a graph (annotation kind 0x23,
//! `Polygon<n>`, `Polyline<n>`, `Bracket`): the style and the corners in block 2.
//! Layout and proof: `docs/format/graph-objects.md`, "Polygons and polylines".

/// Records tagged `11 11 11 xx` open the block; the corners follow their `14 11 11 11` tag.
const CORNERS: [u8; 4] = [0x14, 0x11, 0x11, 0x11];
/// The fill record of a polygon, at 0x34.
const FILL: [u8; 4] = [0x12, 0x11, 0x11, 0x11];

/// What block 2 says, the colours still as colour fields.
#[derive(Debug, PartialEq)]
pub(crate) struct Poly {
    /// Line width in points.
    pub width: f64,
    pub style: u8,
    pub colour: [u8; 4],
    /// A polygon's fill; `None` for a polyline.
    pub fill: Option<[u8; 4]>,
    /// The corners, placed as the object's attachment says.
    pub points: Vec<(f64, f64)>,
    /// A polyline's arrow heads, begin and end: code, then width and length as stored.
    pub heads: [(u8, u32, u32); 2],
}

/// Reads a polygon's or polyline's block 2; `Err` says what is not there. An arrow code is one
/// byte: the three after it are not set (`19818494__Hydrogenolysis-PG_Data`).
pub(crate) fn parse(b: &[u8]) -> Result<Poly, &'static str> {
    if b.get(..4).is_none_or(|t| t[1..] != [0x11; 3]) {
        return Err("its contents are not a shape record");
    }
    let four = |o: usize| -> Result<[u8; 4], &'static str> {
        b.get(o..o + 4)
            .and_then(|x| x.try_into().ok())
            .ok_or("its record is cut short")
    };
    let width = b.get(0x1A..0x1C).ok_or("its record is cut short")?;
    let mut heads = [(0, 0, 0); 2];
    let fill = if four(0x34)? == FILL {
        Some(four(0x40)?)
    } else {
        for (head, at) in heads.iter_mut().zip([0x54, 0x64]) {
            *head = (
                four(at)?[0],
                u32::from_le_bytes(four(at + 4)?),
                u32::from_le_bytes(four(at + 8)?),
            );
        }
        None
    };
    let tag = (0x34..b.len().saturating_sub(4))
        .find(|&i| b[i..i + 4] == CORNERS)
        .ok_or("it has no record of corners")?;
    let n = u32::from_le_bytes(four(tag + 0x10)?) as usize;
    let data = b.get(tag + 0x14..).unwrap_or_default();
    if n < 2 || n > data.len() / 16 {
        return Err("its corner count does not fit its record");
    }
    let f = |x: &[u8]| f64::from_le_bytes(x.try_into().unwrap_or([0xFF; 8]));
    let points: Vec<(f64, f64)> = data
        .as_chunks::<16>()
        .0
        .iter()
        .take(n)
        .map(|p| (f(&p[..8]), f(&p[8..])))
        .collect();
    if points.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return Err("a corner is not a finite number");
    }
    Ok(Poly {
        width: f64::from(u16::from_le_bytes([width[0], width[1]])) / 500.0,
        style: b[0x19],
        colour: four(0x1C)?,
        fill,
        points,
        heads,
    })
}

/// A significance bracket (`Bracket<n>`): line style, width and colour as a polygon's, the
/// level of its bar and where its two legs end, in the units its attachment says.
#[derive(Debug, PartialEq)]
pub(crate) struct Bracket {
    pub width: f64,
    pub style: u8,
    pub colour: [u8; 4],
    /// The bar's y and the two feet.
    pub level: f64,
    pub feet: [(f64, f64); 2],
}

/// Reads a bracket's block 2 (`67 11 11 11`). The u16 at 4 is 0 (`20412964__FIGURE 1`, the
/// feet counted at 0x40) or 3 (`22852285__Static_mechanical_tests`, a longer record with the
/// count at 0x58); both hold the level at 0x30. A bar between its two feet is not a bracket
/// lying as these do, and is refused.
pub(crate) fn bracket(b: &[u8]) -> Result<Bracket, &'static str> {
    if b.get(..4) != Some(&[0x67, 0x11, 0x11, 0x11][..]) {
        return Err("its contents are not a bracket record");
    }
    let short = "its record is cut short";
    let count_at = match b.get(4..6).ok_or(short)? {
        [0, 0] => 0x40,
        [3, 0] => 0x58,
        _ => return Err("it is a kind of bracket not read"),
    };
    if b.get(count_at..count_at + 4) != Some(&[2, 0, 0, 0][..]) {
        return Err("its two feet are not where they are read");
    }
    let f = |o: usize| {
        b.get(o..o + 8)
            .and_then(|x| x.try_into().ok())
            .map(f64::from_le_bytes)
            .filter(|v| v.is_finite())
            .ok_or(short)
    };
    let at = count_at + 4;
    let feet = [(f(at)?, f(at + 8)?), (f(at + 16)?, f(at + 24)?)];
    let level = f(0x30)?;
    let [a, c] = feet.map(|p| level - p.1);
    if a * c < 0.0 {
        return Err("its bar lies between its feet");
    }
    let width = b.get(0x1A..0x1C).ok_or(short)?;
    Ok(Bracket {
        width: f64::from(u16::from_le_bytes([width[0], width[1]])) / 500.0,
        style: b[0x19],
        colour: b
            .get(0x1C..0x20)
            .and_then(|x| x.try_into().ok())
            .ok_or(short)?,
        level,
        feet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(n: u32, corners: &[f64]) -> Vec<u8> {
        let mut b = vec![0; 0x90];
        b[..4].copy_from_slice(&[0x15, 0x11, 0x11, 0x11]);
        b[0x1A..0x1C].copy_from_slice(&750u16.to_le_bytes());
        b[0x34..0x38].copy_from_slice(&FILL);
        b.extend(CORNERS);
        b.extend([0; 12]);
        b.extend(n.to_le_bytes());
        corners.iter().for_each(|v| b.extend(v.to_le_bytes()));
        b
    }

    #[test]
    fn a_bracket_holds_its_level_and_feet() {
        let mut b = vec![0; 0x64];
        b[..6].copy_from_slice(&[0x67, 0x11, 0x11, 0x11, 0, 0]);
        b[0x1A..0x1C].copy_from_slice(&250u16.to_le_bytes());
        b[0x30..0x38].copy_from_slice(&5.0f64.to_le_bytes());
        b[0x40..0x44].copy_from_slice(&2u32.to_le_bytes());
        for (i, v) in [1.0f64, 3.0, 2.0, 4.0].into_iter().enumerate() {
            b[0x44 + 8 * i..0x4C + 8 * i].copy_from_slice(&v.to_le_bytes());
        }
        let got = bracket(&b).unwrap();
        assert_eq!((got.level, got.width), (5.0, 0.5));
        assert_eq!(got.feet, [(1.0, 3.0), (2.0, 4.0)]);
        // A bar between the feet, a kind not seen, and every truncation are refused.
        b[0x30..0x38].copy_from_slice(&3.5f64.to_le_bytes());
        assert!(bracket(&b).is_err());
        b[4] = 7;
        assert!(bracket(&b).is_err());
        (0..0x64).for_each(|n| assert!(bracket(&b[..n]).is_err()));
    }

    #[test]
    fn corners_are_bounded_by_the_record() {
        let p = parse(&block(2, &[0.1, 0.2, 0.3, 0.4])).unwrap();
        assert_eq!(p.points, [(0.1, 0.2), (0.3, 0.4)]);
        assert_eq!(p.width, 1.5);
        assert!(parse(&block(3, &[0.1, 0.2, 0.3, 0.4])).is_err());
        assert!(parse(&block(u32::MAX, &[])).is_err());
        assert!(parse(&block(2, &[0.1, f64::NAN, 0.3, 0.4])).is_err());
        assert!(parse(&[0x15, 0x11]).is_err());
    }
}
