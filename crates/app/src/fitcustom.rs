//! The custom fit model in the fit card: the formula field with its error under it, the start
//! value of each parameter before there is a fit, and what a click on the Custom chip, a Return
//! in the field or a typed start value does.
//!
//! The rules (which names are parameters, what is wrong with a formula, the start values of a
//! new model) are pure and tested here and in `customfit.rs`; the fit itself and what it
//! leaves in the project are `fitting.rs`, the same as for a built-in model. A fit of a typed
//! model is a record like any other, so its result display, its warnings and its undo are the
//! card's own.

use crate::customfit::CustomModel;
use crate::fitmodel::{ModelKind, Unit};
use crate::fitting::{FitRecord, Spec, Target};
use crate::fitview::{UiTarget, param_label};
use crate::formula::Diag;
use crate::layout::{self, FitCard, NOTE_LINE};
use crate::numfmt;
use crate::paint::{Painter, mono, sans};
use crate::platform::Modifiers;
use crate::textedit::{Outcome as KeyOutcome, TextEdit};
use crate::view::Viewer;
use exodus_scene::{Color, HAlign, Point, Rect};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

/// Shown under an empty field, and as its placeholder.
pub const EXAMPLE: &str = "y = y0 + A*exp(-x/t)";
const HINT: &str =
    "Write y in x, for example y = y0 + A*exp(-x/t). Every other name is a parameter.";

/// The typed model of the next fit: its text, and the start values typed for its parameters
/// by name (so a start survives a change of the formula that keeps the name).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomDraft {
    pub text: String,
    pub starts: BTreeMap<String, f64>,
    /// The plot whose card shows the typed model before it is fitted (Custom chip clicked).
    pub open: Option<Target>,
}

/// The formula field being typed into.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaEdit {
    pub target: Target,
    pub edit: TextEdit,
}

/// What stands under the formula field.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// Nothing typed yet.
    Hint,
    /// The formula is wrong here.
    Error(Diag),
    /// The formula compiles: its parameters are the rows below.
    Fine,
}

impl Note {
    /// The sentence under the field and whether it warns; `None` when the formula is fine.
    pub fn line(&self) -> Option<(&str, bool)> {
        match self {
            Note::Hint => Some((HINT, false)),
            Note::Error(d) => Some((d.message.as_str(), true)),
            Note::Fine => None,
        }
    }
}

/// What `text` is as a model: the hint when empty, the error with its span, or fine.
pub fn note_of(text: &str) -> Note {
    if text.trim().is_empty() {
        return Note::Hint;
    }
    match CustomModel::new(text) {
        Ok(_) => Note::Fine,
        Err(d) => Note::Error(d),
    }
}

/// The start values of a new fit of a model with `params`: the typed ones by name, 1 for the
/// rest (Origin's default); `None` when nothing was typed, so the model's own rule applies.
pub fn starts_for(params: &[String], typed: &BTreeMap<String, f64>) -> Option<Vec<f64>> {
    params.iter().any(|p| typed.contains_key(p)).then(|| {
        params
            .iter()
            .map(|p| typed.get(p).copied().unwrap_or(1.0))
            .collect()
    })
}

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

impl Viewer {
    // -- what the card shows -----------------------------------------------------------------

    /// The typed model is being set up for this plot: the Custom chip was clicked and no fit of
    /// it has run yet. The old fit of another model, if any, stays until the new one runs.
    pub fn pending_custom(&self, target: &Target) -> bool {
        self.fit_custom.open.as_ref() == Some(target)
    }

    /// The fit the card shows: the plot's, unless a typed model is waiting to be fitted.
    pub fn shown_record(&self, t: &UiTarget) -> Option<&FitRecord> {
        if self.pending_custom(&t.target) {
            None
        } else {
            self.record_for(t)
        }
    }

    /// The card is about a typed model.
    pub fn custom_shown(&self, t: &UiTarget) -> bool {
        self.pending_custom(&t.target)
            || self
                .record_for(t)
                .is_some_and(|r| matches!(r.spec.model, ModelKind::Custom(_)))
    }

    /// The model the card shows: the fit's, or the draft's.
    pub fn model_of(&self, rec: Option<&FitRecord>) -> ModelKind {
        rec.map_or_else(|| self.fit_draft.model.clone(), |r| r.spec.model.clone())
    }

