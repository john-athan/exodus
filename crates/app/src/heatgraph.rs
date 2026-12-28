//! A heatmap or contour graph made from a matrix sheet or from three worksheet columns, and
//! the same plot again after a choice of the inspector changed. Pure: no window.

use std::ops::Range;

use exodus_model::{
    ColorScale, Column, ColumnData, ColumnRef, Designation, Graph, Heat, HeatDraw, Layer, Plot,
    PlotKind, PlotStyle, Rgba, TextLabel, WindowId, Xyz,
};
use exodus_plot::{DataSource, Field, color_map, heat_field};

use crate::newgraph::{self, FRAME, PAGE, Source};

/// Where the note on how the grid came about stands: below the x axis title.
const NOTE_AT: (f64, f64) = (0.0, 1.17);
/// Where the colour scale stands, as fractions of the layer frame.
const SCALE_AT: (f64, f64) = (1.04, 0.09);

/// The x, y and value columns of the selected columns: by their X, Y and Z marks where there
/// is a Z, else three columns of numbers in their order. A Z column alone takes the X and Y
/// columns nearest on its left.
pub fn xyz_columns(columns: &[Column], selected: Range<usize>) -> Result<[usize; 3], String> {
    let numbers = |c: &usize| !matches!(columns[*c].data, ColumnData::Text(_));
    let sel: Vec<usize> = (selected.start.min(columns.len())..selected.end.min(columns.len()))
        .filter(numbers)
        .collect();
    let marked = |d: Designation| sel.iter().copied().find(|&c| columns[c].designation == d);
    if let Some(z) = marked(Designation::Z) {
        let near = |d: Designation| {
            marked(d).or_else(|| {
                (0..z)
                    .rev()
                    .find(|&c| columns[c].designation == d && numbers(&c))
            })
        };
        if let (Some(x), Some(y)) = (near(Designation::X), near(Designation::Y)) {
            return Ok([x, y, z]);
        }
    }
    match sel[..] {
        [x, y, z] => Ok([x, y, z]),
        _ => Err("A heatmap takes three columns of numbers: X, Y and Z".into()),
    }
}

/// What the graph is made from.
pub enum From<'a> {
    Columns(Source<'a>, [usize; 3]),
    Matrix {
        book: &'a str,
        book_id: WindowId,
        sheet: &'a str,
        /// What the colour scale is called.
        title: String,
    },
}

/// The plot of `from` with the choices `heat`, without its colours.
fn plot(from: &From<'_>, heat: &Heat) -> Plot {
    let mut heat = heat.clone();
    let (name, x, y) = match from {
        From::Columns(src, [x, y, z]) => {
            let size = heat.xyz.take().and_then(|z| z.size);
            heat.xyz = Some(Xyz {
                y: src.colref(*y),
                size,
            });
            let name = format!("{}_{}", src.book, src.columns[*z].name);
            (name, Some(src.colref(*x)), src.colref(*z))
        }
        From::Matrix {
            book,
            book_id,
            sheet,
            ..
        } => {
            heat.xyz = None;
            let at = ColumnRef {
                book: (*book).to_string(),
                book_id: *book_id,
                sheet: (*sheet).to_string(),
                column: String::new(),
            };
            ((*book).to_string(), None, at)
        }
    };
    Plot {
        name,
        kind: PlotKind::ColorMap,
        x,
        y,
        heat: Some(Box::new(heat)),
        ..Plot::default()
    }
}

/// A plot with its colours, the labels of its colour scale and the grid it draws.
type Colored = (Plot, Vec<(usize, String)>, std::rc::Rc<Field>);

/// The plot with its colour map made anew from its choices and data, the labels of its colour
/// scale, and the grid.
pub fn colored(data: &dyn DataSource, plot: &Plot) -> Result<Colored, String> {
    let heat = plot.heat.as_deref().ok_or("not made as a heatmap")?;
    let field = heat_field(data, plot)?;
    let (map, labels) = color_map(heat, &field.values)?;
    let mut out = plot.clone();
    out.style = PlotStyle {
        color_map: Some(map),
        ..plot.style.clone()
    };
    Ok((out, labels, field))
}

