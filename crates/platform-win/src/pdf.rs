//! A minimal PDF writer for a scene that holds no text: paths (filled, stroked, dashed, with
//! any transparency), clips and pictures. Windows has no PDF printer a program can call
//! without a dialog, so the platform turns text into outlines (`gdi`) and this writes the page.
//!
//! One page, no compression (a PDF is smaller with Flate; a stored stream is valid and needs
//! no code), objects numbered in the order they are written, a classic cross reference table.

use exodus_scene::{Color, Item, LineCap, LineJoin, PathCommand, Rect, Scene, Stroke};
use std::fmt::Write as _;

/// A number as PDF reads it: fixed point, no exponent, no trailing zeros.
fn num(v: f64) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let mut s = format!("{v:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s == "-0" { "0".to_string() } else { s }
}

fn rgb(c: Color) -> String {
    format!(
        "{} {} {}",
        num(f64::from(c.r) / 255.0),
        num(f64::from(c.g) / 255.0),
        num(f64::from(c.b) / 255.0)
    )
}

struct Image {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
    alpha: Option<Vec<u8>>,
}

struct Content {
    ops: String,
    /// Opacities (0..=255) the page needs a graphics state for, in first use order.
    alphas: Vec<u8>,
    images: Vec<Image>,
    /// Clips pushed and not popped yet.
    depth: usize,
}

impl Content {
    fn alpha_name(&mut self, a: u8) -> String {
        let i = match self.alphas.iter().position(|&x| x == a) {
            Some(i) => i,
            None => {
                self.alphas.push(a);
                self.alphas.len() - 1
            }
        };
        format!("/A{i}")
    }

    fn path(&mut self, commands: &[PathCommand]) {
        let mut open = false;
        let mut start = None;
        for c in commands {
            match *c {
                PathCommand::MoveTo(p) => {
                    let _ = writeln!(self.ops, "{} {} m", num(p.x), num(p.y));
                    start = Some(p);
                    open = true;
                }
                PathCommand::LineTo(p) => {
                    if open {
                        let _ = writeln!(self.ops, "{} {} l", num(p.x), num(p.y));
                    } else {
                        let _ = writeln!(self.ops, "{} {} m", num(p.x), num(p.y));
                        start = Some(p);
                        open = true;
                    }
                }
                PathCommand::CubicTo(a, b, p) => {
                    if !open {
                        let _ = writeln!(self.ops, "{} {} m", num(a.x), num(a.y));
                        start = Some(a);
                        open = true;
                    }
                    let _ = writeln!(
                        self.ops,
                        "{} {} {} {} {} {} c",
                        num(a.x),
                        num(a.y),
                        num(b.x),
                        num(b.y),
                        num(p.x),
                        num(p.y)
                    );
                }
                PathCommand::Close => {
                    if open {
                        self.ops.push_str("h\n");
                        // A command after a close starts again where the loop began.
                        open = false;
                        if let Some(p) = start {
                            let _ = writeln!(self.ops, "{} {} m", num(p.x), num(p.y));
                            open = true;
                        }
                    }
                }
            }
        }
    }

