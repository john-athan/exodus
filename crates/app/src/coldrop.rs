//! Worksheet columns dragged onto a graph pane: each becomes a plot of the layer under the drop
//! point, of the layer's prevailing type, in the next colour its plots do not use. One undo
//! step; Save writes the plots through `ProjectEdit::add_plot`. Also the hidden plots of a layer:
//! the list the graph inspector shows and the Show toggle.

use crate::layout;
use crate::newgraph::COLORS;
use crate::paint::{self, Painter, inset, stroke};
use crate::plotstyle::PlotEdit;
use crate::plotstyleview::InsHit;
use crate::view::{Drag, GridKey, Viewer};
use exodus_model::plotkind::CHANGEABLE;
use exodus_model::{
    ColumnData, ColumnRef, Designation, Graph, Plot, PlotKind, PlotStyle, Rgba, Window,
};
use exodus_scene::{HAlign, Point, Rect};

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// The kind most of the layer's plots have, ties in the order of [`CHANGEABLE`]: what a new plot
/// is drawn as (the writer copies the layer's last plot of that kind).
pub fn prevailing_kind(plots: &[Plot]) -> Option<PlotKind> {
    let mut best: Option<(PlotKind, usize)> = None;
    for k in CHANGEABLE {
        let n = plots
            .iter()
            .filter(|p| p.kind == k && p.function.is_none())
            .count();
        if n > best.map_or(0, |b| b.1) {
            best = Some((k, n));
        }
    }
    best.map(|b| b.0)
}

/// The first of Origin's palette the layer's plots do not use; when all are used, the next one
/// in turn.
pub fn next_color(plots: &[Plot]) -> Rgba {
    COLORS
        .iter()
        .copied()
        .find(|c| !plots.iter().any(|p| p.style.color == *c))
        .unwrap_or(COLORS[plots.len() % COLORS.len()])
}

/// The plot a column adds to a layer: a copy of the layer's last plot of its prevailing type
/// (what the file writer copies), with the column as y, `x` as x and `color`.
pub fn new_plot(
    layer_plots: &[Plot],
    x: Option<ColumnRef>,
    y: ColumnRef,
    color: Rgba,
) -> Result<Plot, String> {
    let kind = prevailing_kind(layer_plots).ok_or_else(|| {
        "The layer has no line, scatter, column, bar or area plot to copy the layout of a new one from."
            .to_string()
    })?;
    let t = layer_plots
        .iter()
        .rev()
        .find(|p| p.kind == kind && p.function.is_none())
        .ok_or("The layer has no plot to copy.")?;
    let mut style: PlotStyle = t.style.clone();
    style.color = color;
    style.symbol_color = None;
    style.points = Vec::new();
    if exodus_model::plotkind::draws_fill(kind) {
        style.fill = Some(color);
    }
    Ok(Plot {
        name: format!("{}_{}", y.book, y.column),
        x,
        y,
        y_error: None,
        x_error: None,
        y_offset: 0.0,
        x_offset: 0.0,
        y_factor: None,
        x_sampling: None,
        rows: None,
        function: None,
        cells: None,
        style,
        ..t.clone()
    })
}

/// The layer whose frame holds page point `q`, else the first.
fn layer_at(g: &Graph, q: Point) -> usize {
    g.layers
        .iter()
        .position(|l| {
            layout::contains(
                Rect {
                    x: l.frame.x,
                    y: l.frame.y,
                    width: l.frame.width,
                    height: l.frame.height,
                },
                q,
            )
        })
        .unwrap_or(0)
}

/// Where a column drag would land and what it would add, or why it cannot.
pub struct DropPlan {
    /// The graph's tree row and the layer.
    pub row: usize,
    pub layer: usize,
    /// The graph pane's rectangle, for the highlight.
    pub pane: Rect,
    pub plots: Result<Vec<Plot>, String>,
}

impl Viewer {
    /// The graph pane under `pos`, when `pos` is not over the pane the columns come from.
    fn col_drop_pane(&mut self, key: GridKey, pos: Point) -> Option<(usize, Rect, Rect)> {
        let v = self.pane_at(pos)?;
        let t = v.tab?;
        if v.id == key.pane || !matches!(self.window(t), Some(Window::Graph(_))) {
            return None;
        }
        Some((t, v.rect, v.parts.body))
    }

