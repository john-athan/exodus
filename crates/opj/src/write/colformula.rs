//! Writing column formulas (`docs/format/column-formula.md`): an object that exists gets the
//! new text; a column without one gets a copy of a formula object of this file, renamed.

use super::*;
use crate::colformula::{MAX_TEXT, NAME, NAME_LEN, TEXT_LEN, find, object_name, text_record};
use crate::opju_tree::{AnnotationNode, Frame, Rec};
use crate::records::{AnnotationRec, Block2};
use exodus_model::SetFormula;

/// The shortest text block Origin writes.
const MIN_BLOCK: usize = 20;

/// What becomes of the formula object of `(window, layer, column)`: a new text block, or
/// (`None`) no object.
pub(super) type Formulas = BTreeMap<(usize, usize, String), Option<Vec<u8>>>;

impl ProjectEdit {
    /// Sets the column's formula (`None`: the column has none). The values are not computed
    /// here: write them with [`ProjectEdit::set_values`].
    pub fn set_column_formula(
        &mut self,
        c: &ColumnRef,
        formula: Option<&SetFormula>,
    ) -> Result<()> {
        self.check_text_allowed("a column formula")?;
        let c = &self.with_id(c)?;
        let i = self.placed(c)?;
        let (win, layer) = (self.cols[i].win, self.cols[i].layer);
        if self.news.has_layer(win, layer) {
            return Err(refuse(
                "a formula in a workbook or sheet made here is not written yet",
            ));
        }
        let cp = self.graph.cp;
        let objects = &self.graph.windows[win].layers[layer].annotations;
        let existing = find(objects, &c.column, cp).is_some();
        let text = formula.map(SetFormula::stored).unwrap_or_default();
        let parsed = SetFormula::parse(&text);
        let block = if parsed.is_none() && !existing {
            None
        } else {
            if !existing {
                if cp.encode(&c.column).is_none_or(|n| n.len() >= NAME_LEN) {
                    return Err(refuse(format!(
                        "the column name {:?} does not fit a formula's name field",
                        c.column
                    )));
                }
                if self.formula_template(win, layer).is_none() {
                    return Err(refuse(
                        "the file holds no column formula whose layout a new one could copy",
                    ));
                }
            }
            // Origin keeps a single space for a cleared formula.
            let text = if parsed.is_none() { " " } else { &text };
            if text.contains('\0') {
                return Err(refuse("a formula cannot hold a NUL character"));
            }
            let mut b = cp.encode(text).ok_or_else(|| {
                refuse("the formula holds characters this .opj file's code page cannot store")
            })?;
            if b.len() >= MAX_TEXT {
                return Err(refuse(format!("a formula is at most {MAX_TEXT} bytes")));
            }
            let old =
                find(objects, &c.column, cp).map_or(0, |(k, _)| text_record(&objects[k]).len());
            let len = if b.len() < old {
                old
            } else {
                (b.len() + 1).max(MIN_BLOCK)
            };
            b.resize(len, 0);
            Some(b)
        };
        let key = (win, layer, c.column.clone());
        if block.is_none() && !existing {
            self.formulas.remove(&key);
        } else {
            self.formulas.insert(key, block);
        }
        self.edited_books.insert(c.book_id);
        column_mut(&mut self.after, c)?.formula = parsed.map(Box::new);
        Ok(())
    }

    /// Drops the formula object of a column name that goes away or is used again.
    pub(super) fn forget_formula(&mut self, win: usize, layer: usize, column: &str) {
        let Some(l) = self
            .graph
            .windows
            .get(win)
            .and_then(|w| w.layers.get(layer))
        else {
            return;
        };
        let key = (win, layer, column.to_string());
        if find(&l.annotations, column, self.graph.cp).is_some() {
            self.formulas.insert(key, None);
        } else {
            self.formulas.remove(&key);
        }
    }

    /// A formula object without a script to copy: of the same layer if it has one, else the
    /// first of the file. As `(window, layer, place)`.
    fn formula_template(&self, win: usize, layer: usize) -> Option<(usize, usize, usize)> {
        let cp = self.graph.cp;
        let plain = |a: &AnnotationRec| {
            let text = cp.decode_cstr(text_record(a));
            object_name(&a.header.payload, cp).is_some()
                && a.header.payload.len() >= NAME + NAME_LEN
                && SetFormula::parse(&text).is_some_and(|f| f.script.is_empty())
        };
        let in_layer = |w: usize, l: usize| {
            let objects = &self.graph.windows[w].layers[l].annotations;
            let k = objects.iter().enumerate().position(|(k, a)| {
                plain(a)
                    && match &self.backend {
                        Backend::Opj(_) => true,
                        Backend::Opju(o, _) => {
                            framed(&o.tree().windows[w].layers[l].annotations[k])
                        }
                    }
            })?;
            Some((w, l, k))
        };
        in_layer(win, layer).or_else(|| {
            (0..self.graph.windows.len())
                .find_map(|w| (0..self.graph.windows[w].layers.len()).find_map(|l| in_layer(w, l)))
        })
    }