    /// The text of the formula field: what is typed, else the fit's, else the draft's.
    pub fn formula_text(&self, target: &Target) -> String {
        if let Some(e) = self.formula_edit.as_ref().filter(|e| e.target == *target) {
            return e.edit.text.clone();
        }
        if !self.pending_custom(target)
            && let Some(i) = self.fits.find(target)
            && let ModelKind::Custom(c) = &self.fits.records[i].spec.model
        {
            return c.text().to_string();
        }
        self.fit_custom.text.clone()
    }

    /// The parameters of the card's typed model, in order.
    pub fn custom_params(&self, t: &UiTarget) -> Vec<String> {
        if let Some(rec) = self.shown_record(t)
            && let ModelKind::Custom(c) = &rec.spec.model
        {
            return c.params().to_vec();
        }
        CustomModel::new(&self.formula_text(&t.target))
            .map(|m| m.params().to_vec())
            .unwrap_or_default()
    }

    pub fn formula_note(&self, t: &UiTarget) -> Note {
        note_of(&self.formula_text(&t.target))
    }

    /// Lines under the formula field at width `w`.
    pub fn formula_note_lines(&self, t: &UiTarget, w: f64) -> usize {
        self.formula_note(t)
            .line()
            .map_or(0, |(s, _)| self.note_lines(s, w).len())
    }

    /// The start value shown for parameter `k` before there is a result.
    pub fn draft_start(&self, t: &UiTarget, k: usize) -> Option<f64> {
        let name = self.custom_params(t).get(k)?.clone();
        Some(self.fit_custom.starts.get(&name).copied().unwrap_or(1.0))
    }

    /// Stores a start value typed for a model that is not fitted yet. False when the card is
    /// not showing such a model (the value belongs to a fit then).
    pub fn set_draft_start(&mut self, target: &Target, k: usize, v: f64) -> bool {
        if !self.pending_custom(target) {
            return false;
        }
        let Some(t) = self.fit_target().filter(|t| t.target == *target) else {
            return false;
        };
        let Some(name) = self.custom_params(&t).get(k).cloned() else {
            return false;
        };
        self.fit_custom.starts.insert(name, v);
        true
    }

    /// A new fit of the typed model: its start values from the draft.
    pub fn custom_spec(&self, t: &UiTarget) -> Result<Spec, String> {
        let text = self.formula_text(&t.target);
        if text.trim().is_empty() {
            return Err(format!("Write the formula first, for example {EXAMPLE}"));
        }
        let m = CustomModel::new(&text).map_err(|d| d.message)?;
        let starts = starts_for(m.params(), &self.fit_custom.starts);
        let mut spec = Spec::new(
            ModelKind::Custom(Arc::new(m)),
            self.fit_draft.weights,
            t.rows.clone(),
        );
        spec.starts = starts;
        Ok(spec)
    }

    // -- clicks and keys ---------------------------------------------------------------------

    /// The Custom chip: the card shows the typed model; the field takes the formula at once
    /// when there is none yet.
    pub fn open_custom(&mut self, t: &UiTarget, rec: Option<&FitRecord>) {
        if rec.is_some_and(|r| matches!(r.spec.model, ModelKind::Custom(_))) {
            return;
        }
        self.fit_custom.open = Some(t.target.clone());
        self.fit_refusal = None;
        self.param_edit = None;
        if self.fit_custom.text.trim().is_empty() {
            self.begin_formula_edit(t);
        }
    }

    pub fn begin_formula_edit(&mut self, t: &UiTarget) {
        self.param_edit = None;
        let text = self.formula_text(&t.target);
        self.formula_edit = Some(FormulaEdit {
            target: t.target.clone(),
            edit: TextEdit::new(&text),
        });
    }

    /// The box of the open formula field, on screen.
    pub fn formula_field(&self) -> Option<Rect> {
        let e = self.formula_edit.as_ref()?;
        let ins = self.detail_inspector()?;
        let (t, card) = self.fit_card_rects(ins)?;
        if t.target != e.target {
            return None;
        }
        card.formula
    }

    pub fn place_formula_caret(&mut self, p: Point) {
        let Some(b) = self.formula_field() else {
            return;
        };
        let Some(e) = self.formula_edit.as_ref() else {
            return;
        };
        let x = p.x - (b.x + 9.0) + self.edit_scroll(&e.edit, b.width - 18.0);
        let ui = self.ui;
        if let Some(e) = self.formula_edit.as_mut() {
            e.edit.place(x, &|s: &str| {
                exodus_scene::TextMetrics::width(
                    &ui,
                    &crate::paint::sans(s, 13.0, false, Color::BLACK),
                )
            });
        }
    }