    fn stroke_state(&mut self, s: &Stroke) {
        let _ = writeln!(self.ops, "{} RG", rgb(s.color));
        let _ = writeln!(self.ops, "{} w", num(s.width));
        let cap = match s.cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            LineCap::Square => 2,
        };
        let join = match s.join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
        };
        let _ = writeln!(self.ops, "{cap} J {join} j");
        if s.dash.is_empty() || s.dash.iter().any(|d| !d.is_finite() || *d < 0.0) {
            self.ops.push_str("[] 0 d\n");
        } else {
            let d: Vec<String> = s.dash.iter().map(|&d| num(d)).collect();
            let _ = writeln!(self.ops, "[{}] 0 d", d.join(" "));
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Path {
                commands,
                stroke,
                fill,
            } => {
                if commands.is_empty() {
                    return;
                }
                self.ops.push_str("q\n");
                let fill_a = fill.map(|c| c.a).unwrap_or(255);
                let stroke_a = stroke.as_ref().map(|s| s.color.a).unwrap_or(255);
                if let Some(c) = fill {
                    let gs = self.alpha_name(c.a);
                    let _ = writeln!(self.ops, "{gs} gs");
                    let _ = writeln!(self.ops, "{} rg", rgb(*c));
                }
                if let Some(s) = stroke {
                    self.stroke_state(s);
                }
                let _ = (fill_a, stroke_a);
                match (fill, stroke) {
                    (Some(f), Some(s)) if f.a == s.color.a => {
                        let gs = self.alpha_name(f.a);
                        let _ = writeln!(self.ops, "{gs} gs");
                        self.path(commands);
                        self.ops.push_str("B\n");
                    }
                    (Some(_), Some(s)) => {
                        // Two opacities: fill, then stroke the same path.
                        let fill_gs = self.alpha_name(fill.map_or(255, |c| c.a));
                        let stroke_gs = self.alpha_name(s.color.a);
                        let _ = writeln!(self.ops, "{fill_gs} gs");
                        self.path(commands);
                        self.ops.push_str("f\n");
                        let _ = writeln!(self.ops, "{stroke_gs} gs");
                        self.path(commands);
                        self.ops.push_str("S\n");
                    }
                    (Some(c), None) => {
                        let gs = self.alpha_name(c.a);
                        let _ = writeln!(self.ops, "{gs} gs");
                        self.path(commands);
                        self.ops.push_str("f\n");
                    }
                    (None, Some(s)) => {
                        let gs = self.alpha_name(s.color.a);
                        let _ = writeln!(self.ops, "{gs} gs");
                        self.path(commands);
                        self.ops.push_str("S\n");
                    }
                    (None, None) => self.ops.push_str("n\n"),
                }
                self.ops.push_str("Q\n");
            }
            // Text is outlined before this writer sees the scene.
            Item::Text { .. } => {}
            Item::PushClip(r) => {
                self.ops.push_str("q\n");
                let _ = writeln!(
                    self.ops,
                    "{} {} {} {} re W n",
                    num(r.x),
                    num(r.y),
                    num(r.width),
                    num(r.height)
                );
                self.depth += 1;
            }
            Item::PopClip => {
                if self.depth > 0 {
                    self.ops.push_str("Q\n");
                    self.depth -= 1;
                }
            }
            Item::Image {
                rect,
                width,
                height,
                rgba,
            } => self.image(*rect, *width, *height, rgba),
        }
    }

    fn image(&mut self, rect: Rect, width: u32, height: u32, rgba: &[u8]) {
        let n = width as usize * height as usize;
        if width == 0 || height == 0 || rgba.len() != 4 * n {
            return;
        }
        let mut rgb = Vec::with_capacity(3 * n);
        let mut alpha = Vec::with_capacity(n);
        for px in rgba.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
            alpha.push(px[3]);
        }
        let alpha = alpha.iter().any(|&a| a != 255).then_some(alpha);
        self.images.push(Image {
            width,
            height,
            rgb,
            alpha,
        });
        let i = self.images.len() - 1;
        // The unit square, upside down in a page that points up: the scene's y runs down, and
        // the whole page is flipped once already, so flip the picture back.
        let _ = writeln!(
            self.ops,
            "q {} 0 0 {} {} {} cm /Im{i} Do Q",
            num(rect.width),
            num(-rect.height),
            num(rect.x),
            num(rect.y + rect.height)
        );
    }
}

struct Writer {
    out: Vec<u8>,
    offsets: Vec<usize>,
}

impl Writer {
    fn object(&mut self, body: &[u8]) -> usize {
        self.offsets.push(self.out.len());
        let n = self.offsets.len();
        self.out
            .extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        self.out.extend_from_slice(body);
        self.out.extend_from_slice(b"\nendobj\n");
        n
    }

    fn stream(&mut self, dict: &str, data: &[u8]) -> usize {
        let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.object(&body)
    }
}

