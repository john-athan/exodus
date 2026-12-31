//! Origin's own thumbnail of a graph, shown where Exodus cannot draw the graph faithfully
//! (`exodus_opj::fidelity`): 3D, pie, ternary and layout windows, and graphs whose plots
//! were all left out. A graph that is only partly drawable keeps Exodus's drawing; the
//! inspector's toggle puts Origin's picture beside it as a fidelity check. `docs/features.md`,
//! "Reading fidelity".

use crate::paint::{self, Painter, with_alpha};
use crate::split::PaneId;
use crate::view::{GraphView, PaneView, Viewer, next_serial};
use exodus_model::{Graph, Window, WindowId};
use exodus_opj::fidelity::{Fidelity, GraphPreview, decode_preview};
use exodus_scene::{HAlign, Item, Rect, Scene};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// The page width, in points, of a graph whose own size the file does not give.
const DEFAULT_PAGE_WIDTH: f64 = 576.0;
/// The picture is enlarged by a whole factor with no smoothing (sharp pixels) up to this width
/// in pixels; the platform then scales the rest of the way, less than two times.
const SHARP_WIDTH: u32 = 1200;

/// What the open project knows about Origin's pictures of its graphs.
#[derive(Default)]
pub struct OriginState {
    pub previews: HashMap<WindowId, GraphPreview>,
    /// Graphs with the toggle on: Origin's picture instead of Exodus's drawing.
    pub compare: BTreeSet<WindowId>,
    /// The toggle of the inspector as drawn in the last frame.
    pub toggle: Cell<Option<Rect>>,
    /// The badge of each pane as drawn in the last frame, with the window it names.
    pub badges: RefCell<HashMap<PaneId, (WindowId, Rect)>>,
}

impl OriginState {
    pub fn new(previews: Vec<GraphPreview>) -> OriginState {
        OriginState {
            previews: previews.into_iter().map(|p| (p.id, p)).collect(),
            ..OriginState::default()
        }
    }
}

/// `rgba` (`w` by `h`) enlarged by a whole factor, nearest neighbour, to at most
/// [`SHARP_WIDTH`] pixels across; the factor is 1 for a picture already that wide. The size is
/// computed from the decoded picture, which the decoder bounded.
pub fn enlarge(rgba: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let k = (SHARP_WIDTH / w.max(1)).clamp(1, 8);
    if k == 1 || rgba.len() != 4 * w as usize * h as usize {
        return (w, h, rgba.to_vec());
    }
    let (nw, nh) = (w * k, h * k);
    let mut out = Vec::with_capacity(4 * nw as usize * nh as usize);
    for y in 0..h as usize {
        let row = &rgba[4 * y * w as usize..4 * (y + 1) * w as usize];
        let mut wide = Vec::with_capacity(4 * nw as usize);
        for px in row.as_chunks::<4>().0 {
            for _ in 0..k {
                wide.extend_from_slice(px);
            }
        }
        for _ in 0..k {
            out.extend_from_slice(&wide);
        }
    }
    (nw, nh, out)
}

/// A page showing one picture over all of it.
pub fn picture_scene(rgba: Vec<u8>, w: u32, h: u32, page_w: f64, page_h: f64) -> Scene {
    Scene {
        width: page_w,
        height: page_h,
        background: None,
        items: vec![Item::Image {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: page_w,
                height: page_h,
            },
            width: w,
            height: h,
            rgba: Arc::new(rgba),
        }],
    }
}

impl Viewer {
    /// Whether the pane shows Origin's picture of graph `id`: always for a graph Exodus cannot
    /// draw, for the others while the inspector's toggle is on.
    pub fn origin_shown(&self, id: WindowId) -> bool {
        match self.origin.previews.get(&id) {
            Some(p) => {
                p.assessment.level == Fidelity::Unsupported
                    || (p.png.is_some() && self.origin.compare.contains(&id))
            }
            None => false,
        }
    }

    /// The view of a graph that shows Origin's picture: a page with that picture, or, for a
    /// graph Exodus cannot draw and the file holds no picture of, the reason.
    pub(crate) fn origin_view(&self, g: &Graph) -> Option<GraphView> {
        if !self.origin_shown(g.id) {
            return None;
        }
        let prev = self.origin.previews.get(&g.id)?;
        let decoded = prev.png.as_deref().and_then(decode_preview);
        let Some((w, h, rgba)) = decoded else {
            let why = if prev.png.is_some() {
                "Origin's preview of it could not be read."
            } else {
                "The file holds no preview of it."
            };
            return Some(GraphView {
                serial: next_serial(),
                scene: None,
                error: Some(format!(
                    "Exodus cannot draw this graph yet ({}). {why}",
                    prev.assessment.reason()
                )),
                warnings: Vec::new(),
                notes: Vec::new(),
                geom: Default::default(),
                width: g.width,
                height: g.height,
                linked: None,
            });
        };
        let page_w = if g.width > 0.0 {
            g.width
        } else {
            DEFAULT_PAGE_WIDTH
        };
        let page_h = page_w * f64::from(h) / f64::from(w.max(1));
        let (iw, ih, px) = enlarge(&rgba, w, h);
        Some(GraphView {
            serial: next_serial(),
            scene: Some(picture_scene(px, iw, ih, page_w, page_h)),
            error: None,
            warnings: Vec::new(),
            notes: Vec::new(),
            geom: Default::default(),
            width: page_w,
            height: page_h,
            linked: None,
        })
    }

