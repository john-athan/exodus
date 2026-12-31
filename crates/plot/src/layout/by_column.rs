//! Symbol sizes and colours a column gives row by row ([`m::ByColumn`]), resolved when the
//! plot is drawn, so that they follow the data.

use crate::data::DataSource;
use exodus_model as m;

/// Largest symbol size taken from a value, in points.
const MAX_SIZE: f64 = 200.0;

fn band(map: &m::ColorMap, v: f64) -> Option<m::Rgba> {
    let n = map.levels.partition_point(|&l| l <= v);
    match n.checked_sub(1) {
        None => map.below,
        Some(i) => map.fills.get(i).copied().unwrap_or(map.above),
    }
}

/// The style of each row from its values; a point with a style of its own keeps what that
/// style names.
fn points(
    data: &dyn DataSource,
    factor: f64,
    own: &[m::PointStyle],
    by: &m::ByColumn,
) -> Vec<m::PointStyle> {
    let sizes = by.size.as_ref().and_then(|c| data.values(c));
    let colours = by
        .color
        .as_ref()
        .and_then(|(c, map)| Some((data.values(c)?, map)));
    let rows = sizes
        .as_ref()
        .map_or(0, |v| v.len())
        .max(colours.as_ref().map_or(0, |(v, _)| v.len()));
    let present = |v: &&f64| !m::is_missing(**v);
    let mut own = own.iter().peekable();
    let mut out: Vec<m::PointStyle> = (0..rows)
        .map(|row| {
            while own.next_if(|p| p.row < row).is_some() {}
            let mut p = own
                .next_if(|p| p.row == row)
                .cloned()
                .unwrap_or_else(|| m::PointStyle {
                    row,
                    ..m::PointStyle::default()
                });
            // A missing value shows no symbol: a size too small to see.
            p.size = p.size.or_else(|| {
                let v = sizes.as_ref()?.get(row).filter(present);
                let s = v.map_or(0.0, |v| v * factor);
                Some(if s.is_finite() {
                    s.clamp(0.01, MAX_SIZE)
                } else {
                    0.01
                })
            });
            p.color = p.color.or_else(|| {
                let (v, map) = colours.as_ref()?;
                band(map, *v.get(row).filter(present)?)
            });
            p
        })
        .collect();
    out.extend(own.cloned());
    out
}

/// `layer` with the point styles of the plots that take them from columns; `None` when no plot
/// does.
pub(super) fn expand(data: &dyn DataSource, layer: &m::Layer) -> Option<m::Layer> {
    if layer.plots.iter().all(|p| p.style.by_column.is_none()) {
        return None;
    }
    let mut layer = layer.clone();
    for plot in &mut layer.plots {
        if let Some(by) = &plot.style.by_column {
            let s = &plot.style;
            plot.style.points = points(data, s.symbol_size, &s.points, by);
        }
    }
    Some(layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    struct Column(Vec<f64>);

    impl DataSource for Column {
        fn values(&self, _: &m::ColumnRef) -> Option<Cow<'_, [f64]>> {
            Some(Cow::Borrowed(&self.0))
        }
    }

    #[test]
    fn a_column_gives_each_row_its_size() {
        let at = m::ColumnRef {
            book: "Book1".into(),
            book_id: m::WindowId(1),
            sheet: "Sheet1".into(),
            column: "C".into(),
        };
        let by = m::ByColumn {
            size: Some(at),
            color: None,
        };
        let data = Column(vec![1.0, m::MISSING, 1000.0]);
        let sizes: Vec<_> = points(&data, 4.0, &[], &by)
            .iter()
            .map(|p| p.size)
            .collect();
        assert_eq!(sizes, [Some(4.0), Some(0.01), Some(MAX_SIZE)]);
    }
}
