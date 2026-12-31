//! Symbol sizes and colours a plot takes from a column right of its y column (Origin's "Size
//! from column" and "Colour from column", docs/format/plots.md "Size and colour from a column").

use std::collections::HashMap;

use exodus_model::{ByColumn, ColumnRef, PlotKind, PlotStyle, Window, Workbook};

use crate::decode::Decoder;
use crate::graph::color_map;

/// Columns right of one that a property can name: offsets 1 to 99.
const REACH: usize = 99;

impl Decoder<'_> {
    /// Notes, for every column dataset, the datasets of the columns right of it.
    pub(crate) fn note_columns<'w>(
        &mut self,
        windows: impl Iterator<Item = &'w Window>,
        loose: &[Workbook],
    ) {
        let books = windows
            .filter_map(|w| match w {
                Window::Workbook(b) => Some(b),
                _ => None,
            })
            .chain(loose);
        let mut right_of = HashMap::new();
        for book in books {
            for sheet in &book.sheets {
                let datasets: Vec<Option<usize>> = sheet
                    .columns
                    .iter()
                    .map(|c| {
                        let cref = ColumnRef {
                            book: book.name.clone(),
                            book_id: book.id,
                            sheet: sheet.name.clone(),
                            column: c.name.clone(),
                        };
                        self.ds_of_col.get(&cref).copied()
                    })
                    .collect();
                let mut x = None;
                for (i, ds) in datasets.iter().enumerate() {
                    let Some(ds) = ds else { continue };
                    if sheet.columns[i].designation == exodus_model::Designation::X {
                        x = Some(*ds);
                    } else if let Some(x) = x {
                        self.x_left.insert(*ds, x);
                    }
                    let right = datasets[i + 1..]
                        .iter()
                        .take(REACH)
                        .map_while(|d| *d)
                        .collect::<Vec<_>>();
                    if !right.is_empty() {
                        right_of.insert(*ds, right);
                    }
                }
            }
        }
        self.right_of = right_of;
    }

    /// The column `offset` places right of dataset `yid` (1-based).
    fn column_beside(&self, yid: u16, offset: usize) -> Option<ColumnRef> {
        let y = usize::from(yid).checked_sub(1)?;
        let ds = *self.right_of.get(&y)?.get(offset.checked_sub(1)?)?;
        self.col_of_ds.get(&ds).cloned()
    }

    /// Writes the columns that give sizes and colours into `style`; returns what is not drawn,
    /// to be warned.
    pub(crate) fn by_column(
        &mut self,
        yid: u16,
        header: &[u8],
        data: &[u8],
        kind: PlotKind,
        style: &mut PlotStyle,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        if !matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol) {
            return missing;
        }
        let bytes = |at: usize, n: usize| header.get(at..at + n);
        let size_offset = match bytes(0x19, 2) {
            Some([low @ 101..=199, 0]) => Some(usize::from(*low) - 100),
            _ => None,
        };
        let colour_offset = match bytes(0x132, 4) {
            Some([low @ 101..=199, 0, 0x40, 0]) => Some(usize::from(*low) - 100),
            _ => None,
        };
        let mut size = None;
        if let Some(offset) = size_offset {
            let factor = bytes(0x56, 4)
                .and_then(|b| b.try_into().ok())
                .map(|b| f64::from(f32::from_le_bytes(b)))
                .filter(|f| f.is_finite() && *f > 0.0);
            match (self.column_beside(yid, offset), factor) {
                (Some(column), Some(factor)) => {
                    size = Some(column);
                    // The points per unit of the column, scaled with the layer like any size.
                    style.symbol_size = factor;
                }
                _ => missing.push(
                    "symbol size from a column that is not found; the symbols are drawn small"
                        .into(),
                ),
            }
        }
        let mut color = None;
        if let Some(offset) = colour_offset {
            match (self.column_beside(yid, offset), color_map(data)) {
                (Some(column), Ok(map)) => color = Some((column, map)),
                _ => missing.push(
                    "symbol colour from a column: the column or its colour levels are not read"
                        .into(),
                ),
            }
        }
        if size.is_some() || color.is_some() {
            style.by_column = Some(Box::new(ByColumn { size, color }));
        }
        missing
    }
}
