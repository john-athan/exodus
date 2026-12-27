//! Structural edits of a file's own graphs: texts and the legend added, moved, resized and
//! deleted, plots deleted, added, hidden and shown, symbols hollowed, lines switched off
//! (`docs/format/graph-objects.md`, `docs/saving.md`, "Structural edits").
//!
//! Nothing is invented. A new object is a copy of one the file already holds (a text of the same
//! layer, else of the same graph, else of the file), so every field this module does not set has
//! a value Origin itself wrote for that kind of object in this very file. The fields it sets are
//! the ones the reader decodes (position, size, name, text, colour) and the ones that must be
//! unique or must agree with them (the name, the two position fractions beside the rectangle,
//! the size the `.opj` header repeats). What is not known stays as the template has it, or the
//! edit is refused.
//!
//! The record lists stay as they were read; a deleted record is marked and a new one is kept
//! beside the list, both by the record's original place. Every other edit keeps working on
//! those places: a new record has the place after the last one the file has, and
//! [`GraphEdits::payload`] answers for it. The writers (`structure_into_opj`,
//! `structure_into_opju`) apply the marks last.

use super::*;
use crate::graph::{renumber_legend, text_frame};
use crate::records::{CurveRec, Record};
use exodus_model::TextLabel;

// Annotation header fields (all texts and legends of the corpus: header at least 0x6B bytes).
const ANN_RECT: usize = 0x03;
const ANN_FRAC: usize = 0x13;
const ANN_COLOUR: usize = 0x33;
const ANN_UID: usize = 0x67;
const ANN_HEADER_MIN: usize = ANN_UID + 4;
// Annotation block 1 fields of a text and a legend.
const B1_ROTATION: usize = 0x02;
const B1_SIZE: usize = 0x04;
const B1_FILL: usize = 0x1A;
const B1_OUTLINE_WIDTH: usize = 0x28;
const B1_MIN: usize = 0x2E;
// Layer header: the layer frame in page units.
const LAYER_FRAME: usize = 0x71;

/// An annotation added to a layer: the records Origin keeps for a text or legend. Block 3,
/// the attribute record and the extras are empty (templates are chosen so).
#[derive(Clone, Debug)]
pub(in crate::write) struct NewAnn {
    pub header: Vec<u8>,
    pub block1: Vec<u8>,
    pub block2: Vec<u8>,
}

/// A curve added to a layer: a copy of the records of one the layer has, with the header's
/// fields set (`plot_edit.rs`). Origin keeps a style block in the data record of every curve, so
/// a new one carries the template's; in `.opj` only the header and data record exist.
#[derive(Clone, Debug)]
pub(in crate::write) struct NewCurve {
    pub header: Vec<u8>,
    pub storage: Vec<u8>,
    pub data: Vec<u8>,
    pub extra: Vec<u8>,
}

/// The objects added and deleted, by window, layer and the place the record has in its list.
#[derive(Debug, Default)]
pub(in crate::write) struct Structure {
    /// Deleted annotations, by original place; a new annotation's place is the list's length
    /// plus its index in `ann_new`.
    pub ann_del: BTreeSet<(usize, usize, usize)>,
    pub ann_new: BTreeMap<(usize, usize), Vec<NewAnn>>,
    pub cur_del: BTreeSet<(usize, usize, usize)>,
    /// The curves added.
    pub cur_new: BTreeMap<(usize, usize), Vec<NewCurve>>,
}

impl GraphEdits {
    /// The annotations the file holds in a layer, groups' members included.
    pub(super) fn ann_orig(&self, w: usize, l: usize) -> usize {
        self.windows
            .get(w)
            .and_then(|x| x.layers.get(l))
            .map_or(0, |l| {
                let mut all = Vec::new();
                flat(&l.annotations, false, &mut all);
                all.len()
            })
    }

    /// The annotations of a layer with the new ones.
    pub(super) fn ann_total(&self, w: usize, l: usize) -> usize {
        self.ann_orig(w, l) + self.st.ann_new.get(&(w, l)).map_or(0, Vec::len)
    }

    pub(super) fn curve_orig(&self, w: usize, l: usize) -> usize {
        self.windows
            .get(w)
            .and_then(|x| x.layers.get(l))
            .map_or(0, |l| l.curves.len())
    }

    pub(super) fn curve_total(&self, w: usize, l: usize) -> usize {
        self.curve_orig(w, l) + self.st.cur_new.get(&(w, l)).map_or(0, Vec::len)
    }

    /// Whether the record is one of an object added by an edit.
    pub(super) fn is_new(&self, loc: GRec) -> bool {
        match loc {
            GRec::Curve(w, l, c) => c >= self.curve_orig(w, l),
            GRec::AnnHeader(w, l, k) | GRec::AnnText(w, l, k) | GRec::AnnBlock1(w, l, k) => {
                k >= self.ann_orig(w, l)
            }
            GRec::Layer(..) => false,
        }
    }

