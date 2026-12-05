//! Graph windows: page size, layers with their axes, and plots with the columns they draw.
//!
//! A graph is decoded only when its layers are ordinary 2D layers. Layout pages, 3D, ternary,
//! polar and Smith graphs have another meaning for the same fields; they are skipped with a
//! warning (their bytes stay in the file untouched). Inside a decoded graph a plot whose kind
//! or data the model cannot hold is skipped with a warning of its own.

use crate::decode::Decoder;
use crate::error::Result;
use crate::fields::Fields;
use crate::records::{LayerRec, WindowRec};
use ordinate_model::{
    Axis, AxisBreak, ColumnRef, Graph, Layer, Plot, PlotKind, PlotStyle, Rect, Rgba, Scale, Symbol,
};

/// Curve type codes of plots the model can hold.
fn plot_kind(code: u8) -> Option<PlotKind> {
    Some(match code {
        200 => PlotKind::Line,
        201 => PlotKind::Scatter,
        202 => PlotKind::LineSymbol,
        203 => PlotKind::Column,
        204 => PlotKind::Area,
        215 => PlotKind::Bar,
        _ => return None,
    })
}

/// Curve types that change what the layer's axes mean (3D, ternary, polar, Smith chart, pie,
/// contour and surface families).
fn is_special_graph_type(code: u8) -> bool {
    matches!(code, 101..=192 | 210..=212 | 225 | 236..=242 | 245)
}

fn scale_of(code: u8) -> Option<Scale> {
    Some(match code {
        0 => Scale::Linear,
        1 => Scale::Log10,
        2 => Scale::Probability,
        4 => Scale::Reciprocal,
        7 => Scale::Ln,
        8 => Scale::Log2,
        _ => return None,
    })
}

/// Colours of the Origin palette whose value is certain. Others are reported, not guessed.
fn palette(index: u8) -> Option<Rgba> {
    Some(match index {
        0 => Rgba(0, 0, 0, 255),
        1 => Rgba(255, 0, 0, 255),
        3 => Rgba(0, 0, 255, 255),
        4 => Rgba(0, 255, 255, 255),
        5 => Rgba(255, 0, 255, 255),
        6 => Rgba(255, 255, 0, 255),
        17 => Rgba(255, 255, 255, 255),
        _ => return None,
    })
}

enum Colour {
    Rgb(Rgba),
    Unresolved(&'static str),
}

/// Decodes a 4-byte colour field.
fn colour(b: &[u8]) -> Colour {
    match b[3] {
        0 if b[0] < 0x64 => palette(b[0]).map_or(
            Colour::Unresolved("palette colour not in the table of known values"),
            Colour::Rgb,
        ),
        0 => Colour::Unresolved("colour taken from a data column"),
        1 => Colour::Rgb(Rgba(b[0], b[1], b[2], 255)),
        0x20 => Colour::Unresolved("automatic colour that increments per plot"),
        0xFF if b[0] == 0xFC => Colour::Unresolved("no colour"),
        0xFF if b[0] == 0xF7 => Colour::Unresolved("automatic colour"),
        _ => palette(b[0]).map_or(Colour::Unresolved("unknown colour encoding"), Colour::Rgb),
    }
}

impl Decoder<'_> {
    fn axis_texts(&self, layer: &LayerRec) -> Result<(String, String)> {
        let (mut x, mut y) = (String::new(), String::new());
        for a in &layer.annotations {
            let name = self.annotation_name(a)?;
            if name != "XB" && name != "YL" {
                continue;
            }
            let h = Fields::new(&a.header, "annotation header");
            // 0x32 marks a title that is not shown.
            if h.u8(0x28)? == 0x32 {
                continue;
            }
            let text = match &a.block2 {
                crate::records::Block2::Data(r) => self.cp.decode_cstr(&r.payload),
                crate::records::Block2::Group { .. } => continue,
            };
            if name == "XB" {
                x = text;
            } else {
                y = text;
            }
        }
        Ok((x, y))
    }

    fn column_ref(&self, dataid: u16) -> Option<ColumnRef> {
        (dataid as usize)
            .checked_sub(1)
            .and_then(|i| self.col_of_ds.get(&i))
            .cloned()
    }

