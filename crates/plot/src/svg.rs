//! SVG writer. Same scene, same bytes: fixed number format, fixed attribute order, no locale.

use ordinate_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, SHIFT_SCALE, Scene, Shift,
    TextRun, VAlign,
};
use std::fmt::Write;

/// At most three decimals, trailing zeros trimmed, `-0` written as `0`.
pub fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let mut s = format!("{v:.3}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}

fn color(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn opacity(a: u8) -> Option<String> {
    (a != 255).then(|| num(f64::from(a) / 255.0))
}

/// Escapes text for element content and attribute values; control characters are dropped.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

fn family(f: FontFamily) -> &'static str {
    match f {
        FontFamily::Sans => "Helvetica, Arial, sans-serif",
        FontFamily::Serif => "Times New Roman, Times, serif",
        FontFamily::Mono => "Menlo, Consolas, monospace",
        FontFamily::Symbol => "Symbol, Times New Roman, serif",
    }
}

fn write_path(out: &mut String, commands: &[PathCommand]) {
    for c in commands {
        match c {
            PathCommand::MoveTo(p) => {
                let _ = write!(out, "M{} {}", num(p.x), num(p.y));
            }
            PathCommand::LineTo(p) => {
                let _ = write!(out, "L{} {}", num(p.x), num(p.y));
            }
            PathCommand::CubicTo(a, b, p) => {
                let _ = write!(
                    out,
                    "C{} {} {} {} {} {}",
                    num(a.x),
                    num(a.y),
                    num(b.x),
                    num(b.y),
                    num(p.x),
                    num(p.y)
                );
            }
            PathCommand::Close => out.push('Z'),
        }
    }
}

fn write_text(
    out: &mut String,
    at: ordinate_scene::Point,
    runs: &[TextRun],
    h: HAlign,
    v: VAlign,
    rotation: f64,
) {
    if runs.iter().all(|r| r.text.is_empty()) {
        return;
    }
    let size = runs
        .iter()
        .filter(|r| r.shift == Shift::None)
        .map(|r| r.size)
        .fold(0.0_f64, f64::max);
    let size = if size > 0.0 {
        size
    } else {
        runs.iter().map(|r| r.size).fold(0.0_f64, f64::max)
    };
    // Nominal ascent 0.75 and descent 0.25 of the size, the same as `ApproxMetrics`.
    let valign = match v {
        VAlign::Top => 0.75 * size,
        VAlign::Middle => 0.25 * size,
        VAlign::Baseline => 0.0,
        VAlign::Bottom => -0.25 * size,
    };
    let _ = write!(out, "<text x=\"{}\" y=\"{}\"", num(at.x), num(at.y));
    match h {
        HAlign::Left => {}
        HAlign::Center => out.push_str(" text-anchor=\"middle\""),
        HAlign::Right => out.push_str(" text-anchor=\"end\""),
    }
    if rotation != 0.0 {
        let _ = write!(
            out,
            " transform=\"rotate({} {} {})\"",
            num(-rotation),
            num(at.x),
            num(at.y)
        );
    }
    out.push('>');
    let mut current = 0.0;
    for r in runs {
        let target = valign
            + match r.shift {
                Shift::None => 0.0,
                Shift::Super => -0.38 * r.size,
                Shift::Sub => 0.16 * r.size,
            };
        let dy = target - current;
        current = target;
        out.push_str("<tspan");
        if num(dy) != "0" {
            let _ = write!(out, " dy=\"{}\"", num(dy));
        }
        let fs = match r.shift {
            Shift::None => r.size,
            _ => r.size * SHIFT_SCALE,
        };
        let _ = write!(
            out,
            " font-family=\"{}\" font-size=\"{}\"",
            family(r.family),
            num(fs)
        );
        if r.bold {
            out.push_str(" font-weight=\"bold\"");
        }
        if r.italic {
            out.push_str(" font-style=\"italic\"");
        }
        if r.underline {
            out.push_str(" text-decoration=\"underline\"");
        }
        let _ = write!(out, " fill=\"{}\"", color(r.color));
        if let Some(o) = opacity(r.color.a) {
            let _ = write!(out, " fill-opacity=\"{o}\"");
        }
        let _ = write!(out, ">{}</tspan>", escape(&r.text));
    }
    out.push_str("</text>\n");
}

/// The scene as a standalone SVG document.
pub fn to_svg(scene: &Scene) -> String {
    let (w, h) = (num(scene.width), num(scene.height));
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">"
    );
    if let Some(bg) = scene.background {
        let _ = write!(
            out,
            "<rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"{}\"",
            color(bg)
        );
        if let Some(o) = opacity(bg.a) {
            let _ = write!(out, " fill-opacity=\"{o}\"");
        }
        out.push_str("/>\n");
    }
    let mut open = 0usize;
    let mut clip_id = 0usize;
    for item in &scene.items {
        match item {
            Item::Path {
                commands,
                stroke,
                fill,
            } => {
                if commands.is_empty() || (stroke.is_none() && fill.is_none()) {
                    continue;
                }
                out.push_str("<path d=\"");
                write_path(&mut out, commands);
                out.push('"');
                match fill {
                    Some(c) => {
                        let _ = write!(out, " fill=\"{}\"", color(*c));
                        if let Some(o) = opacity(c.a) {
                            let _ = write!(out, " fill-opacity=\"{o}\"");
                        }
                    }
                    None => out.push_str(" fill=\"none\""),
                }
                if let Some(s) = stroke {
                    let _ = write!(out, " stroke=\"{}\"", color(s.color));
                    if let Some(o) = opacity(s.color.a) {
                        let _ = write!(out, " stroke-opacity=\"{o}\"");
                    }
                    let _ = write!(out, " stroke-width=\"{}\"", num(s.width));
                    if !s.dash.is_empty() {
                        let d: Vec<String> = s.dash.iter().map(|v| num(*v)).collect();
                        let _ = write!(out, " stroke-dasharray=\"{}\"", d.join(" "));
                    }
                    match s.cap {
                        LineCap::Butt => {}
                        LineCap::Round => out.push_str(" stroke-linecap=\"round\""),
                        LineCap::Square => out.push_str(" stroke-linecap=\"square\""),
                    }
                    match s.join {
                        LineJoin::Miter => {}
                        LineJoin::Round => out.push_str(" stroke-linejoin=\"round\""),
                        LineJoin::Bevel => out.push_str(" stroke-linejoin=\"bevel\""),
                    }
                }
                out.push_str("/>\n");
            }
            Item::Text {
                at,
                runs,
                h,
                v,
                rotation,
            } => write_text(&mut out, *at, runs, *h, *v, *rotation),
            Item::PushClip(r) => {
                let _ = writeln!(
                    out,
                    "<clipPath id=\"clip{clip_id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
                    num(r.x),
                    num(r.y),
                    num(r.width),
                    num(r.height)
                );
                let _ = writeln!(out, "<g clip-path=\"url(#clip{clip_id})\">");
                clip_id += 1;
                open += 1;
            }
            Item::PopClip => {
                if open > 0 {
                    out.push_str("</g>\n");
                    open -= 1;
                }
            }
            Item::Image {
                rect,
                width,
                height,
                rgba,
            } => {
                let Some(png) = png_stored(*width, *height, rgba) else {
                    continue;
                };
                let _ = writeln!(
                    out,
                    "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"data:image/png;base64,{}\"/>",
                    num(rect.x),
                    num(rect.y),
                    num(rect.width),
                    num(rect.height),
                    base64(&png)
                );
            }
        }
    }
    for _ in 0..open {
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    out
}

/// A PNG of 8-bit RGBA pixels with the image data in stored (uncompressed) DEFLATE blocks:
/// larger than a compressed one, but exact and short to write. `None` when `rgba` is not
/// `4 * width * height` bytes or a size is zero.
fn png_stored(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let row = (width as usize).checked_mul(4)?;
    if width == 0 || height == 0 || row.checked_mul(height as usize)? != rgba.len() {
        return None;
    }
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    for line in rgba.chunks_exact(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(0xFFFF).peekable();
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let n = b.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + u32::from(v)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    for (ty, data) in [(b"IHDR", &ihdr[..]), (b"IDAT", &z[..]), (b"IEND", &[][..])] {
        png.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
        let start = png.len();
        png.extend_from_slice(ty);
        png.extend_from_slice(data);
        let crc = crc32(&png[start..]);
        png.extend_from_slice(&crc.to_be_bytes());
    }
    Some(png)
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= c.len() {
                out.push(char::from(T[(n >> shift) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_png_data_uris() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        let px = [255, 0, 0, 255, 0, 0, 255, 128];
        let png = png_stored(2, 1, &px).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.ends_with(&[0xAE, 0x42, 0x60, 0x82]));
        assert_eq!(png_stored(2, 2, &px), None);
        assert_eq!(png_stored(0, 1, &[]), None);
        let scene = Scene {
            width: 10.0,
            height: 10.0,
            background: None,
            items: vec![Item::Image {
                rect: ordinate_scene::Rect {
                    x: 1.0,
                    y: 2.0,
                    width: 3.0,
                    height: 4.0,
                },
                width: 2,
                height: 1,
                rgba: std::sync::Arc::new(px.to_vec()),
            }],
        };
        let svg = to_svg(&scene);
        assert!(svg.contains("<image x=\"1\" y=\"2\" width=\"3\" height=\"4\""));
        assert!(svg.contains("href=\"data:image/png;base64,iVBORw0KGgo"));
    }

    #[test]
    fn numbers_are_trimmed_and_unsigned_zero() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.5), "1.5");
        assert_eq!(num(0.12345), "0.123");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(100.0), "100");
        assert_eq!(num(-2.50), "-2.5");
        assert_eq!(num(f64::NAN), "0");
    }

    #[test]
    fn escaping() {
        assert_eq!(escape("a<b & \"c\"\u{1}"), "a&lt;b &amp; &quot;c&quot;");
    }
}