    /// Applies the typed formula. A formula that does not compile is not applied (false; the
    /// field stays as it is and the error is under it). A new formula for a fitted typed model
    /// fits again, one undoable step; for a model not fitted yet it is kept for the Fit button.
    pub fn commit_formula(&mut self) -> bool {
        let Some(fe) = self.formula_edit.clone() else {
            return true;
        };
        let text = fe.edit.text.trim().to_string();
        let model = if text.is_empty() {
            None
        } else {
            match CustomModel::new(&text) {
                Ok(m) => Some(m),
                Err(_) => {
                    self.fit_custom.text = text;
                    return false;
                }
            }
        };
        self.formula_edit = None;
        self.fit_custom.text = text.clone();
        let Some(m) = model else {
            return true;
        };
        let Some(t) = self.fit_target().filter(|t| t.target == fe.target) else {
            return true;
        };
        match self.shown_record(&t).cloned() {
            Some(rec) => {
                if let ModelKind::Custom(c) = &rec.spec.model
                    && c.text() == text
                {
                    return true;
                }
                let mut spec = Spec::new(
                    ModelKind::Custom(Arc::new(m.clone())),
                    rec.spec.weights,
                    rec.spec.rows.clone(),
                );
                spec.starts = starts_for(m.params(), &self.fit_custom.starts);
                self.run_fit(t.target, spec, "Fit custom model".to_string());
            }
            None => self.fit_custom.open = Some(fe.target),
        }
        true
    }

    /// Click-away from the formula field: applied when it is fine, else the field closes with
    /// the reason in the card.
    pub fn commit_or_drop_formula(&mut self) {
        if self.commit_formula() {
            return;
        }
        let why = self
            .formula_edit
            .as_ref()
            .map(|e| note_of(&e.edit.text))
            .and_then(|n| n.line().map(|(s, _)| s.to_string()))
            .unwrap_or_default();
        self.formula_edit = None;
        self.fit_refusal = Some(format!("The formula was not applied. {why}"));
    }

    /// A key while the formula field is open. Returns false when the field does not take it.
    pub fn formula_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let Some(e) = self.formula_edit.as_mut() else {
            return false;
        };
        if mods.cmd && key == crate::view::KEY_Z {
            e.edit.revert();
            return true;
        }
        match e.edit.key(text, key, mods.shift, mods.cmd) {
            KeyOutcome::Edited => {
                self.fit_refusal = None;
                true
            }
            KeyOutcome::Ignored => false,
            KeyOutcome::Commit | KeyOutcome::Next { .. } => {
                // Return with a formula that does not compile keeps the field open: the error
                // is under it.
                self.commit_formula();
                true
            }
            KeyOutcome::Cancel => {
                self.formula_edit = None;
                self.fit_refusal = None;
                true
            }
        }
    }

    // -- drawing -----------------------------------------------------------------------------

    /// The formula field, its label and what is under it.
    pub fn draw_formula(&self, p: &mut Painter<'_>, t: &UiTarget, card: &FitCard) {
        let Some(f) = card.formula else {
            return;
        };
        let th = p.th;
        p.text(
            f.x,
            f.y - 10.0,
            "Formula",
            11.0,
            false,
            th.muted,
            HAlign::Left,
        );
        let editing = self.formula_edit.as_ref().filter(|e| e.target == t.target);
        let text = self.formula_text(&t.target);
        let note = note_of(&text);
        let bad = matches!(note, Note::Error(_));
        let mut shift = 0.0;
        if let Some(e) = editing {
            self.edit_box(p, f, &e.edit, bad);
            shift = self.edit_scroll(&e.edit, f.width - 18.0);
        } else {
            p.round(f, 6.0, Some(th.field), Some(th.line));
            let (shown, col) = if text.is_empty() {
                (EXAMPLE, th.muted)
            } else {
                (text.as_str(), th.text)
            };
            let run = p.fit_run(sans(shown, 13.0, false, col), f.width - 18.0);
            p.runs(f.x + 9.0, f.y + f.height / 2.0, vec![run], HAlign::Left);
        }
        if let Note::Error(d) = &note
            && let Some(range) = d.chars(&text)
            && (editing.is_some() || p.text_width(&text, 13.0, false) <= f.width - 18.0)
        {
            underline(p, f, &text, range, shift, th.warn);
        }
        if let (Some(nr), Some((line, warn))) = (card.formula_note, note.line()) {
            let col = if warn { th.warn } else { th.muted };
            for (i, l) in self.note_lines(line, f.width).iter().enumerate() {
                p.text(
                    nr.x,
                    nr.y + 8.0 + i as f64 * NOTE_LINE,
                    l,
                    11.0,
                    false,
                    col,
                    HAlign::Left,
                );
            }
        }
    }

    /// The parameter rows of a typed model that has no result: name, start value (click to
    /// type another), and what it is.
    pub fn draw_start_rows(&self, p: &mut Painter<'_>, t: &UiTarget, card: &FitCard) {
        let th = p.th;
        let names = self.custom_params(t);
        let rec = self.shown_record(t);
        let editing = self
            .param_edit
            .as_ref()
            .filter(|e| e.target == t.target)
            .and_then(|e| match e.field {
                crate::fitview::Typed::Start(k) => Some(k),
                _ => None,
            });
        for (k, row) in card.params.iter().enumerate() {
            let Some(name) = names.get(k) else { break };
            let cy = row.row.y + row.row.height / 2.0;
            let label = p.fit_run(
                mono(&param_label(name, Unit::Typed, rec), 12.0, th.muted),
                54.0,
            );
            p.runs(row.row.x, cy, vec![label], HAlign::Left);
            if editing == Some(k) {
                continue;
            }
            let v = rec
                .and_then(Viewer::current_values)
                .and_then(|v| v.get(k).copied())
                .or_else(|| self.draft_start(t, k))
                .unwrap_or(1.0);
            let vr = row.value.x + row.value.width;
            p.runs(
                vr,
                cy,
                vec![mono(&numfmt::value(v), 12.0, th.text)],
                HAlign::Right,
            );
            p.runs(
                vr + layout::ERR_W - 6.0,
                cy,
                vec![mono("start", 12.0, th.muted)],
                HAlign::Right,
            );
        }
        if let Some(e) = self.param_edit.as_ref().filter(|e| e.target == t.target)
            && matches!(e.field, crate::fitview::Typed::Start(_))
            && let Some(b) = self.param_field()
        {
            self.edit_box(p, b, &e.edit, self.fit_refusal.is_some());
        }
    }
}