/// The first and last edge of the cells around the positions, or the positions' own ends for
/// contours, which run from node to node.
fn extent(at: &[f64], cells: bool) -> (f64, f64) {
    let mut v = at.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let (Some(&lo), Some(&hi)) = (v.first(), v.last()) else {
        return (0.0, 1.0);
    };
    if n < 2 {
        return (lo - 0.5, hi + 0.5);
    }
    if !cells {
        return (lo, hi);
    }
    (lo - (v[1] - lo) / 2.0, hi + (hi - v[n - 2]) / 2.0)
}

/// The note a graph carries when its grid was interpolated.
pub fn grid_note(field: &Field) -> Option<TextLabel> {
    let text = field.notes.iter().find(|n| n.starts_with("Gridded"))?;
    let text = text.replacen(", no value", ",\r\nno value", 1);
    Some(TextLabel {
        text,
        x: NOTE_AT.0,
        y: NOTE_AT.1,
        size: 12.0,
        rotation: 0.0,
        color: Rgba(0, 0, 0, 255),
        frame: None,
        sample_length: 0.0,
        sample_width: 0.0,
    })
}

/// The graph `name` of `from` with the choices `heat`: one layer whose axes end at the data,
/// and a colour scale at the right.
pub fn build(
    data: &dyn DataSource,
    from: &From<'_>,
    heat: &Heat,
    name: &str,
) -> Result<(Graph, Vec<String>), String> {
    let (plot, labels, field) = colored(data, &plot(from, heat))?;
    let (x_title, y_title, scale_title) = match from {
        From::Columns(src, [x, y, z]) => {
            let t = |c: &usize| newgraph::title(&src.columns[*c]);
            (t(x), t(y), t(z))
        }
        From::Matrix { title, .. } => (String::new(), String::new(), title.clone()),
    };
    let cells = heat.draw == HeatDraw::Cells;
    let axis = |at: &[f64], title: String| newgraph::axis(extent(at, cells), title);
    let layer = Layer {
        frame: FRAME,
        x: axis(&field.x, x_title),
        y: axis(&field.y, y_title),
        plots: vec![plot],
        texts: grid_note(&field).into_iter().collect(),
        color_scale: Some(ColorScale {
            plot: 0,
            x: SCALE_AT.0,
            y: SCALE_AT.1,
            width: 0.11,
            height: 1.0 - SCALE_AT.1,
            title: scale_title,
            title_size: 16.0,
            labels,
            ..ColorScale::default()
        }),
        ..Layer::default()
    };
    let notes = field.notes.clone();
    let graph = Graph {
        id: WindowId::NONE,
        name: name.to_string(),
        label: String::new(),
        width: PAGE.0,
        height: PAGE.1,
        layers: vec![layer],
        layout: None,
    };
    Ok((graph, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, d: Designation, v: &[f64]) -> Column {
        Column {
            name: name.into(),
            designation: d,
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        }
    }

    #[test]
    fn three_columns_are_found_by_mark_or_order() {
        use Designation::{X, Y, Z};
        let c: Vec<Column> = [("A", X), ("B", Y), ("C", Y), ("D", Z)]
            .iter()
            .map(|(n, d)| column(n, *d, &[1.0]))
            .collect();
        assert_eq!(xyz_columns(&c, 0..4).unwrap(), [0, 1, 3]);
        assert_eq!(xyz_columns(&c, 3..4).unwrap(), [0, 2, 3]);
        assert_eq!(xyz_columns(&c, 0..3).unwrap(), [0, 1, 2]);
        assert!(xyz_columns(&c, 0..2).is_err());
    }
}
