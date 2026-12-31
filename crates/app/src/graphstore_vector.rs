//! A vector picture's items in the companion file, after the `picture` line they belong to:
//! `vector <width> <height>`, one line per item (`path`, `text` with its `run` lines, `clip`,
//! `pop`, `image`), `end`.

use super::{Args, P, R, W, num, quote};
use exodus_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextRun, VAlign,
};
use std::fmt::Write as _;

/// Ceilings no picture the reader makes comes near.
const MAX_ITEMS: usize = 200_000;
const MAX_IMAGE_PIXELS: usize = 1 << 24;

const FAMILIES: [(FontFamily, &str); 4] = [
    (FontFamily::Sans, "sans"),
    (FontFamily::Serif, "serif"),
    (FontFamily::Mono, "mono"),
    (FontFamily::Symbol, "symbol"),
];
const HALIGNS: [(HAlign, &str); 3] = [
    (HAlign::Left, "left"),
    (HAlign::Center, "center"),
    (HAlign::Right, "right"),
];
const VALIGNS: [(VAlign, &str); 4] = [
    (VAlign::Top, "top"),
    (VAlign::Middle, "middle"),
    (VAlign::Baseline, "baseline"),
    (VAlign::Bottom, "bottom"),
];
const SHIFTS: [(Shift, &str); 3] = [
    (Shift::None, "none"),
    (Shift::Super, "super"),
    (Shift::Sub, "sub"),
];
const CAPS: [(LineCap, &str); 3] = [
    (LineCap::Butt, "butt"),
    (LineCap::Round, "round"),
    (LineCap::Square, "square"),
];
const JOINS: [(LineJoin, &str); 3] = [
    (LineJoin::Miter, "miter"),
    (LineJoin::Round, "round"),
    (LineJoin::Bevel, "bevel"),
];

