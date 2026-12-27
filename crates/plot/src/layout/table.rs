//! A worksheet table on a graph: its grid stretched into the object's rectangle, thin grey
//! lines, grey label rows and each cell's text clipped to the cell.

use super::{Ctx, Frame, color, pt, rect_commands, runs_width, stroke};
use crate::richtext::Style;
use exodus_model as m;
use exodus_scene::{Color, FontFamily, HAlign, Item, Rect, VAlign};
use std::borrow::Cow;
use std::collections::HashMap;

const LINE: Color = Color {
    r: 128,
    g: 128,
    b: 128,
    a: 255,
};
const LABEL_FILL: Color = Color {
    r: 217,
    g: 217,
    b: 217,
    a: 255,
};
const PAPER: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

/// A column's numbers and texts, read once per table.
type Column<'a> = (Option<Cow<'a, [f64]>>, Option<Vec<String>>);

impl<'a> Ctx<'a> {
    /// A table whose rectangle or grid has no usable size is skipped with a warning.
    pub(super) fn table(&mut self, li: usize, t: &m::Table, frame: &Frame) {
        let context = format!("layer {li} table");
        let (x0, y0) = (frame.x + t.from.0 * frame.w, frame.y + t.from.1 * frame.h);
        let (x1, y1) = (frame.x + t.to.0 * frame.w, frame.y + t.to.1 * frame.h);
        // Where each column and row starts, in grid pixels, and where the last one ends.
        let edges = |sizes: &[f64]| {
            let mut at = vec![0.0];
            for s in sizes {
                at.push(at[at.len() - 1] + s.max(0.0));
            }
            at
        };
        let (xs, ys) = (edges(&t.widths), edges(&t.heights));
        let (gw, gh) = (xs[xs.len() - 1], ys[ys.len() - 1]);
        let (sx, sy) = ((x1 - x0) / gw, (y1 - y0) / gh);
        if ![x0, y0, sx, sy].iter().all(|v| v.is_finite()) || sx <= 0.0 || sy <= 0.0 {
            self.warn(
                &context,
                "the table has no usable size or place; not drawn".into(),
            );
            return;
        }
        let s = sx.min(sy);
        let size = m::Table::EM * s;
        let black = color(m::Rgba::default());
        self.items.push(Item::Path {
            commands: rect_commands(x0, y0, x1 - x0, y1 - y0),
            stroke: None,
            fill: Some(PAPER),
        });
        // The frame around the whole table is twice as heavy as the lines inside.
        let outer = Item::Path {
            commands: rect_commands(x0, y0, x1 - x0, y1 - y0),
            stroke: Some(stroke(LINE, 2.0 * s)),
            fill: None,
        };
        let mut columns: HashMap<&m::ColumnRef, Column> = HashMap::new();
        for c in &t.cells {
            let (col, row) = (c.col as usize, c.row as usize);
            let (Some(&left), Some(&top)) = (xs.get(col), ys.get(row)) else {
                continue;
            };
            let right = xs[(col + c.cols as usize).min(xs.len() - 1)];
            let bottom = ys[(row + c.rows as usize).min(ys.len() - 1)];
            let cell = Rect {
                x: x0 + left * sx,
                y: y0 + top * sy,
                width: (right - left) * sx,
                height: (bottom - top) * sy,
            };
            self.items.push(Item::Path {
                commands: rect_commands(cell.x, cell.y, cell.width, cell.height),
                stroke: Some(stroke(LINE, s)),
                fill: c.header.then_some(LABEL_FILL),
            });
            let text: Cow<str> = match &c.text {
                m::TableText::Fixed(text) => Cow::Borrowed(text),
                m::TableText::Cell(column, k) => {
                    let data = self.data;
                    let (values, texts) = columns
                        .entry(column)
                        .or_insert_with(|| (data.values(column), data.texts(column)));
                    match values.as_ref().and_then(|v| v.get(*k)) {
                        Some(&v) if !m::is_missing(v) && v.is_finite() => {
                            Cow::Owned(m::Table::number(v))
                        }
                        _ => Cow::Owned(
                            texts
                                .as_ref()
                                .and_then(|t| t.get(*k).cloned())
                                .unwrap_or_default(),
                        ),
                    }
                }
            };
            let lines: Vec<&str> = text.trim_end().lines().collect();
            if lines.is_empty() {
                continue;
            }
            let pad = 3.0 * sx;
            let style = Style::new(size, FontFamily::Sans, black);
            let step = 1.2 * size;
            let first = cell.y + cell.height / 2.0 - step * (lines.len() - 1) as f64 / 2.0;
            for (i, line) in lines.iter().enumerate() {
                let runs = self.rich(line, &style, &context);
                if runs.is_empty() {
                    continue;
                }
                let wide = runs_width(self.metrics, &runs);
                // Text wider than its cell starts at the left and is cut at the right.
                let over = wide > cell.width - 2.0 * pad;
                let (at, h) = match c.align {
                    m::TableAlign::Center if !over => (cell.x + cell.width / 2.0, HAlign::Center),
                    m::TableAlign::Right if !over => (cell.x + cell.width - pad, HAlign::Right),
                    _ => (cell.x + pad, HAlign::Left),
                };
                if over {
                    self.items.push(Item::PushClip(cell));
                }
                self.items.push(Item::Text {
                    at: pt(at, first + step * i as f64),
                    runs,
                    h,
                    v: VAlign::Middle,
                    rotation: 0.0,
                });
                if over {
                    self.items.push(Item::PopClip);
                }
            }
        }
        self.items.push(outer);
    }
}