    pub(crate) fn graph(&mut self, w: &WindowRec, name: &str) -> Result<Option<Graph>> {
        let h = Fields::new(&w.header, "graph window header");
        let template = self.cp.decode_cstr(h.bytes(0x45, 20)?);
        if template == "LAYOUT" {
            self.warn(
                w.header.offset,
                name,
                "layout page, not a graph; not decoded",
            );
            return Ok(None);
        }
        for layer in &w.layers {
            for c in &layer.curves {
                let ty = Fields::new(&c.header, "curve header").u8(0x4C).unwrap_or(0);
                if is_special_graph_type(ty) {
                    self.warn(w.header.offset, name, format!("graph with curve type {ty} (3D, ternary, polar, pie or contour); not decoded"));
                    return Ok(None);
                }
            }
        }
        let wpx = f64::from(h.u16(0x23)?);
        let hpx = f64::from(h.u16(0x25)?);
        let dpi = if h.len() > 0x5A { h.u16(0x57)? } else { 0 };
        if dpi == 0 {
            self.warn(
                w.header.offset,
                name,
                "graph has no resolution field; page units unknown; not decoded",
            );
            return Ok(None);
        }
        let k = 72.0 / f64::from(dpi);
        let to_pt = |v: f64| v * k;
        let mut layers = Vec::new();
        for layer in &w.layers {
            match self.layer(layer, name, &to_pt)? {
                Some(l) => layers.push(l),
                None => return Ok(None),
            }
        }
        let label = self.window_label_pub(w);
        Ok(Some(Graph {
            name: name.to_string(),
            label,
            width: to_pt(wpx),
            height: to_pt(hpx),
            layers,
        }))
    }

    fn layer(
        &mut self,
        layer: &LayerRec,
        gname: &str,
        to_pt: &dyn Fn(f64) -> f64,
    ) -> Result<Option<Layer>> {
        let lh = Fields::new(&layer.header, "graph layer header");
        let off = layer.header.offset;
        let mut axes = Vec::new();
        for (base, minor_off, scale_off, step_off) in
            [(0x0F, 0x37, 0x38, 0x1F), (0x3A, 0x62, 0x63, 0x4A)]
        {
            let code = lh.u8(scale_off)?;
            let Some(scale) = scale_of(code) else {
                self.warn(
                    off,
                    gname,
                    format!("axis scale code {code} has no model equivalent; graph not decoded"),
                );
                return Ok(None);
            };
            let step = lh.f64(step_off)?;
            axes.push(Axis {
                from: lh.f64(base)?,
                to: lh.f64(base + 8)?,
                scale,
                major_step: if step.is_finite() && step > 0.0 {
                    Some(step)
                } else {
                    None
                },
                minor_count: u32::from(lh.u8(minor_off)?),
                title: String::new(),
                breaks: Vec::new(),
            });
        }
        let (xt, yt) = self.axis_texts(layer)?;
        let mut it = axes.into_iter();
        let (mut x, mut y) = (it.next().expect("two axes"), it.next().expect("two axes"));
        x.title = xt;
        y.title = yt;
        for b in &layer.axis_breaks {
            let bh = Fields::new(b, "axis break");
            let target = match bh.u8(0x02)? {
                2 => &mut x,
                4 => &mut y,
                other => {
                    self.warn(
                        b.offset,
                        gname,
                        format!("axis break for axis code {other} not decoded"),
                    );
                    continue;
                }
            };
            target.breaks.push(AxisBreak {
                from: bh.f64(0x0B)?,
                to: bh.f64(0x13)?,
                position: break_fraction(bh.f64(0x23)?),
            });
        }
        let (l, t, r, b) = (
            f64::from(lh.i16(0x71)?),
            f64::from(lh.i16(0x73)?),
            f64::from(lh.i16(0x75)?),
            f64::from(lh.i16(0x77)?),
        );
        let frame = Rect {
            x: to_pt(l),
            y: to_pt(t),
            width: to_pt(r - l),
            height: to_pt(b - t),
        };
        let mut plots: Vec<Plot> = Vec::new();
        for c in &layer.curves {
            let ch = Fields::new(&c.header, "curve header");
            let ty = ch.u8(0x4C)?;
            let yid = ch.u16(0x04)?;
            let xid = ch.u16(0x23)?;
            match ty {
                231 | 254 | 233 => {
                    // Error bars: the data column of the bar plot becomes the error column of
                    // the plot drawn just before it.
                    let (Some(err), Some(prev)) = (self.column_ref(yid), plots.last_mut()) else {
                        self.warn(
                            c.header.offset,
                            gname,
                            "error bar without a column or a plot before it; not decoded",
                        );
                        continue;
                    };
                    if ty == 233 {
                        prev.x_error = Some(err);
                    } else {
                        prev.y_error = Some(err);
                    }
                    continue;
                }
                _ => {}
            }
            let Some(kind) = plot_kind(ty) else {
                self.warn(
                    c.header.offset,
                    gname,
                    format!("plot kind {ty} has no model equivalent; plot not decoded"),
                );
                continue;
            };
            let Some(y_ref) = self.column_ref(yid) else {
                self.warn(c.header.offset, gname, format!("plot refers to dataset {yid}, which is not a worksheet column; plot not decoded"));
                continue;
            };
            let x_ref = if xid == 0 {
                None
            } else {
                match self.column_ref(xid) {
                    Some(r) => Some(r),
                    None => {
                        self.warn(c.header.offset, gname, format!("plot x refers to dataset {xid}, which is not a worksheet column; plot not decoded"));
                        continue;
                    }
                }
            };
            let style = self.plot_style(&ch, kind, gname)?;
            plots.push(Plot {
                kind,
                x: x_ref,
                y: y_ref,
                y_error: None,
                x_error: None,
                style,
            });
        }
        Ok(Some(Layer {
            frame,
            x,
            y,
            plots,
            texts: Vec::new(),
            legend: None,
        }))
    }

