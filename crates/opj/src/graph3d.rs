//! 3D surface layers: the `__O3DGL` settings and the surfaces of curve type 103.
//! The layout and its proof are in `docs/format/graph3d.md`.

use crate::decode::Decoder;
use crate::fields::Fields;
use crate::records::{Block2, LayerRec};
use exodus_model::{Axis, Scale, Space, SpaceAxis, Surface, View3d};

/// Curve type of a colour-mapped 3D surface.
pub(crate) const SURFACE: u8 = 103;
/// The record of the view and the z axis inside `__O3DGL`, and those of the six axis sides.
const VIEW_TAG: [u8; 4] = [0x53, 0x11, 0x11, 0x11];
/// Before an axis side's theme: its two-letter name and the two LZ4 sizes.
const THEME_TAG: [u8; 8] = [5, 0, 1, 0, 3, 0, 0, 0];
/// The only perspective setting whose projection is established.
const PERSPECTIVE: f64 = 10.0;
/// No axis theme is longer (about 1100 bytes in the corpus).
const MAX_THEME: usize = 1 << 16;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The text of the leaf `<e NodeID="id">` of an axis theme, without its CDATA frame.
fn node<'a>(xml: &'a str, id: &str) -> Option<&'a str> {
    let tag = format!("<e NodeID=\"{id}\">");
    let rest = &xml[xml.find(&tag)? + tag.len()..];
    let text = &rest[..rest.find("</e>")?];
    Some(
        text.strip_prefix("<![CDATA[")
            .and_then(|t| t.strip_suffix("]]>"))
            .unwrap_or(text),
    )
}

/// The view, the z axis and the six axis sides of an `__O3DGL` block.
pub(crate) fn settings(b: &[u8]) -> Result<Space, String> {
    let r = &b[find(b, &VIEW_TAG).ok_or("no view record")?..];
    let f = |at: usize| -> Result<f64, String> {
        let v = r.get(at..at + 8).ok_or("view record too short")?;
        let v = f64::from_le_bytes(v.try_into().unwrap_or([0; 8]));
        v.is_finite()
            .then_some(v)
            .ok_or("view setting not finite".into())
    };
    if f(0x4c)? != PERSPECTIVE {
        return Err(format!("perspective {} is not known", f(0x4c)?));
    }
    if r.get(0x35) != Some(&0) {
        return Err("the z axis is not linear".into());
    }
    let (from, to, step) = (f(0x0c)?, f(0x14)?, f(0x1c)?);
    if from == to {
        return Err("the z axis is empty".into());
    }
    // The axis lengths lie at these places only in the record the surfaces have.
    if r.get(591..595) != Some(&[0x54, 0x11, 0x11, 0x11]) {
        return Err("this version of the view settings is not known".into());
    }
    if f(0x1af)? != f(0x1b7)? {
        return Err("the axis lengths are not established".into());
    }
    let view = View3d {
        azimuth: f(0x54)?,
        elevation: f(0x5c)?,
        roll: f(0x64)?,
        zoom: f(0x84)?,
        center: (f(0x9c)?, f(0xa4)?),
        viewport: f(0xb4)?,
        height: f(0x1af)?,
    };
    if !(view.height > 0.05 && view.height < 20.0) {
        return Err("the height of the box is out of range".into());
    }
    if !(view.zoom > 0.01 && view.zoom < 100.0 && view.viewport > 0.05 && view.viewport < 5.0) {
        return Err("the size of the figure is out of range".into());
    }
    let mut space = Space {
        view,
        z: Axis {
            from,
            to,
            // Negative on a reversed axis, as in two dimensions.
            major_step: (step.is_finite() && step != 0.0).then(|| step.abs()),
            ..Axis::default()
        },
        ..Space::default()
    };
    // Axis sides follow the view record, each with its theme as an LZ4 block of XML.
    let mut rest = r;
    let mut seen = 0;
    while let Some(at) = find(rest, &THEME_TAG) {
        rest = &rest[at + THEME_TAG.len()..];
        let head = rest.get(..11).ok_or("axis record too short")?;
        let size = |i: usize| {
            u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]) as usize
        };
        let (axis, side) = match &head[..2] {
            b"XB" => (0, 0),
            b"XT" => (0, 1),
            b"YL" => (1, 0),
            b"YR" => (1, 1),
            b"ZF" => (2, 0),
            b"ZB" => (2, 1),
            _ => continue,
        };
        let (packed, want) = (size(3), size(7));
        let src = rest
            .get(11..11usize.saturating_add(packed))
            .ok_or("axis theme runs past its record")?;
        if want > MAX_THEME {
            return Err("axis theme too long".into());
        }
        // The stated size counts bytes after the block's last sequence.
        let (xml, _) = crate::opju_tree::lz4_prefix(src, want, 0).map_err(|e| e.to_string())?;
        let xml = String::from_utf8_lossy(&xml);
        let a: &mut SpaceAxis = &mut space.axes[axis];
        a.shown[side] = node(&xml, "116") == Some("1");
        a.titles[side] = node(&xml, "619").unwrap_or_default().to_string();
        if let Some(s) = node(&xml, "121").and_then(|s| s.parse::<f64>().ok())
            && s > 0.0
            && s < 500.0
        {
            a.title_size[side] = s;
        }
        seen += 1;
    }
    if seen != 6 {
        return Err(format!("{seen} of the 6 axis sides found"));
    }
    Ok(space)
}