/// A one page PDF of `width` by `height` points that shows `scene` (its text already turned
/// into paths) scaled to fill the page.
pub fn write_page(scene: &Scene, width: f64, height: f64) -> Vec<u8> {
    let mut c = Content {
        ops: String::new(),
        alphas: Vec::new(),
        images: Vec::new(),
        depth: 0,
    };
    // The page's y axis points up; the scene's points down from the top-left corner.
    let sx = width / scene.width;
    let sy = height / scene.height;
    let _ = writeln!(c.ops, "{} 0 0 {} 0 {} cm", num(sx), num(-sy), num(height));
    if let Some(bg) = scene.background {
        let gs = c.alpha_name(bg.a);
        let _ = writeln!(
            c.ops,
            "q {gs} gs {} rg 0 0 {} {} re f Q",
            rgb(bg),
            num(scene.width),
            num(scene.height)
        );
    }
    for item in &scene.items {
        c.item(item);
    }
    for _ in 0..c.depth {
        c.ops.push_str("Q\n");
    }

    let mut w = Writer {
        out: b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec(),
        offsets: Vec::new(),
    };
    // Objects 1 to 3 are the catalog, the page tree and the page; their ids are known before
    // the rest is written, so the page refers to what it needs by number.
    let image_base = 5 + c.alphas.len();
    let mut image_ids = Vec::new();
    let mut next = image_base;
    for img in &c.images {
        image_ids.push((next, img.alpha.as_ref().map(|_| next + 1)));
        next += if img.alpha.is_some() { 2 } else { 1 };
    }
    w.object(b"<< /Type /Catalog /Pages 2 0 R >>");
    w.object(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let gs_dict: String = (0..c.alphas.len())
        .map(|i| format!("/A{i} {} 0 R ", 5 + i))
        .collect();
    let xobj: String = image_ids
        .iter()
        .enumerate()
        .map(|(i, (id, _))| format!("/Im{i} {id} 0 R "))
        .collect();
    w.object(
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents 4 0 R \
             /Resources << /ExtGState << {gs_dict}>> /XObject << {xobj}>> >> >>",
            num(width),
            num(height)
        )
        .as_bytes(),
    );
    w.stream("", c.ops.as_bytes());
    for a in &c.alphas {
        let v = num(f64::from(*a) / 255.0);
        w.object(format!("<< /Type /ExtGState /CA {v} /ca {v} >>").as_bytes());
    }
    for (img, (_, mask)) in c.images.iter().zip(&image_ids) {
        let smask = mask
            .map(|m| format!(" /SMask {} 0 R", m))
            .unwrap_or_default();
        w.stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8{smask}",
                img.width, img.height
            ),
            &img.rgb,
        );
        if let Some(a) = &img.alpha {
            w.stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray \
                     /BitsPerComponent 8",
                    img.width, img.height
                ),
                a,
            );
        }
    }
    let xref = w.out.len();
    let n = w.offsets.len() + 1;
    let mut table = format!("xref\n0 {n}\n0000000000 65535 f \n");
    for off in &w.offsets {
        let _ = writeln!(table, "{off:010} 00000 n ");
    }
    w.out.extend_from_slice(table.as_bytes());
    w.out.extend_from_slice(
        format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::Point;

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn scene(items: Vec<Item>) -> Scene {
        Scene {
            width: 200.0,
            height: 100.0,
            background: Some(Color::WHITE),
            items,
        }
    }

    fn line(color: Color, dash: Vec<f64>) -> Item {
        Item::Path {
            commands: vec![
                PathCommand::MoveTo(p(0.0, 0.0)),
                PathCommand::LineTo(p(10.0, 5.5)),
            ],
            stroke: Some(Stroke {
                color,
                width: 1.5,
                dash,
                cap: LineCap::Round,
                join: LineJoin::Bevel,
            }),
            fill: None,
        }
    }

    fn text(pdf: &[u8]) -> String {
        pdf.iter().map(|&b| b as char).collect()
    }

    #[test]
    fn numbers_print_plainly() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(1.23456789), "1.2346");
        assert_eq!(num(f64::NAN), "0");
        assert_eq!(num(100.0), "100");
    }

    #[test]
    fn the_cross_reference_points_at_every_object() {
        let pdf = write_page(&scene(vec![line(Color::BLACK, vec![])]), 400.0, 200.0);
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let tail = String::from_utf8_lossy(&pdf[pdf.len() - 40..]).into_owned();
        let xref_at: usize = tail
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(pdf[xref_at..].starts_with(b"xref\n"));
        let table = String::from_utf8_lossy(&pdf[xref_at..]).into_owned();
        let lines: Vec<&str> = table.lines().collect();
        let n: usize = lines[1].split(' ').nth(1).unwrap().parse().unwrap();
        assert!(n >= 5);
        for i in 1..n {
            let off: usize = lines[2 + i][..10].parse().unwrap();
            let want = format!("{i} 0 obj");
            assert!(
                pdf[off..].starts_with(want.as_bytes()),
                "object {i} is not at {off}"
            );
        }
        assert!(table.contains("/Size "));
    }

    #[test]
    fn the_page_is_scaled_and_flipped() {
        let pdf = write_page(&scene(vec![]), 400.0, 200.0);
        let t = text(&pdf);
        assert!(t.contains("/MediaBox [0 0 400 200]"));
        // The scene is 200 x 100 points on a 400 x 200 page: scale 2, y down.
        assert!(t.contains("2 0 0 -2 0 200 cm"));
        assert!(t.contains("1 1 1 rg 0 0 200 100 re f"));
    }

    #[test]
    fn strokes_carry_width_caps_joins_and_dashes() {
        let pdf = write_page(
            &scene(vec![line(
                Color {
                    r: 255,
                    g: 0,
                    b: 0,
                    a: 255,
                },
                vec![4.0, 2.0],
            )]),
            200.0,
            100.0,
        );
        let t = text(&pdf);
        assert!(t.contains("1 0 0 RG"));
        assert!(t.contains("1.5 w"));
        assert!(t.contains("1 J 2 j"));
        assert!(t.contains("[4 2] 0 d"));
        assert!(t.contains("0 0 m"));
        assert!(t.contains("10 5.5 l"));
        assert!(t.contains("\nS\n"));
    }

    #[test]
    fn translucent_colours_get_a_graphics_state() {
        let c = Color {
            r: 0,
            g: 0,
            b: 255,
            a: 128,
        };
        let pdf = write_page(&scene(vec![line(c, vec![])]), 200.0, 100.0);
        let t = text(&pdf);
        assert!(t.contains("/ca 0.502"));
        assert!(t.contains("/A1 gs") || t.contains("/A0 gs"));
    }

    #[test]
    fn fill_and_stroke_of_one_opacity_are_one_operator() {
        let item = Item::Path {
            commands: vec![
                PathCommand::MoveTo(p(0.0, 0.0)),
                PathCommand::LineTo(p(10.0, 0.0)),
                PathCommand::LineTo(p(10.0, 10.0)),
                PathCommand::Close,
            ],
            stroke: Some(Stroke {
                color: Color::BLACK,
                width: 1.0,
                dash: vec![],
                cap: LineCap::Butt,
                join: LineJoin::Miter,
            }),
            fill: Some(Color::WHITE),
        };
        let t = text(&write_page(&scene(vec![item]), 200.0, 100.0));
        assert!(t.contains("h\n"));
        assert!(t.contains("\nB\n"));
    }

    #[test]
    fn clips_open_and_close_even_when_the_scene_forgot() {
        let items = vec![
            Item::PushClip(Rect {
                x: 1.0,
                y: 2.0,
                width: 30.0,
                height: 40.0,
            }),
            line(Color::BLACK, vec![]),
        ];
        let t = text(&write_page(&scene(items), 200.0, 100.0));
        assert!(t.contains("1 2 30 40 re W n"));
        let q = t.split_whitespace().filter(|w| *w == "q").count();
        let big_q = t.split_whitespace().filter(|w| *w == "Q").count();
        assert_eq!(q, big_q);
    }

    #[test]
    fn a_picture_is_an_image_object_with_a_soft_mask_when_it_has_alpha() {
        let rgba: Vec<u8> = vec![255, 0, 0, 255, 0, 255, 0, 100, 0, 0, 255, 255, 9, 9, 9, 0];
        let item = Item::Image {
            rect: Rect {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 40.0,
            },
            width: 2,
            height: 2,
            rgba: std::sync::Arc::new(rgba),
        };
        let pdf = write_page(&scene(vec![item]), 200.0, 100.0);
        let t = text(&pdf);
        assert!(t.contains("/Im0 Do"));
        assert!(t.contains("30 0 0 -40 10 60 cm"));
        assert!(t.contains("/Width 2 /Height 2 /ColorSpace /DeviceRGB"));
        assert!(t.contains("/SMask "));
        assert!(t.contains("/DeviceGray"));
        // An opaque picture needs no mask.
        let opaque = Item::Image {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            width: 1,
            height: 1,
            rgba: std::sync::Arc::new(vec![1, 2, 3, 255]),
        };
        let t = text(&write_page(&scene(vec![opaque]), 200.0, 100.0));
        assert!(!t.contains("/SMask"));
    }

    #[test]
    fn a_picture_with_the_wrong_byte_count_is_left_out() {
        let bad = Item::Image {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            width: 2,
            height: 2,
            rgba: std::sync::Arc::new(vec![0; 3]),
        };
        let t = text(&write_page(&scene(vec![bad]), 200.0, 100.0));
        assert!(!t.contains("Do"));
    }
}
