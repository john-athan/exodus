//! A layer added to a graph the file holds, and its last layer removed
//! (`docs/format/new-graphs.md`, "Linked layers").
//!
//! An added layer is written the way a layer of a new graph is: a copy of a layer of the same
//! window with every field the writer understands set from the wanted [`Layer`]. Both work on
//! the bytes of the other edits, and the written file is read back and compared.

use super::*;
use exodus_model::{Graph, Layer};

#[derive(Clone, Debug)]
pub(super) enum LayerOp {
    Add {
        graph: WindowId,
        layer: Box<Layer>,
        /// The new text of the legend of the layer it is linked to, which may name its plots.
        legend: Option<String>,
    },
    Delete {
        graph: WindowId,
        layer: usize,
    },
}

impl LayerOp {
    pub(super) fn apply(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        match self {
            LayerOp::Add {
                graph,
                layer,
                legend,
            } => add(bytes, *graph, layer, legend.as_deref()),
            LayerOp::Delete { graph, layer } => delete(bytes, *graph, *layer),
        }
    }
}

fn graph_of(p: &exodus_model::Project, id: WindowId) -> Result<Graph> {
    match p.root.window(id) {
        Some(Window::Graph(g)) if g.layout.is_none() => Ok(g.clone()),
        _ => Err(refuse("not a graph of the file")),
    }
}

/// Reads `out` back, takes the window's graph as the edit's and verifies everything else.
fn check(pe: &mut ProjectEdit, out: &[u8], id: WindowId, want: &Graph, unit: f64) -> Result<()> {
    let back = crate::read_project(out)?.project;
    let got = graph_of(&back, id)?;
    if got.layers.len() != want.layers.len() {
        return Err(refuse("read back, the graph has another number of layers"));
    }
    if let Some(what) = newgraph::differs(want, &got, unit) {
        return Err(refuse(format!(
            "read back, the graph is not the one wanted: {what}"
        )));
    }
    pe.graph.edited.insert(id);
    pe.graph.edited_names.insert(got.name.clone());
    if let Some(Window::Graph(g)) = pe.after.root.window_mut(id) {
        *g = got;
    }
    pe.verify(out)
        .map_err(|e| refuse(format!("verification failed: {e}")))
}

fn add(bytes: &[u8], id: WindowId, layer: &Layer, legend: Option<&str>) -> Result<Vec<u8>> {
    let mut pe = ProjectEdit::open(bytes.to_vec())?;
    pe.check_text_allowed("a new layer")?;
    let wi = pe.graph_window(id)?;
    let before = graph_of(&pe.before.project, id)?;
    let n = before.layers.len();
    if n != pe.graph.windows[wi].layers.len() {
        return Err(refuse("not every layer of the graph is read"));
    }
    if let Some(why) = newgraph::not_written_layer(layer) {
        return Err(refuse(why));
    }
    let h = &pe.graph.windows[wi].header.payload;
    let dpi = u16_at(h, 0x57)
        .filter(|&d| d > 0)
        .ok_or_else(|| refuse("the graph has no page resolution"))?;
    let unit = 72.0 / f64::from(dpi);
    let source = layer.link.map_or(0, |l| l.layer);
    if !pe.copyable_layer(wi, source) {
        return Err(refuse(
            "the records of the layer to copy are too short for a further layer",
        ));
    }
    let mut plan = pe.graph_layer_plan(wi, source, n, layer, unit)?;
    let uid = pe.next_object_id();
    newgraph::set_layer_id(&mut plan.header, uid)?;
    if matches!(pe.backend, Backend::Opj(_)) {
        let rec = pe.layer_rec(&plan);
        pe.news.layer_recs.push((wi, rec));
    } else {
        let group = pe.layer_group(&plan)?;
        pe.news.layer_groups.push((wi, group));
    }
    let out = pe.build()?;
    let mut want = before;
    want.layers.push(layer.clone());
    check(&mut pe, &out, id, &want, unit)?;
    match legend {
        Some(text) => {
            let parent = layer.link.map_or(0, |l| l.layer);
            let mut pe = ProjectEdit::open(out)?;
            pe.legend_over_hidden = true;
            pe.set_legend_text(id, parent, text)?;
            pe.to_bytes()
        }
        None => Ok(out),
    }
}

fn delete(bytes: &[u8], id: WindowId, layer: usize) -> Result<Vec<u8>> {
    let mut pe = ProjectEdit::open(bytes.to_vec())?;
    let wi = pe.graph_window(id)?;
    let mut want = graph_of(&pe.before.project, id)?;
    let n = want.layers.len();
    if n < 2 {
        return Err(refuse("a graph keeps at least one layer"));
    }
    if layer + 1 != n || n != pe.graph.windows[wi].layers.len() {
        return Err(refuse(
            "only the last layer can be removed: the layers after it are named by their number",
        ));
    }
    let (sample, name) = (format!("\\l({n}."), format!("%({n}."));
    let named = want.layers[..layer].iter().any(|l| {
        l.legend
            .iter()
            .chain(&l.texts)
            .any(|t| t.text.contains(&sample) || t.text.contains(&name))
    });
    if named {
        return Err(refuse(
            "a legend or text of another layer names this layer's plots; change it first",
        ));
    }
    pe.news.dropped.push((wi, layer));
    let out = pe.build()?;
    want.layers.pop();
    check(&mut pe, &out, id, &want, 1.0)?;
    Ok(out)
}

impl ProjectEdit {
    /// Adds `layer` after the last layer of the graph. `legend`, if given, becomes the legend
    /// text of the layer it is linked to. Written by [`ProjectEdit::to_bytes`] after the other
    /// edits; refused, with the reason, when the file cannot take it.
    pub fn add_layer(
        &mut self,
        graph: WindowId,
        layer: &Layer,
        legend: Option<&str>,
    ) -> Result<()> {
        self.layer_op(LayerOp::Add {
            graph,
            layer: Box::new(layer.clone()),
            legend: legend.map(str::to_string),
        })
    }

    /// Removes the graph's last layer, `layer`. Refused when it is not the last one or a text
    /// of another layer names it.
    pub fn delete_layer(&mut self, graph: WindowId, layer: usize) -> Result<()> {
        self.layer_op(LayerOp::Delete { graph, layer })
    }

    fn layer_op(&mut self, op: LayerOp) -> Result<()> {
        op.apply(&self.to_bytes()?)?;
        self.layer_ops.push(op);
        Ok(())
    }

    /// Whether the header and axis records of layer `l` of graph window `w` are long enough to
    /// be set in a copy.
    pub(super) fn copyable_layer(&self, w: usize, l: usize) -> bool {
        self.graph
            .windows
            .get(w)
            .and_then(|w| w.layers.get(l))
            .is_some_and(|l| {
                l.header.payload.len() >= 0x105 && l.axis_params[..2].iter().all(|a| a.len() >= 6)
            })
    }
}