    /// Why the reader left graph `g` empty, `None` for a graph it decoded.
    pub fn not_decoded(&self, g: &Graph) -> Option<String> {
        if !g.layers.is_empty() {
            return None;
        }
        let prev = self.origin.previews.get(&g.id)?;
        Some(prev.assessment.reason())
    }

    /// Whether graph row `t` shows Origin's picture instead of a page of its own.
    pub fn shows_origin_picture(&self, t: usize) -> bool {
        self.graph_id(t).is_some_and(|id| self.origin_shown(id))
    }

    /// The PNG Origin stored for graph row `t`.
    pub fn origin_png(&self, t: usize) -> Option<&[u8]> {
        let id = self.graph_id(t)?;
        self.origin.previews.get(&id)?.png.as_deref()
    }

    /// The window id of graph row `t`.
    fn graph_id(&self, t: usize) -> Option<WindowId> {
        match self.window(t) {
            Some(Window::Graph(g)) => Some(g.id),
            _ => None,
        }
    }

    /// The badge over a pane that shows Origin's picture, drawn at the pane's top left.
    pub fn draw_origin_badge(&self, p: &mut Painter<'_>, v: &PaneView, t: usize) {
        let Some(id) = self.graph_id(t) else { return };
        if !self.origin_shown(id) {
            return;
        }
        let Some(prev) = self.origin.previews.get(&id) else {
            return;
        };
        let th = p.th;
        let text = format!("Origin preview: {}", prev.assessment.reason());
        let body = v.parts.body;
        let room = (body.width - 24.0).max(40.0);
        let run = p.fit_run(paint::sans(&text, 11.0, false, th.muted), room - 16.0);
        let w = (p.text_width(&run.text, 11.0, false) + 16.0).min(room);
        let b = Rect {
            x: body.x + 12.0,
            y: body.y + 10.0,
            width: w,
            height: 22.0,
        };
        p.round(
            b,
            11.0,
            Some(with_alpha(th.side, 0.92)),
            Some(with_alpha(th.line, 0.9)),
        );
        p.runs(b.x + 8.0, b.y + b.height / 2.0, vec![run], HAlign::Left);
        self.origin.badges.borrow_mut().insert(v.id, (id, b));
    }

    /// The tooltip of the badge under `pos` in pane `v`: what Exodus cannot draw yet.
    pub fn origin_badge_tip(&self, v: &PaneView, pos: exodus_scene::Point) -> Option<String> {
        let t = v.tab?;
        let id = self.graph_id(t)?;
        let (bid, b) = *self.origin.badges.borrow().get(&v.id)?;
        if bid != id || !self.origin_shown(id) || !crate::layout::contains(b, pos) {
            return None;
        }
        let a = &self.origin.previews.get(&id)?.assessment;
        Some(format!(
            "This is Origin's own picture of the graph, as stored in the file. Exodus cannot draw these parts yet:\n{}",
            a.explanation()
        ))
    }

    /// What `figure` says in place of a graph that has no picture and cannot be drawn.
    pub fn origin_headline(&self, t: usize) -> Option<String> {
        let id = self.graph_id(t)?;
        let a = &self.origin.previews.get(&id)?.assessment;
        (a.level == Fidelity::Unsupported).then(|| format!("Cannot draw {}", self.rows[t].text))
    }