fn name<T: PartialEq>(table: &[(T, &'static str)], v: &T) -> &'static str {
    table.iter().find(|e| e.0 == *v).map_or("", |e| e.1)
}

fn named<T: Copy>(a: &mut Args, table: &[(T, &str)]) -> R<T> {
    let w = a.word()?;
    match table.iter().find(|e| e.1 == w) {
        Some(e) => Ok(e.0),
        None => a.err(&format!("`{w}` is not known")),
    }
}

fn color(c: Color) -> String {
    format!("{} {} {} {}", c.r, c.g, c.b, c.a)
}

fn read_color(a: &mut Args) -> R<Color> {
    Ok(Color {
        r: a.int()?,
        g: a.int()?,
        b: a.int()?,
        a: a.int()?,
    })
}

fn point(p: Point) -> String {
    format!("{} {}", num(p.x), num(p.y))
}

fn read_point(a: &mut Args) -> R<Point> {
    Ok(Point {
        x: a.num()?,
        y: a.num()?,
    })
}

fn rect(r: Rect) -> String {
    [r.x, r.y, r.width, r.height].map(num).join(" ")
}

fn read_rect(a: &mut Args) -> R<Rect> {
    Ok(Rect {
        x: a.num()?,
        y: a.num()?,
        width: a.num()?,
        height: a.num()?,
    })
}

pub(super) fn write(w: &mut W, scene: &Scene) {
    w.open(&format!(
        "vector {} {}",
        num(scene.width),
        num(scene.height)
    ));
    for item in &scene.items {
        match item {
            Item::Path {
                commands,
                stroke,
                fill,
            } => {
                let mut s = "path".to_string();
                match stroke {
                    Some(k) => {
                        let _ = write!(
                            s,
                            " stroke {} {} {} {} {}",
                            color(k.color),
                            num(k.width),
                            name(&CAPS, &k.cap),
                            name(&JOINS, &k.join),
                            k.dash.len()
                        );
                        for d in &k.dash {
                            let _ = write!(s, " {}", num(*d));
                        }
                    }
                    None => s.push_str(" open"),
                }
                match fill {
                    Some(c) => {
                        let _ = write!(s, " fill {}", color(*c));
                    }
                    None => s.push_str(" empty"),
                }
                for c in commands {
                    let _ = match *c {
                        PathCommand::MoveTo(p) => write!(s, " M {}", point(p)),
                        PathCommand::LineTo(p) => write!(s, " L {}", point(p)),
                        PathCommand::CubicTo(a, b, c) => {
                            write!(s, " C {} {} {}", point(a), point(b), point(c))
                        }
                        PathCommand::Close => write!(s, " Z"),
                    };
                }
                w.line(&s);
            }
            Item::Text {
                at,
                runs,
                h,
                v,
                rotation,
            } => {
                w.line(&format!(
                    "text {} {} {} {} {}",
                    point(*at),
                    name(&HALIGNS, h),
                    name(&VALIGNS, v),
                    num(*rotation),
                    runs.len()
                ));
                for r in runs {
                    w.line(&format!(
                        "run {} {} {} {} {} {} {} {}",
                        name(&FAMILIES, &r.family),
                        num(r.size),
                        r.bold,
                        r.italic,
                        r.underline,
                        name(&SHIFTS, &r.shift),
                        color(r.color),
                        quote(&r.text)
                    ));
                }
            }
            Item::PushClip(r) => w.line(&format!("clip {}", rect(*r))),
            Item::PopClip => w.line("pop"),
            Item::Image {
                rect: r,
                width,
                height,
                rgba,
            } => {
                let mut hex = String::with_capacity(rgba.len() * 2);
                for b in rgba.iter() {
                    let _ = write!(hex, "{b:02x}");
                }
                w.line(&format!("image {} {width} {height} {hex}", rect(*r)));
            }
        }
    }
    w.close();
}

fn read_path(a: &mut Args) -> R<Item> {
    let stroke = match a.word()?.as_str() {
        "stroke" => {
            let color = read_color(a)?;
            let width = a.num()?;
            let cap = named(a, &CAPS)?;
            let join = named(a, &JOINS)?;
            let n: usize = a.int()?;
            let mut dash = Vec::new();
            for _ in 0..n {
                dash.push(a.num()?);
            }
            Some(Stroke {
                color,
                width,
                dash,
                cap,
                join,
            })
        }
        _ => None,
    };
    let fill = match a.word()?.as_str() {
        "fill" => Some(read_color(a)?),
        _ => None,
    };
    let mut commands = Vec::new();
    while a.more() {
        commands.push(match a.word()?.as_str() {
            "M" => PathCommand::MoveTo(read_point(a)?),
            "L" => PathCommand::LineTo(read_point(a)?),
            "C" => PathCommand::CubicTo(read_point(a)?, read_point(a)?, read_point(a)?),
            "Z" => PathCommand::Close,
            other => return a.err(&format!("`{other}` is not a path command")),
        });
    }
    Ok(Item::Path {
        commands,
        stroke,
        fill,
    })
}

pub(super) fn read(p: &mut P) -> R<Scene> {
    let mut a = p.take("vector")?;
    let (width, height) = (a.num()?, a.num()?);
    a.done(())?;
    let mut items = Vec::new();
    loop {
        if items.len() > MAX_ITEMS {
            return p.err("a vector picture holds too many items");
        }
        match p.peek() {
            Some("path") => {
                let mut a = p.take("path")?;
                let item = read_path(&mut a)?;
                items.push(a.done(item)?);
            }
            Some("text") => {
                let mut a = p.take("text")?;
                let at = read_point(&mut a)?;
                let h = named(&mut a, &HALIGNS)?;
                let v = named(&mut a, &VALIGNS)?;
                let rotation = a.num()?;
                let n: usize = a.int()?;
                a.done(())?;
                let mut runs = Vec::new();
                for _ in 0..n {
                    let mut a = p.take("run")?;
                    let family = named(&mut a, &FAMILIES)?;
                    let size = a.num()?;
                    let (bold, italic, underline) = (a.boolean()?, a.boolean()?, a.boolean()?);
                    let shift = named(&mut a, &SHIFTS)?;
                    let color = read_color(&mut a)?;
                    let text = a.string()?;
                    runs.push(a.done(TextRun {
                        text,
                        family,
                        size,
                        bold,
                        italic,
                        underline,
                        shift,
                        color,
                    })?);
                }
                items.push(Item::Text {
                    at,
                    runs,
                    h,
                    v,
                    rotation,
                });
            }
            Some("clip") => {
                let mut a = p.take("clip")?;
                let r = read_rect(&mut a)?;
                items.push(a.done(Item::PushClip(r))?);
            }
            Some("pop") => {
                p.take("pop")?.done(())?;
                items.push(Item::PopClip);
            }
            Some("image") => {
                let mut a = p.take("image")?;
                let rect = read_rect(&mut a)?;
                let (width, height): (u32, u32) = (a.int()?, a.int()?);
                let hex = a.word()?;
                let want = (width as usize)
                    .checked_mul(height as usize)
                    .filter(|&n| n <= MAX_IMAGE_PIXELS)
                    .map(|n| n * 4);
                if want.is_none_or(|n| hex.len() != 2 * n) {
                    return a.err("an image's pixels do not fit its size");
                }
                let rgba: Option<Vec<u8>> = hex
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| {
                        std::str::from_utf8(p)
                            .ok()
                            .and_then(|t| u8::from_str_radix(t, 16).ok())
                    })
                    .collect();
                let Some(rgba) = rgba else {
                    return a.err("an image's pixels are not hex digits");
                };
                items.push(a.done(Item::Image {
                    rect,
                    width,
                    height,
                    rgba: std::sync::Arc::new(rgba),
                })?);
            }
            _ => break,
        }
    }
    p.take("end")?.done(())?;
    Ok(Scene {
        width,
        height,
        background: None,
        items,
    })
}
