//! Reuse an already drawn page while the pointer, selection or inspector
//! changes. Only the live window opts in. Exports, tests of raw scenes and
//! snapshots of the workspace always have a complete vector display list.
use crate::paint::Painter;
use exodus_scene::{Item, Rect};
use exodus_shell::{Frame, Layer, Mapping};

#[derive(Clone, Copy)]
pub struct Drawing {
    slot: usize,
    serial: u64,
    page: Rect,
}

impl Painter<'_> {
    /// Call immediately after placing a document. The serial changes on
    /// every layout, including edit, undo, mask and axis range changes.
    pub fn keep_page(&mut self, serial: u64, page: Rect) {
        let Some(range) = self.doc.last() else { return };
        if range.end != self.items.len() || range.is_empty() || page.width < 1. || page.height < 1.
        {
            return;
        }
        let items = &self.items[range.clone()];
        if items.len() < 160
            && !items
                .iter()
                .any(|i| matches!(i,Item::Path{commands,..} if commands.len()>=160))
        {
            return;
        }
        self.pages.push(Drawing {
            slot: self.doc.len() - 1,
            serial,
            page,
        });
    }
}

#[derive(Default)]
pub struct Pages {
    pub shown: Vec<Drawing>,
    kept: Vec<Drawing>,
    density: f64,
}

impl Pages {
    /// Turn just the document ranges into platform Keep / Reuse layers.
    /// The caller checks that the actual backing store still has each key
    /// (the window may have changed screens or lost its drawing device).
    pub fn prepare(
        &mut self,
        frame: &mut Frame,
        density: f64,
        available: &dyn Fn(u64) -> bool,
        moving: bool,
    ) -> Vec<Layer> {
        let mut next = Vec::<Drawing>::new();
        let mut layers = Vec::new();
        // Limit the backing stores per window, even at very high zoom.
        let mut budget = 12_000_000.;
        let mut skip = Vec::new();
        let mut removed = 0;
        for drawing in self.shown.drain(..) {
            let Drawing {
                slot,
                serial: key,
                page,
            } = drawing;
            let (w, h) = (page.width * density, page.height * density);
            if !(1.0..=8190.).contains(&w)
                || !(1.0..=8190.).contains(&h)
                || next.iter().any(|d| d.serial == key)
            {
                continue;
            }
            let Some(items) = frame.document.get(slot) else {
                continue;
            };
            let at = items.start - removed;
            let prior = self
                .kept
                .iter()
                .find(|q| q.serial == key && self.density == density && available(key));
            if let Some(old) = prior
                && (old.page == page || moving)
            {
                let b = old.page;
                let (sx, sy) = (page.width / b.width, page.height / b.height);
                let cost = (b.width * density + 2.) * (b.height * density + 2.);
                if cost > budget {
                    continue;
                }
                budget -= cost;
                layers.push(Layer::Reuse {
                    key,
                    at,
                    clip: page,
                    map: Mapping {
                        sx,
                        sy,
                        dx: page.x - sx * b.x,
                        dy: page.y - sy * b.y,
                    },
                });
                removed += items.len();
                skip.push(slot);
                // During a 190 ms panel transition scale the original
                // bitmap. The final frame redraws it at the exact size.
                next.push(*old);
            } else {
                let cost = (w + 2.) * (h + 2.);
                if cost > budget {
                    continue;
                }
                budget -= cost;
                layers.push(Layer::Keep {
                    key,
                    items: at..at + items.len(),
                    clip: page,
                });
                next.push(drawing);
            }
        }
        // All graph ranges are balanced, in paint order. Removing in reverse
        // preserves indices, including those of other document-font runs.
        for slot in skip.into_iter().rev() {
            let range = frame.document.remove(slot);
            let n = range.len();
            frame.scene.items.drain(range);
            for r in &mut frame.document[slot..] {
                r.start -= n;
                r.end -= n;
            }
        }
        self.kept = next;
        self.density = density;
        layers
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::inspector::Control;
    use crate::platform::{App, LayerCache, Size, render_layers_rgba};
    use crate::plotstyleview::Ctl;
    use crate::studio::{Page, mid};
    use crate::view::Viewer;

    fn example() -> Viewer {
        let mut v = Viewer::example(
            "Demo.opju",
            include_bytes!("../../../web/example.opju").to_vec(),
        )
        .unwrap();
        v.motion.off = true;
        v
    }

    #[test]
    fn retained_pixels_are_stable_across_frames_and_invalidated_on_edit() {
        let mut v = example();
        let size = Size {
            width: 1280.,
            height: 820.,
        };
        let mut cache = LayerCache::new();
        let mut draw = |v: &mut Viewer, expect_reuse: bool| {
            let (f, l) = v.window_frame(size, 1., &|k| cache.contains(k));
            assert_eq!(l.len(), 1);
            assert_eq!(matches!(l[0], Layer::Reuse { .. }), expect_reuse);
            let image = render_layers_rgba(&f, &l, &mut cache, 1.).unwrap();
            (l[0].key(), image.rgba)
        };
        let (key, first) = draw(&mut v, false);
        let (k, second) = draw(&mut v, true);
        assert!(key == k && first == second);
        let b = v.chrome().title;
        v.do_panel(Control::Edit(Ctl::WPlus), b, mid(b), false);
        let (k, after) = draw(&mut v, false);
        assert!(key != k && first != after);
        let (_, again) = draw(&mut v, true);
        assert!(after == again);
        // Offscreen consumers still see the vectors even after a reuse.
        assert!(!v.frame(size).document.is_empty());
    }

    #[test]
    fn density_loss_of_device_motion_and_overview_change_the_plan() {
        let mut v = example();
        let size = Size {
            width: 1440.,
            height: 900.,
        };
        let plan = |v: &mut Viewer, density, present| v.window_frame(size, density, &|_| present).1;
        assert!(matches!(plan(&mut v, 1., false)[0], Layer::Keep { .. }));
        assert!(matches!(plan(&mut v, 1., true)[0], Layer::Reuse { .. }));
        assert!(matches!(plan(&mut v, 2., true)[0], Layer::Keep { .. }));
        assert!(matches!(plan(&mut v, 2., false)[0], Layer::Keep { .. }));
        v.select_page(Page::Source);
        assert!(matches!(plan(&mut v, 2., true)[0], Layer::Keep { .. }));
        v.show_overview();
        let layers = plan(&mut v, 2., true);
        assert!(layers.len() > 1 && layers.iter().all(|l| matches!(l, Layer::Keep { .. })));
        let (f, l) = v.window_frame(size, 2., &|_| true);
        assert!(l.iter().all(|l| matches!(l, Layer::Reuse { .. })));
        for r in &f.document {
            assert!(r.end <= f.scene.items.len());
        }
    }

    #[test]
    fn moving_paper_uses_the_original_until_the_last_frame() {
        let mut v = example();
        let size = Size {
            width: 1440.,
            height: 900.,
        };
        v.window_frame(size, 1., &|_| false);
        v.select_page(Page::Source);
        let mut f = v.frame(size);
        let l = v.studio.pages.prepare(&mut f, 1., &|_| true, true);
        assert!(matches!(l[0],Layer::Reuse{map,..} if map.sx<1. && map.sy<1.));
        let (_, l) = v.window_frame(size, 1., &|_| true);
        assert!(matches!(l[0], Layer::Keep { .. }));
    }
}