    /// The fidelity section of the graph inspector: the verdict, the comparison toggle, and
    /// what is missing.
    pub fn inspect_origin(&self, p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64, t: usize) {
        self.origin.toggle.set(None);
        let Some(id) = self.graph_id(t) else { return };
        let Some(prev) = self.origin.previews.get(&id) else {
            return;
        };
        let th = p.th;
        let a = &prev.assessment;
        let (head, ink) = match a.level {
            Fidelity::Faithful => ("Drawn as Origin stores it".to_string(), th.muted),
            Fidelity::Approximate => ("Drawn with stand-ins".to_string(), th.muted),
            Fidelity::Incomplete => ("Parts are not drawn".to_string(), th.warn),
            Fidelity::Unsupported => ("Not drawn by Exodus".to_string(), th.warn),
        };
        p.text(
            x,
            *y + 6.0,
            "Origin preview",
            12.0,
            true,
            th.muted,
            HAlign::Left,
        );
        *y += 24.0;
        p.text(x, *y, &head, 13.0, false, ink, HAlign::Left);
        *y += 22.0;
        if a.level == Fidelity::Unsupported {
            let note = if prev.png.is_some() {
                "Showing Origin's own picture."
            } else {
                "The file holds no picture of it."
            };
            p.text(x, *y, note, 12.0, false, th.muted, HAlign::Left);
            *y += 20.0;
        } else if prev.png.is_some() {
            let seg = Rect {
                x,
                y: *y - 10.0,
                width: w,
                height: 26.0,
            };
            let on = self.origin.compare.contains(&id);
            p.round(seg, 9., Some(th.inset), None);
            let half = seg.width / 2.0;
            for (i, label) in ["Exodus", "Origin preview"].iter().enumerate() {
                let cell = Rect {
                    x: seg.x + i as f64 * half,
                    width: half,
                    ..seg
                };
                let chosen = (i == 1) == on;
                crate::inspector::segment(p, crate::paint::inset(cell, 2.), chosen, false);
                p.text(
                    cell.x + half / 2.0,
                    cell.y + cell.height / 2.0,
                    label,
                    12.0,
                    chosen,
                    if chosen { th.text } else { th.muted },
                    HAlign::Center,
                );
            }
            self.origin.toggle.set(Some(seg));
            *y += 36.0;
        }
        let mut lines = 0;
        for i in &a.issues {
            let row = paint::wrap_width(&format!("{} ({})", i.label, i.details.len()), w, &|s| {
                p.text_width(s, 11.0, false)
            });
            for l in row {
                if lines >= 8 {
                    break;
                }
                p.text(x, *y, &l, 11.0, false, th.muted, HAlign::Left);
                *y += 15.0;
                lines += 1;
            }
        }
        *y += 8.0;
    }

    /// A press on the comparison toggle: flips the graph between Exodus's drawing and
    /// Origin's picture.
    pub fn press_origin_toggle(&mut self, pos: exodus_scene::Point) -> bool {
        let Some(seg) = self.origin.toggle.get() else {
            return false;
        };
        if !crate::layout::contains(seg, pos) {
            return false;
        }
        let Some(t) = self.ws.focused().current() else {
            return false;
        };
        let want = pos.x > seg.x + seg.width / 2.0;
        self.set_origin_compare(t, want);
        true
    }

    /// Whether graph row `t` can be compared with Origin's picture: Exodus draws it and the file
    /// holds a picture (the toggle of the inspector, and of the page's context menu).
    pub fn can_compare_origin(&self, t: usize) -> bool {
        self.graph_id(t)
            .and_then(|id| self.origin.previews.get(&id))
            .is_some_and(|p| p.png.is_some() && p.assessment.level != Fidelity::Unsupported)
    }

    /// Shows graph row `t` as Origin's picture (`want`) or as Exodus's drawing.
    pub fn set_origin_compare(&mut self, t: usize, want: bool) {
        let Some(id) = self.graph_id(t) else {
            return;
        };
        if want == self.origin.compare.contains(&id) {
            return;
        }
        if want {
            self.origin.compare.insert(id);
        } else {
            self.origin.compare.remove(&id);
        }
        self.relayout(&[t]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_is_enlarged_by_a_whole_factor_without_smoothing() {
        let rgba = [1u8, 2, 3, 255, 9, 8, 7, 255];
        let (w, h, out) = enlarge(&rgba, 600, 1);
        // 600 wide: factor 2, but the buffer is not 600 x 1 pixels: refused, kept as is
        assert_eq!((w, h, out.len()), (600, 1, 8));
        let (w, h, out) = enlarge(&rgba, 2, 1);
        assert_eq!((w, h), (2 * 8, 8));
        assert_eq!(out.len(), 4 * 16 * 8);
        assert_eq!(&out[..4], &[1, 2, 3, 255]);
        // the first pixel fills 8 columns, the second the next 8
        assert_eq!(&out[4 * 7..4 * 7 + 4], &[1, 2, 3, 255]);
        assert_eq!(&out[4 * 8..4 * 8 + 4], &[9, 8, 7, 255]);
    }

    #[test]
    fn a_wide_picture_keeps_its_size() {
        let rgba = vec![0u8; 4 * 1300 * 2];
        let (w, h, out) = enlarge(&rgba, 1300, 2);
        assert_eq!((w, h, out.len()), (1300, 2, rgba.len()));
    }

    #[test]
    fn the_scene_is_one_picture_over_the_page() {
        let s = picture_scene(vec![0; 16], 2, 2, 100.0, 50.0);
        assert_eq!((s.width, s.height, s.items.len()), (100.0, 50.0, 1));
    }
}