    /// The payload of a record of an added object.
    pub(super) fn new_payload(&self, loc: GRec) -> Option<&[u8]> {
        match loc {
            GRec::Curve(w, l, c) => {
                let j = c.checked_sub(self.curve_orig(w, l))?;
                self.st
                    .cur_new
                    .get(&(w, l))?
                    .get(j)
                    .map(|n| n.header.as_slice())
            }
            GRec::AnnHeader(w, l, k) | GRec::AnnText(w, l, k) | GRec::AnnBlock1(w, l, k) => {
                let j = k.checked_sub(self.ann_orig(w, l))?;
                let n = self.st.ann_new.get(&(w, l))?.get(j)?;
                Some(match loc {
                    GRec::AnnHeader(..) => &n.header,
                    GRec::AnnBlock1(..) => &n.block1,
                    _ => &n.block2,
                })
            }
            GRec::Layer(..) => None,
        }
    }

    /// The names of a layer's annotations, the deleted ones left out.
    fn ann_names(&self, w: usize, l: usize) -> Vec<String> {
        (0..self.ann_total(w, l))
            .filter(|&k| !self.st.ann_del.contains(&(w, l, k)))
            .filter_map(|k| self.payload(GRec::AnnHeader(w, l, k)))
            .map(|h| self.ann_name(h))
            .collect()
    }
}

/// Which text object of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Obj {
    Legend,
    Text(usize),
}

fn i16_at(h: &[u8], at: usize) -> Option<i16> {
    h.get(at..at + 2).map(|b| i16::from_le_bytes([b[0], b[1]]))
}

fn names_plots(t: &str) -> bool {
    t.contains("\\l(") || t.contains("\\L(") || t.contains("%(")
}

/// The lines of a legend text without the ones naming plot `gone` of layer `target` (numbers
/// from 1, as stored), the later plots of that layer moved up by one.
fn without_curve(text: &str, own: usize, target: usize, gone: usize) -> String {
    let map = |layer: Option<usize>, n: usize| -> Option<usize> {
        if layer.unwrap_or(own) != target || n < gone {
            Some(n)
        } else if n == gone {
            None
        } else {
            Some(n - 1)
        }
    };
    text.split_inclusive('\n')
        .filter_map(|line| renumber(line, &map).ok())
        .collect()
}

impl ProjectEdit {
    // -- helpers -------------------------------------------------------------------------------

    /// Structural edits keep to layers without groups of objects (`.opj` only), whose members
    /// share their list's places.
    pub(super) fn no_groups(&self, wi: usize, layer: usize) -> Result<()> {
        let mut all = Vec::new();
        flat(
            &self.graph.windows[wi].layers[layer].annotations,
            false,
            &mut all,
        );
        if all.len() != self.graph.windows[wi].layers[layer].annotations.len() {
            return Err(refuse(
                "the layer holds groups of objects; adding and deleting objects there is not written",
            ));
        }
        Ok(())
    }

    /// The layer frame in page units: left, top, right, bottom.
    fn frame_units(&self, wi: usize, layer: usize) -> Result<[f64; 4]> {
        let h = self
            .graph
            .payload(GRec::Layer(wi, layer))
            .ok_or_else(|| refuse("the layer header is missing"))?;
        let at = |o: usize| i16_at(h, LAYER_FRAME + o).map(f64::from);
        match (at(0), at(2), at(4), at(6)) {
            (Some(l), Some(t), Some(r), Some(b)) if r > l && b > t => Ok([l, t, r, b]),
            _ => Err(refuse(
                "the layer's frame is not stored where the reader finds it",
            )),
        }
    }

    /// The text objects of a layer that name plots by number, with the text as stored.
    pub(super) fn plot_naming_texts(
        &self,
        wi: usize,
        li: usize,
        layer: &Layer,
    ) -> Result<Vec<(Obj, usize, String)>> {
        let slots = self.graph.slots(wi, li);
        if slots.texts.len() != layer.texts.len() {
            return Err(refuse(format!(
                "layer {} stores {} texts and shows {} (point labels or emptied texts); which one names plots cannot be told",
                li + 1,
                slots.texts.len(),
                layer.texts.len()
            )));
        }
        let mut out = Vec::new();
        let objs = slots.legend.map(|k| (Obj::Legend, k)).into_iter().chain(
            slots
                .texts
                .iter()
                .enumerate()
                .map(|(i, &k)| (Obj::Text(i), k)),
        );
        for (o, k) in objs {
            let stored = self.graph.text_of(
                self.graph
                    .payload(GRec::AnnText(wi, li, k))
                    .ok_or_else(|| refuse("a text has no text record"))?,
            );
            if names_plots(&stored) {
                out.push((o, k, stored));
            }
        }
        Ok(out)
    }

    /// For each layer, each curve of the file by its number (from 0, deleted ones left out) the
    /// model plot it is, as the reader numbers them (`renumber_legend`).
    pub(super) fn model_maps(&self, wi: usize, graph: WindowId) -> Result<Vec<Vec<Option<usize>>>> {
        let g = match self.after.root.window(graph) {
            Some(Window::Graph(g)) => g,
            _ => return Err(refuse("not a graph")),
        };
        let mut out = Vec::new();
        for (li, l) in g.layers.iter().enumerate() {
            let pc = self.plot_curves(wi, li, l)?;
            out.push(
                (0..self.graph.curve_total(wi, li))
                    .filter(|&ci| !self.graph.st.cur_del.contains(&(wi, li, ci)))
                    .map(|ci| pc.iter().position(|&c| c == ci))
                    .collect(),
            );
        }
        Ok(out)
    }