/// A line under characters `range` of `text`, drawn in field `b` whose text is scrolled by
/// `shift`.
pub(crate) fn underline(
    p: &mut Painter<'_>,
    b: Rect,
    text: &str,
    range: Range<usize>,
    shift: f64,
    c: Color,
) {
    let x0 = b.x + 9.0 - shift;
    let cy = b.y + b.height / 2.0;
    let before = |n: usize| {
        let s: String = text.chars().take(n).collect();
        p.text_width(&s, 13.0, false)
    };
    let (xa, xz) = (x0 + before(range.start), x0 + before(range.end));
    p.clip(crate::paint::inset(b, 2.0));
    p.fill(r(xa, cy + 8.0, (xz - xa).max(3.0), 2.0), c);
    p.unclip();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_under_the_field_follows_the_text() {
        assert_eq!(note_of("  "), Note::Hint);
        assert_eq!(note_of("y = y0 + A*exp(-x/t)"), Note::Fine);
        let Note::Error(d) = note_of("y = a*x + ") else {
            panic!("not an error");
        };
        assert!(!d.message.is_empty());
        assert!(d.chars("y = a*x + ").is_some());
        assert!(Note::Fine.line().is_none());
        assert_eq!(Note::Hint.line().map(|l| l.1), Some(false));
        let Note::Error(d) = note_of("y = a*x + b + zz(x)") else {
            panic!("not an error");
        };
        assert_eq!(Note::Error(d).line().map(|l| l.1), Some(true));
    }

    #[test]
    fn start_values_are_typed_by_name_and_default_to_one() {
        let params: Vec<String> = ["y0", "A", "t"].iter().map(|s| s.to_string()).collect();
        let mut typed = BTreeMap::new();
        assert_eq!(starts_for(&params, &typed), None);
        typed.insert("A".to_string(), 2.5);
        typed.insert("other".to_string(), 9.0);
        assert_eq!(starts_for(&params, &typed), Some(vec![1.0, 2.5, 1.0]));
        // A renamed parameter loses its start, the others keep theirs.
        let renamed: Vec<String> = ["y0", "B", "t"].iter().map(|s| s.to_string()).collect();
        assert_eq!(starts_for(&renamed, &typed), None);
    }
}
