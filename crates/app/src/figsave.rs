//! What Save writes of the figure finishing edits: the page size, layer frames, a text's
//! colour, box and angle, and the drawn objects. The window is compared with the file's graph,
//! as for every other edit; places the file keeps in whole page units compare within that.

use crate::save::Step;
use exodus_model::{Anchor, Font, Graph, Layer, Rect, Rgba, Shape, ShapeKind, TextFrame};
use exodus_opj::ProjectEdit;

/// One change of a graph the file holds. `None` as a text's place in its layer is the legend.
#[derive(Clone, Debug, PartialEq)]
pub enum FigureOp {
    Page(f64, f64),
    Frame(Rect),
    TextColor(Option<usize>, Rgba),
    TextBox(Option<usize>, TextFrame),
    TextFont(Option<usize>, Option<Font>),
    TextTurn(Option<usize>, f64, f64, f64),
    ShapeSet(usize, Shape),
    ShapeAdd(Shape),
    ShapeDelete(usize),
}

impl FigureOp {
    /// What changes and of what, for the list of changes a refused save shows.
    pub fn describe(&self) -> (&'static str, &'static str) {
        match self {
            FigureOp::Page(..) => ("Page", "page size"),
            FigureOp::Frame(_) => ("Layer", "frame moved or resized"),
            FigureOp::TextColor(..) => ("Text", "text colour"),
            FigureOp::TextBox(..) => ("Text", "text box"),
            FigureOp::TextFont(..) => ("Text", "text font"),
            FigureOp::TextTurn(..) => ("Text", "text angle"),
            FigureOp::ShapeSet(..) => ("Drawn object", "drawn object changed"),
            FigureOp::ShapeAdd(_) => ("Drawn object", "drawn object added"),
            FigureOp::ShapeDelete(_) => ("Drawn object", "drawn object deleted"),
        }
    }

    pub fn apply(
        &self,
        pe: &mut ProjectEdit,
        g: exodus_model::WindowId,
        l: usize,
    ) -> exodus_opj::Result<()> {
        match self {
            FigureOp::Page(w, h) => pe.set_page_size(g, *w, *h),
            FigureOp::Frame(f) => pe.set_layer_frame(g, l, *f),
            FigureOp::TextColor(i, c) => pe.set_text_color(g, l, *i, *c),
            FigureOp::TextBox(i, f) => pe.set_text_box(g, l, *i, *f),
            FigureOp::TextFont(i, f) => pe.set_text_font(g, l, *i, *f),
            FigureOp::TextTurn(i, x, y, r) => pe.set_text_place(g, l, *i, *x, *y, *r),
            FigureOp::ShapeSet(i, s) => pe.set_shape(g, l, *i, s),
            FigureOp::ShapeAdd(s) => pe.add_shape(g, l, s).map(|_| ()),
            FigureOp::ShapeDelete(i) => pe.delete_shape(g, l, *i),
        }
    }
}

pub fn step(g: &Graph, layer: usize, op: FigureOp) -> Step {
    Step::Figure {
        graph: g.name.clone(),
        graph_id: g.id,
        layer,
        op,
    }
}

fn far(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() >= by
}

/// The page and the frames. They go first: moving a frame takes its objects along, and the
/// steps after them put each object where the window has it.
pub fn layout_steps(old: &Graph, new: &Graph) -> Vec<Step> {
    let mut out = Vec::new();
    if far(old.width, new.width, 0.3) || far(old.height, new.height, 0.3) {
        out.push(step(old, 0, FigureOp::Page(new.width, new.height)));
    }
    for (li, (a, b)) in old.layers.iter().zip(&new.layers).enumerate() {
        let (a, b) = (a.frame, b.frame);
        if far(a.x, b.x, 0.3)
            || far(a.y, b.y, 0.3)
            || far(a.width, b.width, 0.3)
            || far(a.height, b.height, 0.3)
        {
            out.push(step(old, li, FigureOp::Frame(b)));
        }
    }
    out
}

fn rgb(c: Option<Rgba>) -> Option<(u8, u8, u8)> {
    c.map(|c| (c.0, c.1, c.2))
}