    pub(super) fn set_model_text(&mut self, graph: WindowId, layer: usize, o: Obj, text: String) {
        let l = self.layer_mut(graph, layer);
        match o {
            Obj::Legend => {
                if let Some(t) = &mut l.legend {
                    t.text = text;
                }
            }
            Obj::Text(i) => l.texts[i].text = text,
        }
    }

    /// The bytes of a text: encoded as the file does, ending with its NUL; the refusals are the
    /// ones of [`ProjectEdit::set_text`].
    fn text_bytes(&self, graph: WindowId, wi: usize, layer: usize, text: &str) -> Result<Vec<u8>> {
        if text.contains('\0') {
            return Err(refuse("a text cannot hold a NUL"));
        }
        if let Some(s) = SUBSTITUTED.iter().find(|s| text.contains(**s)) {
            return Err(refuse(format!(
                "{s} is replaced when the file is read; the text would read back otherwise"
            )));
        }
        let file = self.to_file_numbers(graph, wi, layer, text)?;
        let mut bytes = if matches!(self.backend, Backend::Opj(_)) {
            let b = self.graph.cp.encode(&file).ok_or_else(|| {
                refuse("the text has characters the .opj code page (Windows-1252) cannot hold")
            })?;
            if decode_annotation_text(self.graph.cp, &b) != file {
                return Err(refuse(
                    "the text would read back otherwise (a font that names its own code page)",
                ));
            }
            b
        } else {
            file.into_bytes()
        };
        bytes.push(0);
        Ok(bytes)
    }

    /// The font size factor the reader applies to a text of this layer.
    fn text_factor(&self, wi: usize, layer: usize, on_page: bool) -> f64 {
        if on_page {
            1.0
        } else {
            layer_factor(
                self.graph
                    .payload(GRec::Layer(wi, layer))
                    .unwrap_or_default(),
            )
        }
    }

    // -- a template -----------------------------------------------------------------------------

    /// Whether annotation `k` of layer `l` of window `w` can be copied for a new one: a plain
    /// object (no group, no block 3, no extra records) whose fields this module sets exist.
    pub(in crate::write) fn template_ok(&self, w: usize, l: usize, k: usize) -> bool {
        let Some(layer) = self.graph.windows.get(w).and_then(|x| x.layers.get(l)) else {
            return false;
        };
        let mut all = Vec::new();
        flat(&layer.annotations, false, &mut all);
        let Some((a, inner)) = all.get(k) else {
            return false;
        };
        if *inner || !a.block3.payload.is_empty() {
            return false;
        }
        let Block2::Data(_) = &a.block2 else {
            return false;
        };
        let (Some(h), Some(b1), Some(b2)) = (
            self.graph.payload(GRec::AnnHeader(w, l, k)),
            self.graph.payload(GRec::AnnBlock1(w, l, k)),
            self.graph.payload(GRec::AnnText(w, l, k)),
        ) else {
            return false;
        };
        if h.len() < ANN_HEADER_MIN
            || b1.len() < B1_MIN
            || h.get(ANN_ATTACH).is_none_or(|b| b & 0x10 != 0)
            || self.graph.text_of(b2).contains("$(")
        {
            return false;
        }
        match &self.backend {
            Backend::Opj(_) => true,
            Backend::Opju(o, _) => o
                .tree()
                .windows
                .get(w)
                .and_then(|x| x.layers.get(l))
                .and_then(|x| x.annotations.get(k))
                .is_some_and(|n| {
                    n.header.frame == Frame::Token
                        && n.storage.frame == Frame::Empty
                        && n.block1.frame == Frame::Token
                        && n.block2.frame == Frame::Raw
                        && n.block3.frame == Frame::Empty
                        && n.extras.iter().all(|e| e.frame == Frame::Empty)
                }),
        }
    }

    /// A text (or legend) of the layer, else of its graph, else of the file, to copy.
    pub(in crate::write) fn find_template(
        &self,
        wi: usize,
        layer: usize,
        legend: bool,
    ) -> Result<(usize, usize, usize)> {
        let mut order = vec![(wi, layer)];
        order.extend(
            (0..self.graph.windows[wi].layers.len())
                .filter(|&l| l != layer)
                .map(|l| (wi, l)),
        );
        for (w, win) in self.graph.windows.iter().enumerate() {
            if w != wi {
                order.extend((0..win.layers.len()).map(|l| (w, l)));
            }
        }
        // A plain object of the wanted kind first; else the other kind (a text and a legend
        // share one layout, `docs/format/graph-objects.md`), else a shown axis title.
        for pass in 0..3 {
            for &(w, l) in &order {
                let slots = self.graph.slots(w, l);
                let ks: Vec<usize> = match (pass, legend) {
                    (0, true) | (1, false) => slots.legend.into_iter().collect(),
                    (0, false) | (1, true) => slots.texts,
                    _ => slots.titles.iter().map(|t| t.1).collect(),
                };
                let orig = self.graph.ann_orig(w, l);
                if let Some(&k) = ks.iter().find(|&&k| k < orig && self.template_ok(w, l, k)) {
                    return Ok((w, l, k));
                }
            }
        }
        Err(refuse(format!(
            "the file holds no plain text, legend or axis title to copy the layout of a new {} from",
            if legend { "legend" } else { "text" }
        )))
    }

