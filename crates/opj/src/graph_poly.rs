//! The polygons and polylines drawn on a graph (annotation kind 0x23, `Polygon<n>` and
//! `Polyline<n>`): the style and the corners in block 2, the same in `.opj` and `.opju`.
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