fn same_shape(a: &Shape, b: &Shape, span: (f64, f64)) -> bool {
    let near = |p: (f64, f64), q: (f64, f64)| {
        let (sx, sy) = if a.anchor == Anchor::Data {
            span
        } else {
            (1.0, 1.0)
        };
        // Infinite values (a shape on the frame) are alike only when equal.
        let alike = |a: f64, b: f64, by: f64| a == b || !far(a, b, by);
        alike(p.0, q.0, 0.002 * sx) && alike(p.1, q.1, 0.002 * sy)
    };
    a.kind == b.kind
        && a.anchor == b.anchor
        && near(a.from, b.from)
        && near(a.to, b.to)
        && rgb(a.color) == rgb(b.color)
        && rgb(a.fill) == rgb(b.fill)
        && !far(a.width, b.width, 0.01)
        && a.dash.len() == b.dash.len()
        && a.dash.iter().zip(&b.dash).all(|(x, y)| !far(*x, *y, 0.05))
        && a.begin == b.begin
        && a.end == b.end
}

/// The drawn objects of layer `li`: deletions from the highest place down, then changes, then
/// the new ones. Areas and leader lines are not edited.
pub fn shape_steps(g: &Graph, li: usize, old: &Layer, new: &Layer) -> Vec<Step> {
    if old.shapes == new.shapes {
        return Vec::new();
    }
    let span = ((old.x.to - old.x.from).abs(), (old.y.to - old.y.from).abs());
    let (a, b) = (&old.shapes, &new.shapes);
    let (pairs, deletes, kept) = align(a, b, span);
    // Changes and additions come before deletions: a new object is a copy of one in the file,
    // which may be one that is deleted here.
    let mut out: Vec<Step> = pairs
        .iter()
        .filter(|&&(i, j)| !same_shape(&a[i], &b[j], span))
        .map(|&(i, j)| step(g, li, FigureOp::ShapeSet(i, b[j].clone())))
        .collect();
    for n in b.iter().skip(kept) {
        if n.kind != ShapeKind::Polygon {
            out.push(step(g, li, FigureOp::ShapeAdd(n.clone())));
        }
    }
    out.extend(
        deletes
            .iter()
            .rev()
            .map(|&i| step(g, li, FigureOp::ShapeDelete(i))),
    );
    out
}

/// Which old object became which new one. The app deletes objects in place, changes them in
/// place and appends new ones, so `new` is some of `old`, in order, followed by additions.
/// The result is the pairs, the deleted old places and how many new ones are not additions.
type Alignment = (Vec<(usize, usize)>, Vec<usize>, usize);

fn align(a: &[Shape], b: &[Shape], span: (f64, f64)) -> Alignment {
    // An edit never changes where coordinates are measured, nor a line into a box.
    let pair_cost = |o: &Shape, n: &Shape| {
        if same_shape(o, n, span) {
            Some(0u32)
        } else {
            let line = |s: &Shape| s.kind == ShapeKind::Line;
            (o.anchor == n.anchor && line(o) == line(n)).then_some(2)
        }
    };
    const GONE: u32 = 3;
    let (m, n) = (a.len(), b.len());
    // best[i][j]: the cost of the rest with old place i and new place j.
    let mut best = vec![vec![0u32; n + 1]; m + 1];
    for i in (0..=m).rev() {
        for j in (0..=n).rev() {
            best[i][j] = if i == m {
                GONE * (n - j) as u32
            } else {
                let skip = GONE + best[i + 1][j];
                let pair = (j < n)
                    .then(|| pair_cost(&a[i], &b[j]).map(|c| c + best[i + 1][j + 1]))
                    .flatten();
                pair.map_or(skip, |p| p.min(skip))
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut pairs, mut deletes) = (Vec::new(), Vec::new());
    while i < m {
        match (j < n).then(|| pair_cost(&a[i], &b[j])).flatten() {
            Some(c) if c + best[i + 1][j + 1] == best[i][j] => {
                pairs.push((i, j));
                (i, j) = (i + 1, j + 1);
            }
            _ => {
                deletes.push(i);
                i += 1;
            }
        }
    }
    (pairs, deletes, j)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(kind: ShapeKind, x: f64) -> Shape {
        Shape {
            kind,
            from: (x, x),
            to: (x + 0.1, x + 0.1),
            ..Shape::default()
        }
    }

    #[test]
    fn a_change_beside_an_addition_is_not_taken_for_deletions() {
        let old = [
            shape(ShapeKind::Rectangle, 0.1),
            shape(ShapeKind::Line, 0.2),
        ];
        let new = [
            shape(ShapeKind::Ellipse, 0.15),
            shape(ShapeKind::Line, 0.2),
            shape(ShapeKind::Line, 0.6),
        ];
        assert_eq!(
            align(&old, &new, (1.0, 1.0)),
            (vec![(0, 0), (1, 1)], vec![], 2)
        );
        assert_eq!(
            align(&old, &new[1..], (1.0, 1.0)),
            (vec![(1, 0)], vec![0], 1)
        );
    }
}