    fn plot_style(&mut self, ch: &Fields<'_>, kind: PlotKind, gname: &str) -> Result<PlotStyle> {
        let off = ch.rec.offset;
        let line_width = f64::from(ch.u16(0x15)?) / 500.0;
        let symbol_size = f64::from(ch.u16(0x19)?) / 500.0;
        let shape = ch.u8(0x17)?;
        let symbol = match shape {
            1 => Symbol::Square,
            2 => Symbol::Circle,
            3 => Symbol::TriangleUp,
            4 => Symbol::TriangleDown,
            5 => Symbol::Diamond,
            other => {
                self.warn(
                    off,
                    gname,
                    format!("symbol shape {other} not mapped; square used"),
                );
                Symbol::Square
            }
        };
        let style_code = ch.u8(0x12)?;
        if style_code != 0 {
            self.warn(
                off,
                gname,
                format!("line style {style_code} (dashed or dotted) not mapped; drawn solid"),
            );
        }
        let colour_off = if matches!(kind, PlotKind::Scatter) {
            0x132
        } else {
            0x16A
        };
        let color = if ch.len() >= colour_off + 4 {
            match colour(ch.bytes(colour_off, 4)?) {
                Colour::Rgb(c) => c,
                Colour::Unresolved(why) => {
                    self.warn(
                        off,
                        gname,
                        format!("plot colour not resolved ({why}); black used"),
                    );
                    Rgba::default()
                }
            }
        } else {
            self.warn(
                off,
                gname,
                "curve header too short for a colour; black used",
            );
            Rgba::default()
        };
        Ok(PlotStyle {
            color,
            line_width,
            symbol,
            symbol_size,
            dash: Vec::new(),
        })
    }
}

/// The file stores an axis break's position as a percent of the axis length (30.0 for 30 %);
/// the model holds a fraction.
fn break_fraction(percent: f64) -> f64 {
    percent / 100.0
}

#[cfg(test)]
mod break_tests {
    use super::break_fraction;

    #[test]
    fn a_break_at_30_percent_is_0_3() {
        assert_eq!(break_fraction(30.0), 0.3);
        assert_eq!(break_fraction(100.0), 1.0);
    }
}
