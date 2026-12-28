//! Shared material for modal sheets. Capture just the app's own, already
//! composed content at reduced resolution. This cache exists only while a
//! sheet is open. Neither a capture nor a UI element enters a saved graph.
use crate::brand::Bitmap;
use crate::paint::{Painter, with_alpha};
use crate::studio::{mid, rect};
use crate::symbols::Symbol;
use crate::view::Viewer;
use exodus_scene::{Color, Rect, Scene};
use std::sync::Arc;

/// Keyboard and wheel navigation shared by both guide sheets.
#[derive(Default)]
pub struct Reading {
    pub offset: f64,
    pub max: f64,
}
impl Reading {
    pub fn measure(&mut self, height: f64, content: f64) {
        self.max = (content - height).max(0.);
        self.offset = self.offset.clamp(0., self.max);
    }
    pub fn scroll(&mut self, e: &crate::platform::Event) -> bool {
        use crate::platform::Event;
        let delta = match e {
            Event::Scroll { dy, precise, .. } => -*dy * if *precise { 1. } else { 31. },
            Event::KeyDown { key, .. } => match *key {
                125 => 32.,
                126 => -32.,
                116 => -140.,
                121 => 140.,
                115 => -self.max,
                119 => self.max,
                _ => return false,
            },
            _ => return false,
        };
        self.offset = (self.offset + delta).clamp(0., self.max);
        true
    }
}

pub struct Frost {
    width: f64,
    height: f64,
    dark: bool,
    image: Bitmap,
}

impl Frost {
    fn new(width: f64, height: f64, p: &mut Painter<'_>) -> Option<Self> {
        let scale = 0.235_f64.min(560. / width.max(height));
        let scene = Scene {
            width,
            height,
            items: std::mem::take(&mut p.items),
            background: Some(p.th.win),
        };
        let out = crate::platform::render_rgba(&scene, scale);
        p.items = scene.items;
        let mut out = out.ok()?;
        let (w, h) = (out.width, out.height);
        if w < 3 || h < 3 || w * h * 4 != out.rgba.len() {
            return None;
        }
        let mut tmp = out.rgba.clone();
        for _ in 0..2 {
            blur(&out.rgba, &mut tmp, w, h, 4);
            blur(&tmp, &mut out.rgba, w, h, w * 4);
        }
        let image = Bitmap {
            width: w as u32,
            height: h as u32,
            rgba: Arc::new(out.rgba),
        };
        Some(Self {
            width,
            height,
            dark: p.th.dark,
            image,
        })
    }
}

// Two separable triangular passes yield a small, soft blur at display size.
fn blur(src: &[u8], dst: &mut [u8], w: usize, h: usize, step: usize) {
    for y in 1..h - 1 {
        for i in ((y * w + 1) * 4)..((y * w + w - 1) * 4) {
            dst[i] =
                ((src[i - step] as u16 + 2 * src[i] as u16 + src[i + step] as u16 + 2) / 4) as u8;
        }
    }
}

impl Viewer {
    pub fn freeze_workspace(&mut self, p: &mut Painter<'_>) {
        if p.th.opaque
            || !self.export_open()
                && self.save.sheet.is_none()
                && !self.studio.guide
                && (self.newgraph.strip.is_none() && self.newgraph.figure.is_none())
                && !self.import_open()
        {
            self.studio.frost = None;
            return;
        }
        let (width, height) = (self.size.width, self.size.height);
        if self
            .studio
            .frost
            .as_ref()
            .is_none_or(|f| f.width != width || f.height != height || f.dark != p.th.dark)
        {
            self.studio.frost = Frost::new(width, height, p)
        }
        if let Some(f) = &self.studio.frost {
            p.items.clear();
            p.doc.clear();
            p.pages.clear();
            p.items.push(f.image.place(rect(0., 0., width, height)));
        }
    }

    pub fn modal(&self, p: &mut Painter<'_>, panel: Rect, radius: f64) {
        let t = p.th;
        if t.opaque {
            let ground = if t.dark { t.backdrop } else { t.side };
            p.fill(rect(0., 0., self.size.width, self.size.height), ground);
            p.round(panel, radius, Some(t.panel), Some(t.line));
            return;
        }
        let layer = if t.dark {
            Color::BLACK
        } else {
            crate::theme::hex(0x546078)
        };
        let opacity = if t.dark {
            0.44
        } else if self.studio.frost.is_some() {
            0.21
        } else {
            0.32
        };
        p.fill(
            rect(0., 0., self.size.width, self.size.height),
            with_alpha(layer, opacity),
        );
        for n in (1..=15).rev() {
            let d = n as f64;
            let b = rect(
                panel.x - 1.6 * d,
                panel.y - d * 0.52,
                panel.width + 3.2 * d,
                panel.height + 3.15 * d,
            );
            p.shadow_pass(
                b,
                radius + d * 1.6,
                with_alpha(t.shadow, (1. - d / 16.) * 0.025),
                crate::paint::inset(panel, radius + 1.),
            )
        }
        p.lift(panel, radius, false);
        p.round(
            panel,
            radius,
            Some(if t.dark { t.panel } else { t.raised }),
            Some(with_alpha(t.line, 0.73)),
        );
    }
}

pub fn close(p: &mut Painter<'_>, r: Rect, hover: bool) {
    if hover {
        p.circle(mid(r), 15., Some(p.th.inset), None)
    }
    p.symbol(Symbol::Close, mid(r).x, mid(r).y, 17., p.th.text)
}