    // -- add -----------------------------------------------------------------------------------

    /// Adds a text label to a layer; returns its place in [`Layer::texts`]. The text, position
    /// (fractions of the layer frame, the label's top-left corner), size (points; 0 is the
    /// default) and colour are stored; a label has no rotation, outline or fill here.
    pub fn add_text(&mut self, graph: WindowId, layer: usize, label: &TextLabel) -> Result<usize> {
        let at = self.graph_layer(graph, layer)?.1.texts.len();
        self.add_annotation(graph, layer, label, false)?;
        Ok(at)
    }

    /// Adds the legend of a layer that has none.
    pub fn add_legend(&mut self, graph: WindowId, layer: usize, label: &TextLabel) -> Result<()> {
        self.add_annotation(graph, layer, label, true)
    }

    fn add_annotation(
        &mut self,
        graph: WindowId,
        layer: usize,
        label: &TextLabel,
        legend: bool,
    ) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let frame_w = l.frame.width;
        let (have_legend, n_texts) = (l.legend.is_some(), l.texts.len());
        self.no_groups(wi, layer)?;
        if self.graph.windows[wi].layers[layer].annotations.is_empty() {
            return Err(refuse(
                "the layer holds no object to place a new one after; not written",
            ));
        }
        let slots = self.graph.slots(wi, layer);
        let names = self.graph.ann_names(wi, layer);
        if legend {
            if have_legend
                || slots.legend.is_some()
                || names.iter().any(|n| n.eq_ignore_ascii_case("legend"))
            {
                return Err(refuse("the layer has a legend object already"));
            }
        } else if slots.texts.len() != n_texts {
            return Err(refuse(format!(
                "the layer stores {} texts and shows {n_texts} (point labels or emptied texts); a new one could not be told from them",
                slots.texts.len()
            )));
        }
        if label.text.trim().is_empty() {
            return Err(refuse(
                "an empty text is not an object: the reader drops it",
            ));
        }
        if label.rotation != 0.0 || !label.x.is_finite() || !label.y.is_finite() {
            return Err(refuse(
                "a new text has no rotation and needs a position on the page",
            ));
        }
        if !label.size.is_finite() || label.size < 0.0 {
            return Err(refuse("a font size must be a positive number of points"));
        }
        let colour = rgb_field(label.color)?;
        let f = self.text_factor(wi, layer, false);
        let raw = (label.size / f).round();
        if !(0.0..=255.0).contains(&raw) {
            return Err(refuse(format!(
                "a font size is stored in one byte; {} pt is out of its range",
                label.size
            )));
        }
        let size = raw * f;
        let [fl, ft, fr, fb] = self.frame_units(wi, layer)?;
        let (tw, tl, tk) = self.find_template(wi, layer, legend)?;
        let mut h = self
            .graph
            .payload(GRec::AnnHeader(tw, tl, tk))
            .expect("template header")
            .to_vec();
        let mut b1 = self
            .graph
            .payload(GRec::AnnBlock1(tw, tl, tk))
            .expect("template block 1")
            .to_vec();
        let mut b2 = self.text_bytes(graph, wi, layer, &label.text)?;
        // The box: the top-left corner at the label's place, a size from the text and the font.
        let left = (fl + label.x * (fr - fl)).round();
        let top = (ft + label.y * (fb - ft)).round();
        let pt_per_unit = if frame_w > 0.0 {
            frame_w / (fr - fl)
        } else {
            1.0
        };
        let font = if size > 0.0 { size } else { 10.0 };
        let lines = label.text.split('\n').count().max(1) as f64;
        let longest = label
            .text
            .split('\n')
            .map(|s| s.chars().filter(|c| !"\\()".contains(*c)).count())
            .max()
            .unwrap_or(1) as f64;
        let w_units = ((0.6 * font * longest) / pt_per_unit).ceil().max(1.0);
        let h_units = ((1.3 * font * lines) / pt_per_unit).ceil().max(1.0);
        let in_range = |v: f64| (-32000.0..=32000.0).contains(&v);
        if ![left, top, left + w_units, top + h_units]
            .into_iter()
            .all(in_range)
        {
            return Err(refuse("the label's place is off the page's range"));
        }
        let rect = [left, top, left + w_units, top + h_units];
        for (i, v) in rect.iter().enumerate() {
            put(
                &mut h,
                ANN_RECT + 2 * i,
                &(*v as i16).to_le_bytes(),
                "text rectangle",
            )?;
        }
        let (x, y) = ((left - fl) / (fr - fl), (top - ft) / (fb - ft));
        put(&mut h, ANN_FRAC, &x.to_le_bytes(), "text position")?;
        put(&mut h, ANN_FRAC + 8, &y.to_le_bytes(), "text position")?;
        // Attached to the layer frame, shown. The bytes that tell a legend from a text (attach
        // 0x20, block 1 0x09 = 0x40, fill 11 00 00 00 and 0x28 = 0xFA in the 196 to 208 legends
        // of the corpus's large layouts; none of them in texts) follow the new object's kind
        // when the template is of the other.
        h[ANN_ATTACH] &= 0xC0;
        if legend {
            h[ANN_ATTACH] |= 0x20;
            if b1.len() > 0x28 {
                b1[0x09] = 0x40;
                b1[B1_FILL..B1_FILL + 4].copy_from_slice(&[0x11, 0, 0, 0]);
                b1[0x28] = 0xFA;
            }
        } else {
            b1[0x09] = 0;
        }
        // A name the layer does not have; the object id is 0, as 125 texts and 51 legends of
        // the corpus have.
        let name = if legend {
            "Legend".to_string()
        } else {
            (0..)
                .map(|n| {
                    if n == 0 {
                        "Text".to_string()
                    } else {
                        format!("Text{n}")
                    }
                })
                .find(|c| !names.iter().any(|x| x.eq_ignore_ascii_case(c)))
                .expect("some name is free")
        };
        h[ANN_NAME..ANN_UID].fill(0);
        h[ANN_NAME..ANN_NAME + name.len()].copy_from_slice(name.as_bytes());
        h[ANN_UID..ANN_UID + 4].fill(0);
        put(&mut h, ANN_COLOUR, &colour, "text colour")?;
        if matches!(self.backend, Backend::Opj(_)) {
            let n = u16::try_from(b2.len())
                .map_err(|_| refuse("an .opj text holds at most 65 534 bytes"))?;
            put(&mut h, OPJ_TEXT_SIZE, &n.to_le_bytes(), "text size")?;
        }
        put(&mut b1, B1_ROTATION, &0i16.to_le_bytes(), "text rotation")?;
        b1[B1_SIZE] = raw as u8;
        if !legend {
            b1[B1_FILL..B1_FILL + 4].copy_from_slice(&[0xFC, 0xFF, 0xFF, 0xFF]);
            b1[B1_OUTLINE_WIDTH..B1_OUTLINE_WIDTH + 2].fill(0);
        }
        let shown = TextLabel {
            text: label.text.clone(),
            x,
            y,
            size,
            rotation: 0.0,
            color: label.color,
            frame: text_frame(&b1),
            sample_length: 0.0,
            sample_width: 0.0,
        };
        b2.shrink_to_fit();
        self.graph
            .st
            .ann_new
            .entry((wi, layer))
            .or_default()
            .push(NewAnn {
                header: h,
                block1: b1,
                block2: b2,
            });
        let l = self.layer_mut(graph, layer);
        if legend {
            l.legend = Some(shown);
        } else {
            l.texts.push(shown);
        }
        self.mark_graph(graph);
        Ok(())
    }

    // -- delete --------------------------------------------------------------------------------

    /// Deletes free text `index` of a layer.
    pub fn delete_text(&mut self, graph: WindowId, layer: usize, index: usize) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let count = l.texts.len();
        if index >= count {
            return Err(refuse(format!("the layer has no text {}", index + 1)));
        }
        let slots = self.graph.slots(wi, layer);
        if slots.texts.len() != count {
            return Err(refuse(format!(
                "the layer stores {} texts and shows {count} (point labels or emptied texts); which one is meant cannot be told",
                slots.texts.len()
            )));
        }
        self.delete_annotation(graph, wi, layer, slots.texts[index])?;
        self.layer_mut(graph, layer).texts.remove(index);
        Ok(())
    }

    /// Deletes the legend of a layer.
    pub fn delete_legend(&mut self, graph: WindowId, layer: usize) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        if l.legend.is_none() {
            return Err(refuse("the layer has no legend"));
        }
        let k = self
            .graph
            .slots(wi, layer)
            .legend
            .ok_or_else(|| refuse("the legend object was not found in the file"))?;
        self.delete_annotation(graph, wi, layer, k)?;
        self.layer_mut(graph, layer).legend = None;
        Ok(())
    }

    fn delete_annotation(
        &mut self,
        graph: WindowId,
        wi: usize,
        layer: usize,
        k: usize,
    ) -> Result<()> {
        self.no_groups(wi, layer)?;
        let stored = self.graph.text_of(
            self.graph
                .payload(GRec::AnnText(wi, layer, k))
                .ok_or_else(|| refuse("the object has no text record"))?,
        );
        if stored.contains("$(") {
            return Err(refuse(
                "the text shows a value of a data point or object ($( ... )); deleting it would leave that link behind",
            ));
        }
        self.graph.st.ann_del.insert((wi, layer, k));
        self.graph.patches.retain(|loc, _| {
            !matches!(loc,
                GRec::AnnHeader(w, l, kk) | GRec::AnnText(w, l, kk) | GRec::AnnBlock1(w, l, kk)
                if (*w, *l, *kk) == (wi, layer, k))
        });
        self.mark_graph(graph);
        Ok(())
    }

    // -- move and resize -----------------------------------------------------------------------

    /// Moves free text `index` so that its top-left corner lies at the fractions `x`, `y` of the
    /// layer frame.
    pub fn set_text_position(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: usize,
        x: f64,
        y: f64,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, Some(index))?;
        let (nx, ny) = self.place_annotation(graph, wi, layer, k, x, y)?;
        let t = &mut self.layer_mut(graph, layer).texts[index];
        (t.x, t.y) = (nx, ny);
        Ok(())
    }

    /// Moves the legend of a layer.
    pub fn set_legend_position(
        &mut self,
        graph: WindowId,
        layer: usize,
        x: f64,
        y: f64,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, None)?;
        let (nx, ny) = self.place_annotation(graph, wi, layer, k, x, y)?;
        if let Some(t) = &mut self.layer_mut(graph, layer).legend {
            (t.x, t.y) = (nx, ny);
        }
        Ok(())
    }

    /// Sets the font size of free text `index` in points (0 is the default size).
    pub fn set_text_size(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: usize,
        size: f64,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, Some(index))?;
        let s = self.size_annotation(graph, wi, layer, k, size)?;
        self.layer_mut(graph, layer).texts[index].size = s;
        Ok(())
    }

    /// Sets the font size of the legend in points (0 is the default size).
    pub fn set_legend_size(&mut self, graph: WindowId, layer: usize, size: f64) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, None)?;
        let s = self.size_annotation(graph, wi, layer, k, size)?;
        if let Some(t) = &mut self.layer_mut(graph, layer).legend {
            t.size = s;
        }
        Ok(())
    }

    /// The window and annotation place of a free text (`Some(index)`) or the legend (`None`).
    fn text_place(
        &self,
        graph: WindowId,
        layer: usize,
        index: Option<usize>,
    ) -> Result<(usize, usize)> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let slots = self.graph.slots(wi, layer);
        let k = match index {
            Some(i) => {
                if i >= l.texts.len() {
                    return Err(refuse(format!("the layer has no text {}", i + 1)));
                }
                if slots.texts.len() != l.texts.len() {
                    return Err(refuse(format!(
                        "the layer stores {} texts and shows {} (point labels or emptied texts); which one is meant cannot be told",
                        slots.texts.len(),
                        l.texts.len()
                    )));
                }
                slots.texts[i]
            }
            None => {
                if l.legend.is_none() {
                    return Err(refuse("the layer has no legend"));
                }
                slots
                    .legend
                    .ok_or_else(|| refuse("the legend object was not found in the file"))?
            }
        };
        Ok((wi, k))
    }

    fn place_annotation(
        &mut self,
        graph: WindowId,
        wi: usize,
        layer: usize,
        k: usize,
        x: f64,
        y: f64,
    ) -> Result<(f64, f64)> {
        if !x.is_finite() || !y.is_finite() {
            return Err(refuse("a position must be finite numbers"));
        }
        let (shown_x, shown_y, rotation) = {
            let l = self.graph_layer(graph, layer)?.1;
            // The label this place belongs to, by its slot.
            let slots = self.graph.slots(wi, layer);
            let t = if slots.legend == Some(k) {
                l.legend.as_ref()
            } else {
                slots
                    .texts
                    .iter()
                    .position(|&s| s == k)
                    .and_then(|i| l.texts.get(i))
            }
            .ok_or_else(|| refuse("the object is not one the model shows"))?;
            (t.x, t.y, t.rotation)
        };
        if rotation != 0.0 {
            return Err(refuse(
                "a rotated text is anchored at another corner; moving it is not written",
            ));
        }
        let loc = GRec::AnnHeader(wi, layer, k);
        self.check_frame(loc)?;
        let mut all = Vec::new();
        flat(
            &self.graph.windows[wi].layers[layer].annotations,
            false,
            &mut all,
        );
        if all.get(k).is_some_and(|(_, inner)| *inner) {
            return Err(refuse(
                "the object is a member of a group of objects; moving it is not written",
            ));
        }
        let mut h = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the object has no header"))?
            .to_vec();
        if h.len() < ANN_FRAC + 16 {
            return Err(refuse("the object's header is too short for its position"));
        }
        let [fl, ft, fr, fb] = self.frame_units(wi, layer)?;
        let r = |i: usize| i16_at(&h, ANN_RECT + 2 * i).map(f64::from);
        let (Some(l0), Some(t0), Some(r0), Some(b0)) = (r(0), r(1), r(2), r(3)) else {
            return Err(refuse("the object's header is too short for its rectangle"));
        };
        // The two fractions beside the rectangle are Origin's own copy of the place. They agree
        // with the rectangle in 46 % of the corpus's texts; the others differ by a constant
        // that is mostly a whole number of page units (`docs/format/graph-objects.md`, "Stored
        // position fractions"), stale from an earlier layout of the text box. Which of the two
        // Origin takes is not known, so both move by the same step: the rectangle, which the
        // reader shows, lands where asked, and the copy keeps its own offset from it.
        let (sx, sy) = match (f64_at(&h, ANN_FRAC), f64_at(&h, ANN_FRAC + 8)) {
            (Some(a), Some(b)) if a.is_finite() && b.is_finite() => (a, b),
            _ => {
                return Err(refuse(
                    "the object's stored position fractions are not numbers; moving it is not written",
                ));
            }
        };
        let left = (fl + x * (fr - fl)).round();
        let top = (ft + y * (fb - ft)).round();
        let (w, hh) = (r0 - l0, b0 - t0);
        for v in [left, top, left + w, top + hh] {
            if !(-32000.0..=32000.0).contains(&v) {
                return Err(refuse("the place is off the page's range"));
            }
        }
        for (i, v) in [left, top, left + w, top + hh].iter().enumerate() {
            put(
                &mut h,
                ANN_RECT + 2 * i,
                &(*v as i16).to_le_bytes(),
                "rectangle",
            )?;
        }
        let (nx, ny) = ((left - fl) / (fr - fl), (top - ft) / (fb - ft));
        put(
            &mut h,
            ANN_FRAC,
            &(sx + (nx - shown_x)).to_le_bytes(),
            "position",
        )?;
        put(
            &mut h,
            ANN_FRAC + 8,
            &(sy + (ny - shown_y)).to_le_bytes(),
            "position",
        )?;
        self.patch(graph, loc, h);
        Ok((nx, ny))
    }

    fn size_annotation(
        &mut self,
        graph: WindowId,
        wi: usize,
        layer: usize,
        k: usize,
        size: f64,
    ) -> Result<f64> {
        if !size.is_finite() || size < 0.0 {
            return Err(refuse("a font size must be a positive number of points"));
        }
        let on_page = self
            .graph
            .payload(GRec::AnnHeader(wi, layer, k))
            .and_then(|h| h.get(ANN_ATTACH))
            .is_some_and(|b| b & 0x0F == 1);
        let f = self.text_factor(wi, layer, on_page);
        let raw = (size / f).round();
        if !(0.0..=255.0).contains(&raw) {
            return Err(refuse(format!(
                "a font size is stored in one byte; {size} pt is out of its range"
            )));
        }
        let loc = GRec::AnnBlock1(wi, layer, k);
        self.check_frame(loc)?;
        let mut b1 = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the object has no block 1"))?
            .to_vec();
        put(&mut b1, B1_SIZE, &[raw as u8], "font size")?;
        self.patch(graph, loc, b1);
        Ok(raw * f)
    }

    // -- plots: delete -------------------------------------------------------------------------

    /// Deletes a plot: its curve record goes, the dataset stays. The legend lines that name it
    /// go with it and the plot numbers after it move up, in every legend and text of the graph
    /// that names plots by number.
    pub fn delete_plot(&mut self, graph: WindowId, layer: usize, plot: usize) -> Result<()> {
        let (wi, ci, _, _, _) = self.plot_curve(graph, layer, plot)?;
        self.no_groups(wi, layer)?;
        let g = match self.after.root.window(graph) {
            Some(Window::Graph(g)) => g.clone(),
            _ => return Err(refuse("not a graph")),
        };
        let l = &g.layers[layer];
        let p = &l.plots[plot];
        if l.plots.len() < 2 {
            return Err(refuse(
                "the layer's only plot; a layer without plots is not written",
            ));
        }
        if p.y_error.is_some() || p.x_error.is_some() || p.function.is_some() {
            return Err(refuse(
                "the plot has error bars or is a function; their records follow it by place, not written yet",
            ));
        }
        if l.color_scale.is_some() {
            return Err(refuse(
                "the layer has a colour scale, which names its plot by number; not written yet",
            ));
        }
        let styled_points = self.graph.windows[wi].layers[layer]
            .annotations
            .iter()
            .any(|a| a.header.payload.get(ANN_KIND) == Some(&0x47));
        if styled_points {
            return Err(refuse(
                "the layer styles single points, which name their curve by number; not written yet",
            ));
        }
        // The text each legend and text will hold: the lines of the deleted plot gone, the
        // numbers after it down by one.
        let mut rewrites = Vec::new();
        for (li, lay) in g.layers.iter().enumerate() {
            for (o, k, stored) in self.plot_naming_texts(wi, li, lay)? {
                let new = without_curve(&stored, li, layer, ci + 1);
                if new != stored {
                    if new.trim().is_empty() {
                        return Err(refuse(
                            "every line of a legend names the deleted plot; deleting the legend with it is not written",
                        ));
                    }
                    rewrites.push((li, o, k, stored, new));
                }
            }
        }
        let auto = if plot == 0 {
            Some(self.auto_axis_colours(graph, wi, layer)?)
        } else {
            None
        };
        for (li, _, k, stored, new) in &rewrites {
            self.write_text(graph, wi, *li, *k, stored, new, false)?;
        }
        self.graph.st.cur_del.insert((wi, layer, ci));
        self.graph.patches.remove(&GRec::Curve(wi, layer, ci));
        self.layer_mut(graph, layer).plots.remove(plot);
        let maps = self.model_maps(wi, graph)?;
        for (li, o, _, _, new) in rewrites {
            let (text, _) = renumber_legend(&new, li, &maps);
            self.set_model_text(graph, li, o, text);
        }
        if let Some(auto) = auto {
            let l = self.layer_mut(graph, layer);
            let first = l.plots[0].style.color;
            for (a, (line, label, title)) in [&mut l.x, &mut l.y].into_iter().zip(auto) {
                if line {
                    a.color = first;
                }
                if label {
                    a.label_color = a.color;
                }
                if title {
                    a.title_color = a.color;
                }
            }
        }
        self.mark_graph(graph);
        Ok(())
    }

    // -- records written -----------------------------------------------------------------------

    /// The `.opj` record lists with the objects added and deleted.
    pub(super) fn structure_into_opj(&self, rf: &mut RecordFile) -> Result<()> {
        let st = &self.graph.st;
        for (&(w, l), news) in &st.ann_new {
            let orig = self.graph.ann_orig(w, l);
            for (j, n) in news.iter().enumerate() {
                let k = orig + j;
                if st.ann_del.contains(&(w, l, k)) {
                    continue;
                }
                let pick =
                    |loc: GRec, own: &Vec<u8>| self.graph.patches.get(&loc).unwrap_or(own).clone();
                rf.windows[w].layers[l].annotations.push(AnnotationRec {
                    header: Record::new(pick(GRec::AnnHeader(w, l, k), &n.header)),
                    block1: Record::new(pick(GRec::AnnBlock1(w, l, k), &n.block1)),
                    block2: Block2::Data(Record::new(pick(GRec::AnnText(w, l, k), &n.block2))),
                    block3: Record::new(Vec::new()),
                });
            }
        }
        for &(w, l, k) in st.ann_del.iter().rev() {
            if k < self.graph.ann_orig(w, l) {
                rf.windows[w].layers[l].annotations.remove(k);
            }
        }
        for (&(w, l), news) in &st.cur_new {
            let orig = self.graph.curve_orig(w, l);
            for (j, n) in news.iter().enumerate() {
                let c = orig + j;
                if st.cur_del.contains(&(w, l, c)) {
                    continue;
                }
                let h = self
                    .graph
                    .patches
                    .get(&GRec::Curve(w, l, c))
                    .unwrap_or(&n.header)
                    .clone();
                rf.windows[w].layers[l].curves.push(CurveRec {
                    header: Record::new(h),
                    data: Record::new(n.data.clone()),
                });
            }
        }
        for &(w, l, c) in st.cur_del.iter().rev() {
            if c < self.graph.curve_orig(w, l) {
                rf.windows[w].layers[l].curves.remove(c);
            }
        }
        Ok(())
    }

    /// The `.opju` changes for the objects added and deleted.
    pub(super) fn structure_into_opju(&self, t: &Tree, ch: &mut Changes) -> Result<()> {
        let st = &self.graph.st;
        let gone = || refuse("an edited graph record is gone");
        let layers: BTreeSet<(usize, usize)> = st
            .ann_new
            .keys()
            .copied()
            .chain(st.cur_new.keys().copied())
            .chain(st.ann_del.iter().map(|&(w, l, _)| (w, l)))
            .chain(st.cur_del.iter().map(|&(w, l, _)| (w, l)))
            .collect();
        for (w, l) in layers {
            let layer = t
                .windows
                .get(w)
                .and_then(|x| x.layers.get(l))
                .ok_or_else(gone)?;
            for &(_, _, k) in st.ann_del.range((w, l, 0)..=(w, l, usize::MAX)) {
                if k >= layer.annotations.len() {
                    continue;
                }
                let a = &layer.annotations[k];
                let end = a.extras.last().map_or(a.block3.end, |e| e.end);
                ch.cut(a.header.offset, end);
            }
            if let Some(news) = st.ann_new.get(&(w, l)) {
                let last = layer.annotations.last().ok_or_else(|| {
                    refuse("the layer holds no object to place a new one after; not written")
                })?;
                let at = last.extras.last().map_or(last.block3.end, |e| e.end);
                let orig = self.graph.ann_orig(w, l);
                for (j, n) in news.iter().enumerate() {
                    let k = orig + j;
                    if st.ann_del.contains(&(w, l, k)) {
                        continue;
                    }
                    let pick = |loc: GRec, own: &Vec<u8>| {
                        self.graph.patches.get(&loc).unwrap_or(own).clone()
                    };
                    ch.insert(
                        at,
                        vec![
                            Item::Token(pick(GRec::AnnHeader(w, l, k), &n.header)),
                            Item::Raw(Vec::new()),
                            Item::Token(pick(GRec::AnnBlock1(w, l, k), &n.block1)),
                            Item::Raw(pick(GRec::AnnText(w, l, k), &n.block2)),
                            Item::Raw(Vec::new()),
                            Item::Raw(Vec::new()),
                            Item::Raw(Vec::new()),
                        ],
                    );
                }
            }
            for &(_, _, c) in st.cur_del.range((w, l, 0)..=(w, l, usize::MAX)) {
                if c >= layer.curves.len() {
                    continue;
                }
                let cu = &layer.curves[c];
                ch.cut(cu.header.offset, cu.extra.end);
            }
            if let Some(news) = st.cur_new.get(&(w, l)) {
                let at =
                    layer.curves.last().map(|c| c.extra.end).ok_or_else(|| {
                        refuse("the layer holds no plot to place a new one after")
                    })?;
                let orig = self.graph.curve_orig(w, l);
                for (j, n) in news.iter().enumerate() {
                    let c = orig + j;
                    if st.cur_del.contains(&(w, l, c)) {
                        continue;
                    }
                    let h = self
                        .graph
                        .patches
                        .get(&GRec::Curve(w, l, c))
                        .unwrap_or(&n.header)
                        .clone();
                    ch.insert(
                        at,
                        vec![
                            Item::Token(h),
                            Item::Raw(n.storage.clone()),
                            Item::Raw(n.data.clone()),
                            Item::Raw(n.extra.clone()),
                        ],
                    );
                }
            }
        }
        Ok(())
    }
}