    /// The template's header renamed to `column`, for a text block of `len` bytes.
    fn formula_header(&self, template: &[u8], column: &str, len: usize) -> Result<Vec<u8>> {
        let name = self
            .graph
            .cp
            .encode(column)
            .filter(|n| n.len() < NAME_LEN)
            .ok_or_else(|| refuse("the column name does not fit a formula's name field"))?;
        let mut h = template.to_vec();
        let field = h
            .get_mut(NAME..NAME + NAME_LEN)
            .ok_or_else(|| refuse("formula header too short"))?;
        field.fill(0);
        field[..name.len()].copy_from_slice(&name);
        put_u32(&mut h, TEXT_LEN, len as u32)?;
        Ok(h)
    }

    pub(super) fn formulas_into_opj(&self, rf: &mut RecordFile) -> Result<()> {
        let cp = self.graph.cp;
        for ((w, l, column), block) in &self.formulas {
            let template = self.formula_template(*w, *l);
            let objects = &mut rf.windows[*w].layers[*l].annotations;
            let at = find(objects, column, cp).map(|(k, _)| k);
            let mut a = match (at, block, template) {
                (Some(k), None, _) => {
                    objects.remove(k);
                    continue;
                }
                (None, None, _) => continue,
                (Some(k), Some(_), _) => objects[k].clone(),
                (None, Some(_), Some((tw, tl, tk))) => {
                    self.graph.windows[tw].layers[tl].annotations[tk].clone()
                }
                (None, Some(_), None) => return Err(refuse("no formula object to copy")),
            };
            let Some(block) = block else { continue };
            a.header.payload = self.formula_header(&a.header.payload, column, block.len())?;
            match &mut a.block2 {
                Block2::Data(b2) if a.block1.payload.is_empty() => b2.payload = block.clone(),
                _ => a.block1.payload = block.clone(),
            }
            match at {
                Some(k) => objects[k] = a,
                None => objects.push(a),
            }
        }
        Ok(())
    }

    pub(super) fn formulas_into_opju(&self, t: &Tree, ch: &mut Changes) -> Result<()> {
        let cp = self.graph.cp;
        let mut new: BTreeMap<usize, newwin::Group> = BTreeMap::new();
        for ((w, l, column), block) in &self.formulas {
            let layer = &t.windows[*w].layers[*l];
            let objects = &self.graph.windows[*w].layers[*l].annotations;
            let at = find(objects, column, cp).map(|(k, _)| k);
            match (at, block) {
                (Some(k), None) => {
                    let a = &layer.annotations[k];
                    let end = a.extras.last().map_or(a.block3.end, |e| e.end);
                    ch.cut(a.header.offset, end);
                }
                (Some(k), Some(block)) => {
                    let a = &layer.annotations[k];
                    if !framed(a) {
                        return Err(refuse("the formula is stored in a form not written"));
                    }
                    let h = self.formula_header(&a.header.payload, column, block.len())?;
                    ch.put(a.header.offset, a.header.end, Item::Token(h));
                    let r = text_node(a);
                    ch.put(r.offset, r.end, text_item(r, block));
                }
                (None, Some(block)) => {
                    let (tw, tl, tk) = self
                        .formula_template(*w, *l)
                        .ok_or_else(|| refuse("no formula object to copy"))?;
                    let a = &t.windows[tw].layers[tl].annotations[tk];
                    let at = layer.annotations.last().map_or(layer.extra.end, |a| {
                        a.extras.last().map_or(a.block3.end, |e| e.end)
                    });
                    let group = new.entry(at).or_default();
                    let text = text_node(a).offset;
                    for r in [&a.header, &a.storage, &a.block1, &a.block2, &a.block3]
                        .into_iter()
                        .chain(&a.extras)
                    {
                        let item = if r.offset == a.header.offset && r.end == a.header.end {
                            Some(Item::Token(self.formula_header(
                                &a.header.payload,
                                column,
                                block.len(),
                            )?))
                        } else if r.offset == text {
                            Some(text_item(r, block))
                        } else {
                            None
                        };
                        match item {
                            Some(item) => {
                                item.write(&mut group.bytes);
                                group
                                    .recs
                                    .push(("annotation record", item.payload().into_owned()));
                            }
                            None => {
                                group.bytes.extend_from_slice(&self.bytes[r.offset..r.end]);
                                group.recs.push(("annotation record", r.payload.clone()));
                            }
                        }
                    }
                }
                (None, None) => {}
            }
        }
        for (at, group) in new {
            ch.insert(at, vec![Item::Group(group)]);
        }
        Ok(())
    }
}

/// The `.opju` node of the record that holds the text ([`text_record`]).
fn text_node(a: &AnnotationNode) -> &Rec {
    if a.block1.payload.is_empty() {
        &a.block2
    } else {
        &a.block1
    }
}

/// Whether the object's records are framed as the writer makes them.
fn framed(a: &AnnotationNode) -> bool {
    matches!(a.header.frame, Frame::Token)
        && matches!(text_node(a).frame, Frame::Token | Frame::Classic)
}

fn text_item(r: &Rec, block: &[u8]) -> Item {
    match r.frame {
        Frame::Classic => Item::Classic(block.to_vec()),
        _ => Item::Token(block.to_vec()),
    }
}