    /// What dropping columns `cols` of sheet `sheet` of the book at `key` at `pos` would do.
    pub fn col_drop_plan(
        &mut self,
        key: GridKey,
        sheet: usize,
        cols: &[usize],
        pos: Point,
    ) -> Option<DropPlan> {
        let (row, rect, body) = self.col_drop_pane(key, pos)?;
        let pane = self.pane_at(pos)?.id;
        let pl = self.placement(pane, row, body);
        let Some(Window::Graph(g)) = self.window(row) else {
            return None;
        };
        let layer = pl.map_or(0, |pl| layer_at(g, pl.to_page(pos)));
        let Some(l) = g.layers.get(layer) else {
            return Some(DropPlan {
                row,
                layer,
                pane: rect,
                plots: Err("The graph has no layer to plot into.".into()),
            });
        };
        let plots = if g.layout.is_some() {
            Err(crate::layoutpage::NO_PLOTS.into())
        } else {
            self.col_new_plots(&l.plots, key, sheet, cols)
        };
        Some(DropPlan {
            row,
            layer,
            pane: rect,
            plots,
        })
    }

    fn col_new_plots(
        &self,
        existing: &[Plot],
        key: GridKey,
        sheet: usize,
        cols: &[usize],
    ) -> Result<Vec<Plot>, String> {
        let Some(Window::Workbook(b)) = self.window(key.book) else {
            return Err("The columns are not in a workbook.".into());
        };
        let Some(ws) = b.sheets.get(sheet) else {
            return Err("The sheet is gone.".into());
        };
        let cref = |c: &exodus_model::Column| ColumnRef {
            book: b.name.clone(),
            book_id: b.id,
            sheet: ws.name.clone(),
            column: c.name.clone(),
        };
        let x = ws
            .columns
            .iter()
            .find(|c| c.designation == Designation::X)
            .map(cref);
        let mut all = existing.to_vec();
        let mut out = Vec::new();
        let mut why = None;
        for &ci in cols {
            let Some(c) = ws.columns.get(ci) else {
                continue;
            };
            if !matches!(c.designation, Designation::Y | Designation::Z) {
                why.get_or_insert(format!(
                    "Column {} is not a Y column: only Y columns are plotted.",
                    c.name
                ));
                continue;
            }
            if matches!(c.data, ColumnData::Text(_)) {
                why.get_or_insert(format!("Column {} holds text, not numbers.", c.name));
                continue;
            }
            let color = next_color(&all);
            let mut p = new_plot(&all, x.clone(), cref(c), color)?;
            p.x_sampling = c.sampling.filter(|_| p.x.is_none());
            all.push(p.clone());
            out.push(p);
        }
        if out.is_empty() {
            Err(why.unwrap_or_else(|| "No column to plot.".into()))
        } else {
            Ok(out)
        }
    }

    /// The columns a column-header drag carries: the selected columns of the sheet.
    pub fn drag_columns(&self, key: GridKey, sheet: usize) -> Vec<usize> {
        let Some((b, s, sel)) = self.cells_sel() else {
            return Vec::new();
        };
        if b != key.book || s != sheet {
            return Vec::new();
        }
        let ext = self.extent(b, s);
        sel.block(ext.rows, ext.cols).cols.collect()
    }

    /// A header drag that reaches a graph pane carries the columns there.
    pub fn drag_cells_or_columns(&mut self, key: GridKey, sheet: usize, pos: Point) {
        let cols = self.drag_columns(key, sheet);
        if !cols.is_empty() && self.col_drop_pane(key, pos).is_some() {
            self.drag = Drag::Columns {
                key,
                sheet,
                cols,
                at: pos,
            };
            return;
        }
        self.drag_cells(key, sheet, pos);
    }

    /// The pointer moves while columns are carried: over a graph pane they stay carried,
    /// elsewhere the drag selects cells again.
    pub fn drag_columns_to(&mut self, key: GridKey, sheet: usize, cols: Vec<usize>, pos: Point) {
        if self.col_drop_pane(key, pos).is_some() {
            self.drag = Drag::Columns {
                key,
                sheet,
                cols,
                at: pos,
            };
        } else {
            self.drag = Drag::Cells {
                key,
                sheet,
                shape: crate::gridsel::Shape::Columns,
            };
            self.drag_cells(key, sheet, pos);
        }
    }

