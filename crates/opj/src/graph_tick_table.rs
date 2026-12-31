//! Origin's tick label table: two rows of names under an axis, ruled into cells. Bit 0x40 of
//! byte 0x34 of the tick label record switches it on (docs/format/axis.md, "Tick label table").

use crate::decode::Decoder;
use crate::fields::Fields;
use crate::records::{CurveRec, Record};
use exodus_model::{Axis, AxisSide, Categories, ColumnRef, Plot, PlotKind};

const TICK_TYPE: usize = 0x25;
const TABLE: usize = 0x34;
const COLUMN_HEADINGS: u8 = 6;

/// Whether the tick labels of the side the axis is drawn on are set out as a table.
pub(crate) fn tabled(record: &Record) -> bool {
    record.payload.get(TABLE).is_some_and(|b| b & 0x40 != 0)
}

impl Decoder<'_> {
    /// Give a tabled `axis` its second row: of names from a column, the column after it in the
    /// sheet; of column headings under boxes, their units above their long names.
    pub(crate) fn tick_table(
        &mut self,
        axis: &mut Axis,
        params: &[Record],
        plots: &[Plot],
        offset: usize,
        graph: &str,
    ) {
        let far = matches!(axis.side, AxisSide::Top | AxisSide::Right);
        let Some(record) = params.get(if far { 4 } else { 2 }) else {
            return;
        };
        if !tabled(record) || axis.tick_labels_hidden {
            return;
        }
        let kind = record.payload.get(TICK_TYPE).map_or(0, |b| b & 0x0F);
        match &axis.categories {
            Some(Categories::Column(names)) => {
                if let Some(inner) = self.column_after(names) {
                    axis.categories = Some(Categories::Table {
                        inner,
                        outer: names.clone(),
                    });
                    return;
                }
            }
            None if kind == COLUMN_HEADINGS
                && !plots.is_empty()
                && plots.iter().all(|p| p.kind == PlotKind::Box) =>
            {
                axis.categories = Some(Categories::BoxTable);
                return;
            }
            _ => {}
        }
        self.warn(
            offset,
            graph,
            "tick label table: its rows are not all read; one row of labels is drawn",
        );
    }

    /// The column that follows `names` in its worksheet.
    fn column_after(&self, names: &ColumnRef) -> Option<ColumnRef> {
        let column = |c: &CurveRec| {
            let id = Fields::new(&c.header, "column header").u16(4).ok()?;
            self.column_ref(id)
        };
        self.rf
            .windows
            .iter()
            .filter(|w| self.window_name(w).is_ok_and(|n| n == names.book))
            .flat_map(|w| &w.layers)
            .find_map(|l| {
                let at = l
                    .curves
                    .iter()
                    .position(|c| column(c).as_ref() == Some(names))?;
                l.curves.get(at + 1).and_then(column)
            })
            .filter(|r| r.book_id == names.book_id && r.sheet == names.sheet)
    }
}
