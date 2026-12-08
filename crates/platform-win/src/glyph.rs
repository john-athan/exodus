//! Glyph outlines in the format GDI's `GetGlyphOutline` gives with `GGO_NATIVE`, turned into
//! scene paths. Pure: the platform fetches the bytes, this reads them.
//!
//! A glyph is a list of contours. Each is a `TTPOLYGONHEADER` (`cb` bytes in all, type 24,
//! the start point) followed by `TTPOLYCURVE` records (a type, a count, that many points):
//! lines, quadratic B-splines (TrueType) or cubic Beziers (OpenType with PostScript outlines).
//! Points are 16.16 fixed point, y up.

use exodus_scene::{PathCommand, Point};

fn fixed(b: &[u8]) -> f64 {
    let fract = u16::from_le_bytes([b[0], b[1]]);
    let value = i16::from_le_bytes([b[2], b[3]]);
    f64::from(value) + f64::from(fract) / 65536.0
}

fn pt(b: &[u8]) -> (f64, f64) {
    (fixed(&b[0..4]), fixed(&b[4..8]))
}

/// The outline in `bytes` as path commands, each point mapped through `map` (which receives
/// font units, y up, and answers scene coordinates). `None` when the bytes are not a valid
/// outline.
pub fn outline_to_path(bytes: &[u8], map: &dyn Fn(f64, f64) -> Point) -> Option<Vec<PathCommand>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let head = bytes.get(at..at + 16)?;
        let cb = u32::from_le_bytes(head[0..4].try_into().ok()?) as usize;
        let kind = u32::from_le_bytes(head[4..8].try_into().ok()?);
        if kind != 24 || cb < 16 || at + cb > bytes.len() {
            return None;
        }
        let start = pt(&head[8..16]);
        out.push(PathCommand::MoveTo(map(start.0, start.1)));
        let mut cur = start;
        let mut p = at + 16;
        let end = at + cb;
        while p < end {
            let h = bytes.get(p..p + 4)?;
            let ty = u16::from_le_bytes([h[0], h[1]]);
            let n = usize::from(u16::from_le_bytes([h[2], h[3]]));
            let pts_bytes = bytes.get(p + 4..p + 4 + 8 * n)?;
            let pts: Vec<(f64, f64)> = pts_bytes.chunks_exact(8).map(pt).collect();
            match ty {
                1 => {
                    for q in &pts {
                        out.push(PathCommand::LineTo(map(q.0, q.1)));
                        cur = *q;
                    }
                }
                2 => {
                    // Points between the first and the last are off the curve; the curve
                    // passes through the middle of each pair of them.
                    for i in 0..n.saturating_sub(1) {
                        let c = pts[i];
                        let e = if i + 2 < n {
                            (
                                (pts[i].0 + pts[i + 1].0) / 2.0,
                                (pts[i].1 + pts[i + 1].1) / 2.0,
                            )
                        } else {
                            pts[n - 1]
                        };
                        let c1 = (
                            cur.0 + 2.0 / 3.0 * (c.0 - cur.0),
                            cur.1 + 2.0 / 3.0 * (c.1 - cur.1),
                        );
                        let c2 = (e.0 + 2.0 / 3.0 * (c.0 - e.0), e.1 + 2.0 / 3.0 * (c.1 - e.1));
                        out.push(PathCommand::CubicTo(
                            map(c1.0, c1.1),
                            map(c2.0, c2.1),
                            map(e.0, e.1),
                        ));
                        cur = e;
                    }
                }
                3 => {
                    for t in pts.chunks_exact(3) {
                        out.push(PathCommand::CubicTo(
                            map(t[0].0, t[0].1),
                            map(t[1].0, t[1].1),
                            map(t[2].0, t[2].1),
                        ));
                        cur = t[2];
                    }
                }
                _ => return None,
            }
            p += 4 + 8 * n;
        }
        out.push(PathCommand::Close);
        at = end;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(v: f64) -> [u8; 4] {
        let whole = v.floor();
        let fract = ((v - whole) * 65536.0).round() as u16;
        let mut b = [0u8; 4];
        b[0..2].copy_from_slice(&fract.to_le_bytes());
        b[2..4].copy_from_slice(&(whole as i16).to_le_bytes());
        b
    }

    fn contour(start: (f64, f64), curves: &[(u16, Vec<(f64, f64)>)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (ty, pts) in curves {
            body.extend_from_slice(&ty.to_le_bytes());
            body.extend_from_slice(&(pts.len() as u16).to_le_bytes());
            for p in pts {
                body.extend_from_slice(&fx(p.0));
                body.extend_from_slice(&fx(p.1));
            }
        }
        let mut b = Vec::new();
        b.extend_from_slice(&((16 + body.len()) as u32).to_le_bytes());
        b.extend_from_slice(&24u32.to_le_bytes());
        b.extend_from_slice(&fx(start.0));
        b.extend_from_slice(&fx(start.1));
        b.extend_from_slice(&body);
        b
    }

    fn id(x: f64, y: f64) -> Point {
        Point { x, y: -y }
    }

    #[test]
    fn a_line_contour_closes() {
        let b = contour((0.0, 0.0), &[(1, vec![(10.0, 0.0), (10.0, 5.0)])]);
        let p = outline_to_path(&b, &id).unwrap();
        assert_eq!(
            p,
            vec![
                PathCommand::MoveTo(Point { x: 0.0, y: 0.0 }),
                PathCommand::LineTo(Point { x: 10.0, y: 0.0 }),
                PathCommand::LineTo(Point { x: 10.0, y: -5.0 }),
                PathCommand::Close,
            ]
        );
    }

    #[test]
    fn a_quadratic_spline_becomes_cubics_that_reach_its_end() {
        // Start (0,0); control (5,10); end (10,0): one curve.
        let b = contour((0.0, 0.0), &[(2, vec![(5.0, 10.0), (10.0, 0.0)])]);
        let p = outline_to_path(&b, &|x, y| Point { x, y }).unwrap();
        assert_eq!(p.len(), 3);
        match p[1] {
            PathCommand::CubicTo(c1, c2, e) => {
                assert!((c1.x - 10.0 / 3.0).abs() < 1e-3 && (c1.y - 20.0 / 3.0).abs() < 1e-3);
                assert!((c2.x - 20.0 / 3.0).abs() < 1e-3 && (c2.y - 20.0 / 3.0).abs() < 1e-3);
                assert_eq!((e.x, e.y), (10.0, 0.0));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn two_off_curve_points_imply_an_on_curve_midpoint() {
        let b = contour(
            (0.0, 0.0),
            &[(2, vec![(0.0, 10.0), (10.0, 10.0), (10.0, 0.0)])],
        );
        let p = outline_to_path(&b, &|x, y| Point { x, y }).unwrap();
        // Two cubics; the first ends at the middle of the two off-curve points.
        match (p[1], p[2]) {
            (PathCommand::CubicTo(_, _, mid), PathCommand::CubicTo(_, _, end)) => {
                assert_eq!((mid.x, mid.y), (5.0, 10.0));
                assert_eq!((end.x, end.y), (10.0, 0.0));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn cubic_records_pass_through() {
        let b = contour((0.0, 0.0), &[(3, vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)])]);
        let p = outline_to_path(&b, &|x, y| Point { x, y }).unwrap();
        assert_eq!(
            p[1],
            PathCommand::CubicTo(
                Point { x: 1.0, y: 2.0 },
                Point { x: 3.0, y: 4.0 },
                Point { x: 5.0, y: 6.0 }
            )
        );
    }

    #[test]
    fn several_contours_and_empty_glyphs() {
        let mut b = contour((0.0, 0.0), &[(1, vec![(1.0, 1.0)])]);
        b.extend(contour((5.0, 5.0), &[(1, vec![(6.0, 6.0)])]));
        let p = outline_to_path(&b, &|x, y| Point { x, y }).unwrap();
        assert_eq!(
            p.iter()
                .filter(|c| matches!(c, PathCommand::MoveTo(_)))
                .count(),
            2
        );
        assert_eq!(outline_to_path(&[], &|x, y| Point { x, y }), Some(vec![]));
    }

    #[test]
    fn broken_bytes_are_refused() {
        let mut b = contour((0.0, 0.0), &[(1, vec![(1.0, 1.0)])]);
        b.truncate(b.len() - 3);
        assert_eq!(outline_to_path(&b, &|x, y| Point { x, y }), None);
        let mut b = contour((0.0, 0.0), &[(9, vec![(1.0, 1.0)])]);
        assert_eq!(outline_to_path(&b, &|x, y| Point { x, y }), None);
        b[4] = 7;
        assert_eq!(outline_to_path(&b, &|x, y| Point { x, y }), None);
    }
}
