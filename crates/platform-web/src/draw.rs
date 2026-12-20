//! Walks a scene and says what to draw, one call per item, to a [`Sink`]. The sink is the
//! page's Canvas 2D context in the browser and a recorder in the tests, so the walk (clips,
//! text placement, kept layers) is tested here without a browser.
//!
//! The kept layers follow `exodus-platform-win`: a part of a frame drawn once into a bitmap
//! and drawn again, stretched, while an axis glides.

use crate::Error;
use crate::text::{self, Measured};
use exodus_scene::{Color, HAlign, Item, PathCommand, Point, Rect, Scene, Stroke, TextRun, VAlign};
use exodus_shell::{Fonts, Frame, Layer, Mapping, Size};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// One piece of text to put on the canvas: its run, placed along the baseline of a line that
/// is itself placed at `at` and turned `rotation` radians clockwise (the canvas's way).
pub struct TextDraw<'a> {
    pub at: Point,
    pub rotation: f64,
    /// Start along the line and the baseline's height, from `at`.
    pub x: f64,
    pub y: f64,
    pub text: &'a str,
    pub face: u32,
    pub size: f64,
    pub color: Color,
    /// Width to underline, 0 for none.
    pub underline: f64,
}

pub trait Sink {
    /// `ops` is the path as numbers: 0 x y (move), 1 x y (line), 2 x1 y1 x2 y2 x y (cubic),
    /// 3 (close).
    fn path(&mut self, ops: &[f64], fill: Option<Color>, stroke: Option<&Stroke>);
    fn text(&mut self, t: &TextDraw<'_>);
    fn push_clip(&mut self, r: Rect);
    fn pop_clip(&mut self);
    /// `width * height` RGBA pixels into `rect`. `key` names the picture for as long as the
    /// pixels are the same, so the page can keep what it made of them.
    fn image(&mut self, key: u64, rect: Rect, width: u32, height: u32, rgba: &[u8]);
    /// Starts drawing into a bitmap named `id` that covers `r` (the rest of the walk, until
    /// [`Sink::layer_end`], lands in it), in the same coordinates.
    fn layer_begin(&mut self, id: u32, r: Rect);
    /// Ends the bitmap and draws it where it was taken from.
    fn layer_end(&mut self, id: u32);
    /// Draws the kept bitmap through `map`, clipped to `clip`.
    fn layer_reuse(&mut self, id: u32, clip: Rect, map: Mapping);
    /// Lets go of every kept bitmap not in `ids`.
    fn layers_retain(&mut self, ids: &[u32]);
    fn measure(&mut self, text: &str, face: u32, size: f64) -> Measured;
}

/// Which kept bitmaps the page holds, by the key the app gave them.
#[derive(Default)]
pub struct Layers {
    ids: HashMap<u64, u32>,
    kept: HashMap<u64, Rect>,
    next: u32,
}

impl Layers {
    pub fn contains(&self, key: u64) -> bool {
        self.kept.contains_key(&key)
    }
    fn id(&mut self, key: u64) -> u32 {
        *self.ids.entry(key).or_insert_with(|| {
            self.next += 1;
            self.next
        })
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
}

/// The largest side of a kept bitmap, in pixels.
const MAX_SIDE: f64 = 16384.0;

fn finite_rect(r: &Rect) -> bool {
    [r.x, r.y, r.width, r.height].iter().all(|n| n.is_finite())
}

/// Draws `frame` (its items' fonts as it names them) with the parts `layers` names drawn into
/// or from kept bitmaps. `scale` is the pixel density the bitmaps are made at.
pub fn draw_frame(
    frame: &Frame,
    layers: &[Layer],
    book: &mut Layers,
    scale: f64,
    bounds: Size,
    sink: &mut dyn Sink,
) -> Result<(), Error> {
    walk(
        &frame.scene,
        &|i| frame.fonts_of(i),
        layers,
        book,
        scale,
        bounds,
        sink,
    )
}

/// Draws `scene` in the document fonts, no kept layers.
pub fn draw_scene(scene: &Scene, scale: f64, sink: &mut dyn Sink) -> Result<(), Error> {
    let bounds = Size {
        width: scene.width,
        height: scene.height,
    };
    walk(
        scene,
        &|_| Fonts::Document,
        &[],
        &mut Layers::default(),
        scale,
        bounds,
        sink,
    )
}

fn walk(
    scene: &Scene,
    fonts: &dyn Fn(usize) -> Fonts,
    layers: &[Layer],
    book: &mut Layers,
    scale: f64,
    bounds: Size,
    sink: &mut dyn Sink,
) -> Result<(), Error> {
    check_layers(scene, layers, book)?;
    if let Some(bg) = scene.background {
        let r = Rect {
            x: 0.0,
            y: 0.0,
            width: bounds.width,
            height: bounds.height,
        };
        sink.path(&rect_ops(r), Some(bg), None);
    }
    let mut depth = 0_usize;
    let result = run(scene, fonts, layers, book, scale, sink, &mut depth);
    for _ in 0..depth {
        sink.pop_clip();
    }
    // Bitmaps this frame does not name are let go.
    book.kept
        .retain(|k, _| layers.iter().any(|l| l.key() == *k));
    book.ids.retain(|k, _| book.kept.contains_key(k));
    let ids: Vec<u32> = book
        .kept
        .keys()
        .filter_map(|k| book.ids.get(k).copied())
        .collect();
    sink.layers_retain(&ids);
    result?;
    if depth > 0 {
        return Err(Error::UnbalancedClip);
    }
    Ok(())
}

fn rect_ops(r: Rect) -> [f64; 14] {
    [
        0.0,
        r.x,
        r.y,
        1.0,
        r.x + r.width,
        r.y,
        1.0,
        r.x + r.width,
        r.y + r.height,
        1.0,
        r.x,
        r.y + r.height,
        3.0,
        0.0,
    ]
}

/// Refuses layers that cannot be drawn as asked, before anything is drawn.
fn check_layers(scene: &Scene, layers: &[Layer], book: &Layers) -> Result<(), Error> {
    let n = scene.items.len();
    let mut keeps: Vec<&Range<usize>> = Vec::new();
    for l in layers {
        match l {
            Layer::Keep { items, clip, .. } => {
                if items.start > items.end || items.end > n {
                    return Err(Error::InvalidLayer("kept items outside the scene"));
                }
                if !finite_rect(clip) {
                    return Err(Error::NonFinite("layer clip"));
                }
                keeps.push(items);
            }
            Layer::Reuse { key, at, clip, map } => {
                if *at > n {
                    return Err(Error::InvalidLayer("reused layer drawn past the scene"));
                }
                if !finite_rect(clip)
                    || ![map.sx, map.sy, map.dx, map.dy]
                        .iter()
                        .all(|v| v.is_finite())
                {
                    return Err(Error::NonFinite("layer clip or mapping"));
                }
                let kept_now = layers.iter().any(
                    |o| matches!(o, Layer::Keep { key: k, items, .. } if k == key && items.end <= *at),
                );
                if !book.kept.contains_key(key) && !kept_now {
                    return Err(Error::InvalidLayer("reused a layer that is not kept"));
                }
            }
        }
    }
    keeps.sort_by_key(|r| (r.start, r.end));
    if keeps.windows(2).any(|w| w[0].end > w[1].start) {
        return Err(Error::InvalidLayer("kept item ranges overlap"));
    }
    Ok(())
}

fn run(
    scene: &Scene,
    fonts: &dyn Fn(usize) -> Fonts,
    layers: &[Layer],
    book: &mut Layers,
    scale: f64,
    sink: &mut dyn Sink,
    depth: &mut usize,
) -> Result<(), Error> {
    let n = scene.items.len();
    let mut i = 0;
    loop {
        for l in layers {
            if let Layer::Reuse { key, at, clip, map } = l
                && *at == i
                && book.kept.contains_key(key)
            {
                let id = book.id(*key);
                sink.layer_reuse(id, *clip, *map);
            }
        }
        let keep = layers.iter().find_map(|l| match l {
            Layer::Keep { key, items, clip } if items.start == i && items.end > i => {
                Some((*key, items.clone(), *clip))
            }
            _ => None,
        });
        if let Some((key, items, clip)) = keep {
            // Snap out to whole device pixels so the bitmap lands on the pixel grid.
            let x0 = (clip.x * scale).floor();
            let y0 = (clip.y * scale).floor();
            let x1 = ((clip.x + clip.width) * scale).ceil();
            let y1 = ((clip.y + clip.height) * scale).ceil();
            let (w, h) = (x1 - x0, y1 - y0);
            if !(scale.is_finite() && scale > 0.0) || w < 1.0 || h < 1.0 {
                book.kept.remove(&key);
                for k in items.clone() {
                    item(scene, k, fonts, sink, depth)?;
                }
            } else {
                if w > MAX_SIDE || h > MAX_SIDE {
                    return Err(Error::InvalidSize {
                        width: clip.width,
                        height: clip.height,
                        scale,
                    });
                }
                let rect = Rect {
                    x: x0 / scale,
                    y: y0 / scale,
                    width: w / scale,
                    height: h / scale,
                };
                let id = book.id(key);
                sink.layer_begin(id, rect);
                let mut inner = 0_usize;
                let mut result = Ok(());
                for k in items.clone() {
                    result = item(scene, k, fonts, sink, &mut inner);
                    if result.is_err() {
                        break;
                    }
                }
                for _ in 0..inner {
                    sink.pop_clip();
                }
                sink.layer_end(id);
                result?;
                if inner > 0 {
                    return Err(Error::UnbalancedClip);
                }
                book.kept.insert(key, rect);
            }
            i = items.end;
            continue;
        }
        if i == n {
            return Ok(());
        }
        item(scene, i, fonts, sink, depth)?;
        i += 1;
    }
}

fn path_ops(commands: &[PathCommand], out: &mut Vec<f64>) -> Result<(), Error> {
    let ok = |p: &Point| p.x.is_finite() && p.y.is_finite();
    for c in commands {
        match c {
            PathCommand::MoveTo(p) if ok(p) => out.extend([0.0, p.x, p.y]),
            PathCommand::LineTo(p) if ok(p) => out.extend([1.0, p.x, p.y]),
            PathCommand::CubicTo(a, b, p) if ok(a) && ok(b) && ok(p) => {
                out.extend([2.0, a.x, a.y, b.x, b.y, p.x, p.y]);
            }
            PathCommand::Close => out.push(3.0),
            _ => return Err(Error::NonFinite("path coordinate")),
        }
    }
    Ok(())
}

/// Stable identity for immutable pictures passed to JavaScript. Pointer
/// reuse and a change to just one pixel must invalidate a cached thumbnail.
#[derive(Default)]
struct PictureIds {
    next: u64,
    live: Vec<(std::sync::Weak<Vec<u8>>, u64)>,
}

fn image_key(rgba: &Arc<Vec<u8>>) -> u64 {
    thread_local! {
        static PICTURES: std::cell::RefCell<PictureIds> = std::cell::RefCell::default();
    }
    PICTURES.with_borrow_mut(|ids| {
        let pixels = Arc::downgrade(rgba);
        if let Some((_, key)) = ids.live.iter().find(|(p, _)| p.ptr_eq(&pixels)) {
            return *key;
        }
        ids.live.retain(|(p, _)| p.strong_count() > 0);
        if ids.live.len() >= 64 {
            ids.live.remove(0);
        }
        ids.next += 1;
        ids.live.push((pixels, ids.next));
        ids.next
    })
}

fn item(
    scene: &Scene,
    i: usize,
    fonts: &dyn Fn(usize) -> Fonts,
    sink: &mut dyn Sink,
    depth: &mut usize,
) -> Result<(), Error> {
    match &scene.items[i] {
        Item::Path {
            commands,
            stroke,
            fill,
        } => {
            let mut ops = Vec::with_capacity(commands.len() * 3);
            path_ops(commands, &mut ops)?;
            if fill.is_some() || stroke.is_some() {
                sink.path(&ops, *fill, stroke.as_ref());
            }
        }
        Item::Text {
            at,
            runs,
            h,
            v,
            rotation,
        } => text_item(sink, *at, runs, *h, *v, *rotation, fonts(i))?,
        Item::PushClip(r) => {
            if !finite_rect(r) {
                return Err(Error::NonFinite("clip rectangle"));
            }
            sink.push_clip(*r);
            *depth += 1;
        }
        Item::PopClip => {
            if *depth == 0 {
                return Err(Error::UnbalancedClip);
            }
            sink.pop_clip();
            *depth -= 1;
        }
        Item::Image {
            rect,
            width,
            height,
            rgba,
        } => {
            if !finite_rect(rect) {
                return Err(Error::NonFinite("picture rectangle"));
            }
            // A picture whose pixels do not match its size is not drawn (the layout warned).
            if rgba.len() == 4 * *width as usize * *height as usize && *width > 0 && *height > 0 {
                sink.image(image_key(rgba), *rect, *width, *height, rgba);
            }
        }
    }
    Ok(())
}

fn text_item(
    sink: &mut dyn Sink,
    at: Point,
    runs: &[TextRun],
    h: HAlign,
    v: VAlign,
    rotation: f64,
    fonts: Fonts,
) -> Result<(), Error> {
    if !(at.x.is_finite() && at.y.is_finite() && rotation.is_finite()) {
        return Err(Error::NonFinite("text position"));
    }
    let laid = {
        let mut measure = |t: &str, f: u32, s: f64| sink.measure(t, f, s);
        text::layout(runs, fonts, &mut measure)?
    };
    let a = text::anchor(&laid, h, v);
    for part in &laid.parts {
        if part.text.is_empty() {
            continue;
        }
        sink.text(&TextDraw {
            at,
            // The scene turns counter-clockwise; the canvas, with y down, clockwise.
            rotation: -rotation.to_radians(),
            x: a.x0 + part.x,
            y: a.base + part.dy,
            text: &part.text,
            face: part.face,
            size: part.size,
            color: part.color,
            underline: if part.underline { part.width } else { 0.0 },
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::{FontFamily, Shift};

    #[derive(Default)]
    struct Rec {
        log: Vec<String>,
        retained: Vec<u32>,
    }

    impl Sink for Rec {
        fn path(&mut self, ops: &[f64], fill: Option<Color>, stroke: Option<&Stroke>) {
            self.log.push(format!(
                "path {} fill={} stroke={}",
                ops.len(),
                fill.is_some(),
                stroke.is_some()
            ));
        }
        fn text(&mut self, t: &TextDraw<'_>) {
            self.log
                .push(format!("text {} x={:.1} y={:.1}", t.text, t.x, t.y));
        }
        fn push_clip(&mut self, _: Rect) {
            self.log.push("clip".into());
        }
        fn pop_clip(&mut self) {
            self.log.push("unclip".into());
        }
        fn image(&mut self, _: u64, _: Rect, w: u32, h: u32, _: &[u8]) {
            self.log.push(format!("image {w}x{h}"));
        }
        fn layer_begin(&mut self, id: u32, r: Rect) {
            self.log
                .push(format!("begin {id} {}x{}", r.width, r.height));
        }
        fn layer_end(&mut self, id: u32) {
            self.log.push(format!("end {id}"));
        }
        fn layer_reuse(&mut self, id: u32, _: Rect, m: Mapping) {
            self.log.push(format!("reuse {id} sx={}", m.sx));
        }
        fn layers_retain(&mut self, ids: &[u32]) {
            self.retained = ids.to_vec();
        }
        fn measure(&mut self, t: &str, _: u32, size: f64) -> Measured {
            (
                t.chars().count() as f64 * 0.5 * size,
                0.8 * size,
                0.2 * size,
            )
        }
    }

    fn pt(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn line() -> Item {
        Item::Path {
            commands: vec![
                PathCommand::MoveTo(pt(0.0, 0.0)),
                PathCommand::LineTo(pt(1.0, 1.0)),
            ],
            stroke: Some(Stroke {
                color: Color::BLACK,
                width: 1.0,
                dash: vec![],
                cap: exodus_scene::LineCap::Butt,
                join: exodus_scene::LineJoin::Miter,
            }),
            fill: None,
        }
    }

    fn label() -> Item {
        Item::Text {
            at: pt(10.0, 20.0),
            runs: vec![TextRun {
                text: "ab".into(),
                family: FontFamily::Sans,
                size: 10.0,
                bold: false,
                italic: false,
                underline: false,
                shift: Shift::None,
                color: Color::BLACK,
            }],
            h: HAlign::Center,
            v: VAlign::Baseline,
            rotation: 90.0,
        }
    }

    fn rect(w: f64, h: f64) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: w,
            height: h,
        }
    }

    #[test]
    fn items_become_calls_and_text_is_centred_on_its_anchor() {
        let scene = Scene {
            width: 50.0,
            height: 40.0,
            background: Some(Color::WHITE),
            items: vec![
                Item::PushClip(rect(5.0, 5.0)),
                line(),
                label(),
                Item::PopClip,
            ],
        };
        let mut rec = Rec::default();
        draw_scene(&scene, 2.0, &mut rec).unwrap();
        assert_eq!(
            rec.log,
            [
                "path 14 fill=true stroke=false",
                "clip",
                "path 6 fill=false stroke=true",
                "text ab x=-5.0 y=0.0",
                "unclip"
            ]
        );
    }

    #[test]
    fn an_unbalanced_clip_is_refused_and_closed() {
        let scene = Scene {
            items: vec![Item::PushClip(rect(5.0, 5.0)), line()],
            ..Scene::default()
        };
        let mut rec = Rec::default();
        assert!(matches!(
            draw_scene(&scene, 1.0, &mut rec),
            Err(Error::UnbalancedClip)
        ));
        assert_eq!(rec.log.last().unwrap(), "unclip");
        let bad = Scene {
            items: vec![Item::PopClip],
            ..Scene::default()
        };
        assert!(draw_scene(&bad, 1.0, &mut Rec::default()).is_err());
    }

    #[test]
    fn a_kept_part_is_drawn_into_a_bitmap_and_reused_while_the_frame_leaves_it_out() {
        let frame = |items: Vec<Item>| Frame {
            scene: Scene {
                width: 100.0,
                height: 100.0,
                background: None,
                items,
            },
            document: vec![],
        };
        let size = Size {
            width: 100.0,
            height: 100.0,
        };
        let mut book = Layers::default();
        let mut rec = Rec::default();
        let keep = Layer::Keep {
            key: 7,
            items: 0..2,
            clip: Rect {
                x: 0.2,
                y: 0.2,
                width: 9.0,
                height: 9.0,
            },
        };
        draw_frame(
            &frame(vec![line(), label(), line()]),
            &[keep],
            &mut book,
            2.0,
            size,
            &mut rec,
        )
        .unwrap();
        // 0.2 * 2 floors to 0, 9.2 * 2 = 18.4 ceils to 19: 9.5 points.
        assert_eq!(rec.log[0], "begin 1 9.5x9.5");
        assert_eq!(rec.log[3], "end 1");
        assert_eq!(rec.retained, vec![1]);
        assert_eq!(book.len(), 1);
        // The next frame leaves the items out and reuses the bitmap, stretched.
        let reuse = Layer::Reuse {
            key: 7,
            at: 0,
            clip: rect(9.0, 9.0),
            map: Mapping {
                sx: 1.5,
                ..Mapping::IDENTITY
            },
        };
        let mut rec = Rec::default();
        draw_frame(
            &frame(vec![line()]),
            &[reuse],
            &mut book,
            2.0,
            size,
            &mut rec,
        )
        .unwrap();
        assert_eq!(rec.log[0], "reuse 1 sx=1.5");
        // A frame that names nothing lets it go; reusing what is gone is refused.
        let mut rec = Rec::default();
        draw_frame(&frame(vec![line()]), &[], &mut book, 2.0, size, &mut rec).unwrap();
        assert!(rec.retained.is_empty() && book.is_empty());
        let again = Layer::Reuse {
            key: 7,
            at: 0,
            clip: rect(9.0, 9.0),
            map: Mapping::IDENTITY,
        };
        assert!(
            draw_frame(
                &frame(vec![line()]),
                &[again],
                &mut book,
                2.0,
                size,
                &mut Rec::default()
            )
            .is_err()
        );
    }

    #[test]
    fn picture_identity_is_stable_until_the_pixels_change() {
        let mut pixels = Arc::new(vec![255; 32 * 32 * 4]);
        let key = image_key(&pixels);
        assert_eq!(key, image_key(&Arc::clone(&pixels)));
        Arc::make_mut(&mut pixels)[127] = 126;
        assert_ne!(key, image_key(&pixels));
    }

    #[test]
    fn pictures_with_the_wrong_number_of_pixels_are_skipped() {
        let img = |n: usize| Item::Image {
            rect: rect(2.0, 2.0),
            width: 2,
            height: 2,
            rgba: Arc::new(vec![0; n]),
        };
        let scene = Scene {
            items: vec![img(16), img(15)],
            ..Scene::default()
        };
        let mut rec = Rec::default();
        draw_scene(&scene, 1.0, &mut rec).unwrap();
        assert_eq!(rec.log, ["image 2x2"]);
    }
}