impl Decoder<'_> {
    /// The 3D part of a layer with surfaces; `Err` says why it cannot be drawn.
    pub(crate) fn space(&mut self, layer: &LayerRec) -> Result<Space, String> {
        let lh = Fields::new(&layer.header, "graph layer header");
        for scale in [0x38, 0x63] {
            let linear = lh.u8(scale).ok().and_then(crate::graph::scale_of) == Some(Scale::Linear);
            if !linear {
                return Err("the x or y axis is not linear".into());
            }
        }
        let block = layer
            .annotations
            .iter()
            .find(|a| self.annotation_name(a).is_ok_and(|n| n == "__O3DGL"))
            .and_then(|a| match &a.block2 {
                Block2::Data(r) => Some(&r.payload),
                _ => None,
            })
            .ok_or("no 3D settings")?;
        let mut space = settings(block)?;
        for c in &layer.curves {
            let h = Fields::new(&c.header, "curve header");
            let short = |_| "curve header too short".to_string();
            if h.u8(0x4C).map_err(short)? != SURFACE {
                return Err("a plot that is not a surface shares the layer".into());
            }
            if h.u8(0x26).map_err(short)? & 0x40 == 0 {
                continue;
            }
            let column = |at: usize| -> Result<exodus_model::ColumnRef, String> {
                let id = h.u16(at).map_err(short)?;
                self.column_ref(id)
                    .ok_or_else(|| "the surface is not made from X, Y and Z columns".into())
            };
            let (x, y, z) = (column(0x4d)?, column(0x23)?, column(0x04)?);
            let map = crate::graph::color_map(&c.data.payload)
                .map_err(|why| format!("colour levels not decoded ({why})"))?;
            space.surfaces.push(Surface {
                x,
                y,
                z,
                map,
                floor: h.u8(0x1c).map_err(short)? & 0x80 != 0,
            });
        }
        if space.surfaces.is_empty() {
            return Err("no surface is shown".into());
        }
        Ok(space)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leaf_is_read_without_its_frame() {
        let xml = "<r><e NodeID=\"116\">1</e><e NodeID=\"619\"><![CDATA[%(?X)]]></e></r>";
        assert_eq!(node(xml, "116"), Some("1"));
        assert_eq!(node(xml, "619"), Some("%(?X)"));
        assert_eq!(node(xml, "121"), None);
    }

    #[test]
    fn short_and_unknown_view_records_are_refused() {
        assert!(settings(&[]).is_err());
        let mut b = VIEW_TAG.to_vec();
        for n in 0..700 {
            assert!(settings(&b).is_err(), "{n}");
            b.push(0);
        }
    }
}