    /// The columns are dropped at `pos`.
    pub fn drop_columns(&mut self, key: GridKey, sheet: usize, cols: &[usize], pos: Point) {
        let Some(plan) = self.col_drop_plan(key, sheet, cols, pos) else {
            return;
        };
        match plan.plots {
            Err(why) => self.sheet_warning = Some(format!("Not plotted: {why}")),
            Ok(plots) => {
                let Some(Window::Graph(g)) = self.window(plan.row) else {
                    return;
                };
                let mut at = g.layers[plan.layer].plots.len();
                let who = match plots.len() {
                    1 => plots[0].y.column.clone(),
                    n => format!("{n} columns"),
                };
                let name = g.name.clone();
                let edits = plots
                    .into_iter()
                    .map(|p| {
                        at += 1;
                        PlotEdit::Add {
                            at: at - 1,
                            plot: Box::new(p),
                        }
                    })
                    .collect();
                self.sheet_warning = None;
                self.style_commit(
                    plan.row,
                    plan.layer,
                    edits,
                    &format!("Plot {who} in {name}"),
                    None,
                );
            }
        }
    }

    /// The highlight of the graph pane the carried columns would land in, and what they add.
    pub fn draw_col_drop(&mut self, p: &mut Painter<'_>) {
        let th = p.th;
        let Drag::Columns {
            key,
            sheet,
            ref cols,
            at,
        } = self.drag
        else {
            return;
        };
        let cols = cols.clone();
        let Some(plan) = self.col_drop_plan(key, sheet, &cols, at) else {
            return;
        };
        let (ink, label) = match &plan.plots {
            Ok(v) => (
                th.accent,
                format!(
                    "Plot {}",
                    v.iter()
                        .map(|p| p.y.column.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
            Err(why) => (th.warn, why.clone()),
        };
        p.fill(plan.pane, th.soft);
        p.path(
            paint::rect_path(inset(plan.pane, 1.0)),
            None,
            Some(stroke(ink, 2.0)),
        );
        let w = p.text_width(&label, 13.0, true) + 24.0;
        let cx = plan.pane.x + plan.pane.width / 2.0;
        let cy = plan.pane.y + plan.pane.height / 2.0;
        let pill = r(cx - w / 2.0, cy - 13.0, w, 26.0);
        p.shadow(pill);
        p.round(pill, 6.0, Some(th.field), Some(ink));
        p.text(
            cx - w / 2.0 + 12.0,
            cy,
            &label,
            13.0,
            true,
            th.text,
            HAlign::Left,
        );
    }

    // -- hidden plots ------------------------------------------------------------------------

    /// The plots of layer `layer` of graph `row` that are hidden now, each with the place it
    /// takes among the drawn ones when shown. The list is the one the file had when it was
    /// opened, then every hide and show the history has done.
    pub fn hidden_of(&self, row: usize, layer: usize) -> Vec<(usize, Plot)> {
        let id = self.window_id(row);
        let mut list: Vec<(usize, Plot)> = self
            .hidden0
            .iter()
            .filter(|h| h.graph == id && h.layer == layer)
            .flat_map(|h| h.plots.iter().map(|p| (p.at, p.plot.clone())))
            .collect();
        for cmd in self.history.done() {
            let Some(sc) = &cmd.style else {
                continue;
            };
            if sc.graph != row || sc.layer != layer {
                continue;
            }
            for e in &sc.edits {
                match e {
                    PlotEdit::Hide { plot, was } => {
                        for h in &mut list {
                            if h.0 > *plot {
                                h.0 -= 1;
                            }
                        }
                        list.push((*plot, (**was).clone()));
                    }
                    PlotEdit::Show { at, plot } => {
                        list.retain(|h| !(h.1.name == plot.name && h.1.y == plot.y));
                        for h in &mut list {
                            if h.0 > *at {
                                h.0 += 1;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        list
    }

    /// Shows hidden plot `k` of the layer's list again: one undoable step.
    pub fn show_hidden(&mut self, row: usize, layer: usize, k: usize) {
        let list = self.hidden_of(row, layer);
        let Some((at, plot)) = list.get(k).cloned() else {
            return;
        };
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        let Some(l) = g.layers.get(layer) else {
            return;
        };
        let at = at.min(l.plots.len());
        let label = format!("Show {}", plot.y.column);
        self.style_commit(
            row,
            layer,
            vec![PlotEdit::Show {
                at,
                plot: Box::new(plot),
            }],
            &label,
            None,
        );
    }

    /// The hidden plots of one layer in the graph inspector, one row each with its "Show"
    /// toggle. Draws from `*y` down and moves it.
    pub fn draw_hidden_rows(
        &self,
        p: &mut Painter<'_>,
        x: f64,
        y: &mut f64,
        w: f64,
        row: usize,
        layer: usize,
    ) {
        let th = p.th;
        for (k, (_, pl)) in self.hidden_of(row, layer).iter().enumerate() {
            let src = match &pl.x {
                Some(xr) => format!("{} vs {}", pl.y.column, xr.column),
                None => pl.y.column.clone(),
            };
            let top = *y;
            p.text(x, top + 9.0, "Hidden", 12.0, false, th.muted, HAlign::Left);
            let what = format!("{src} \u{b7} {}", crate::draw::plot_kind(pl.kind));
            let run = p.fit_run(paint::sans(&what, 12.0, false, th.muted), w - 92.0 - 52.0);
            p.runs(x + 92.0, top + 9.0, vec![run], HAlign::Left);
            let b = r(x + w - 46.0, top + 1.0, 46.0, 18.0);
            p.round(b, 5.0, Some(th.field), Some(th.line));
            p.text(
                b.x + b.width / 2.0,
                b.y + 9.0,
                "Show",
                11.0,
                false,
                th.text,
                HAlign::Center,
            );
            self.style
                .hits
                .borrow_mut()
                .push((r(x - 6.0, top, w + 12.0, 20.0), InsHit::Hidden(layer, k)));
            *y += 22.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot(kind: PlotKind, color: Rgba) -> Plot {
        Plot {
            kind,
            style: PlotStyle {
                color,
                ..PlotStyle::default()
            },
            ..Plot::default()
        }
    }

    #[test]
    fn the_prevailing_kind_is_the_most_common_ties_in_order() {
        let a = Rgba(0, 0, 0, 255);
        assert_eq!(prevailing_kind(&[]), None);
        let v = [plot(PlotKind::Scatter, a), plot(PlotKind::Line, a)];
        assert_eq!(prevailing_kind(&v), Some(PlotKind::Line));
        let v = [
            plot(PlotKind::Scatter, a),
            plot(PlotKind::Scatter, a),
            plot(PlotKind::Line, a),
        ];
        assert_eq!(prevailing_kind(&v), Some(PlotKind::Scatter));
    }

    #[test]
    fn the_next_colour_is_the_first_one_not_used_then_cycles() {
        let used: Vec<Plot> = COLORS[..2]
            .iter()
            .map(|c| plot(PlotKind::Line, *c))
            .collect();
        assert_eq!(next_color(&used), COLORS[2]);
        let all: Vec<Plot> = COLORS.iter().map(|c| plot(PlotKind::Line, *c)).collect();
        assert_eq!(next_color(&all), COLORS[0]);
    }

    #[test]
    fn a_new_plot_copies_the_last_plot_of_the_prevailing_kind() {
        let red = Rgba(255, 0, 0, 255);
        let mut t = plot(PlotKind::Column, red);
        t.y_error = Some(ColumnRef::default());
        t.style.symbol_color = Some(red);
        let y = ColumnRef {
            book: "Book1".into(),
            column: "C".into(),
            ..ColumnRef::default()
        };
        let blue = Rgba(0, 0, 255, 255);
        let n = new_plot(&[t], None, y.clone(), blue).unwrap();
        assert_eq!(n.kind, PlotKind::Column);
        assert_eq!(n.name, "Book1_C");
        assert_eq!(n.y, y);
        assert_eq!(n.y_error, None);
        assert_eq!(n.style.color, blue);
        assert_eq!(n.style.fill, Some(blue));
        assert_eq!(n.style.symbol_color, None);
        assert!(new_plot(&[], None, y, blue).is_err());
    }
}
