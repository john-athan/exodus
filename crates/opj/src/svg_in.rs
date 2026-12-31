//! The SVG that MathJax writes for a formula, which a `LaTeX` object stores beside its source:
//! glyph outlines in `<defs>`, placed by `<use>` in groups with transforms, and rules as
//! `<rect>`. Anything else is named, not guessed.

use std::collections::{BTreeSet, HashMap};

use exodus_scene::{Color, Item, PathCommand, Point, Scene};

const MAX_ITEMS: usize = 20_000;
const MAX_COMMANDS: usize = 500_000;
const MAX_DEPTH: usize = 64;

/// `x' = a x + c y + e`, `y' = b x + d y + f`, as SVG's `matrix(a b c d e f)`.
type Matrix = [f64; 6];

/// `inner` first, then `outer`.
fn chain(outer: Matrix, inner: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = outer;
    let [g, h, i, j, k, l] = inner;
    [
        a * g + c * h,
        b * g + d * h,
        a * i + c * j,
        b * i + d * j,
        a * k + c * l + e,
        b * k + d * l + f,
    ]
}

fn numbers(s: &str) -> Vec<f64> {
    s.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|x| x.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect()
}

fn transform(s: &str) -> Matrix {
    let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    for part in s.split_terminator(')') {
        let Some((name, args)) = part.split_once('(') else {
            continue;
        };
        let v = numbers(args);
        let t = match (name.trim_matches([' ', ',']), v.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => [a, b, c, d, e, f],
            ("translate", &[x]) => [1.0, 0.0, 0.0, 1.0, x, 0.0],
            ("translate", &[x, y]) => [1.0, 0.0, 0.0, 1.0, x, y],
            ("scale", &[s]) => [s, 0.0, 0.0, s, 0.0, 0.0],
            ("scale", &[x, y]) => [x, 0.0, 0.0, y, 0.0, 0.0],
            _ => continue,
        };
        m = chain(m, t);
    }
    m
}

/// A path's data as commands in its own units; arcs are refused.
fn path(d: &str) -> Result<Vec<PathCommand>, &'static str> {
    let mut out = Vec::new();
    let b = d.as_bytes();
    let mut i = 0;
    let mut command = b' ';
    let p = |x: f64, y: f64| Point { x, y };
    let (mut at, mut start) = (p(0.0, 0.0), p(0.0, 0.0));
    // The last control point of a cubic and of a quadratic, for the smooth forms.
    let (mut cubic, mut quad): (Option<Point>, Option<Point>) = (None, None);
    let skip = |i: &mut usize| {
        while b
            .get(*i)
            .is_some_and(|c| matches!(c, b' ' | b',' | b'\n' | b'\t' | b'\r'))
        {
            *i += 1;
        }
    };
    let number = |i: &mut usize| -> Result<f64, &'static str> {
        skip(i);
        let from = *i;
        if b.get(*i).is_some_and(|c| matches!(c, b'+' | b'-')) {
            *i += 1;
        }
        let mut dot = false;
        while b.get(*i).is_some_and(|&c| {
            let take = c.is_ascii_digit() || (c == b'.' && !dot);
            dot |= c == b'.';
            take
        }) {
            *i += 1;
        }
        if b.get(*i).is_some_and(|c| matches!(c, b'e' | b'E')) {
            *i += 2;
            while b.get(*i).is_some_and(u8::is_ascii_digit) {
                *i += 1;
            }
        }
        d.get(from..*i)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or("a path holds something that is not a number")
    };
    loop {
        skip(&mut i);
        let Some(&c) = b.get(i) else {
            return Ok(out);
        };
        if c.is_ascii_alphabetic() {
            command = c;
            i += 1;
        }
        if out.len() >= MAX_COMMANDS {
            return Err("a path is too long");
        }
        let rel = command.is_ascii_lowercase();
        let origin = if rel { at } else { p(0.0, 0.0) };
        let pair = |i: &mut usize| -> Result<Point, &'static str> {
            let x = number(i)?;
            let y = number(i)?;
            Ok(p(x + origin.x, y + origin.y))
        };
        let mirror =
            |c: Option<Point>, at: Point| c.map_or(at, |c| p(2.0 * at.x - c.x, 2.0 * at.y - c.y));
        let (mut next_cubic, mut next_quad) = (None, None);
        match command.to_ascii_uppercase() {
            b'M' => {
                at = pair(&mut i)?;
                start = at;
                out.push(PathCommand::MoveTo(at));
                // Further pairs are lines.
                command = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                at = pair(&mut i)?;
                out.push(PathCommand::LineTo(at));
            }
            b'H' => {
                at.x = number(&mut i)? + if rel { at.x } else { 0.0 };
                out.push(PathCommand::LineTo(at));
            }
            b'V' => {
                at.y = number(&mut i)? + if rel { at.y } else { 0.0 };
                out.push(PathCommand::LineTo(at));
            }
            k @ (b'C' | b'S') => {
                let first = if k == b'C' {
                    pair(&mut i)?
                } else {
                    mirror(cubic, at)
                };
                let second = pair(&mut i)?;
                at = pair(&mut i)?;
                next_cubic = Some(second);
                out.push(PathCommand::CubicTo(first, second, at));
            }
            k @ (b'Q' | b'T') => {
                let c = if k == b'Q' {
                    pair(&mut i)?
                } else {
                    mirror(quad, at)
                };
                let end = pair(&mut i)?;
                let third =
                    |a: Point| p(a.x + 2.0 / 3.0 * (c.x - a.x), a.y + 2.0 / 3.0 * (c.y - a.y));
                out.push(PathCommand::CubicTo(third(at), third(end), end));
                at = end;
                next_quad = Some(c);
            }
            b'Z' => {
                at = start;
                out.push(PathCommand::Close);
                command = b' ';
            }
            _ => return Err("a path holds a command that is not read"),
        }
        (cubic, quad) = (next_cubic, next_quad);
    }
}

struct Tag<'a> {
    name: &'a str,
    attrs: HashMap<&'a str, &'a str>,
    closing: bool,
    empty: bool,
}

/// The next element tag at or after `at`. MathJax quotes every attribute and writes `>` in
/// none of them but `data-latex`, so quotes are followed.
fn tag<'a>(s: &'a str, at: &mut usize) -> Option<Tag<'a>> {
    let from = *at + s.get(*at..)?.find('<')? + 1;
    let mut quote = None;
    let end = from
        + s[from..].bytes().position(|c| match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                false
            }
            None => {
                if matches!(c, b'"' | b'\'') {
                    quote = Some(c);
                }
                c == b'>'
            }
        })?;
    *at = end + 1;
    let mut body = &s[from..end];
    let closing = body.starts_with('/');
    body = body.trim_start_matches('/');
    let empty = body.ends_with('/');
    body = body.trim_end_matches('/');
    let split = body
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(body.len());
    let (name, mut rest) = body.split_at(split);
    let mut attrs = HashMap::new();
    while let Some((key, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let Some(q) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            break;
        };
        let Some((value, left)) = after[1..].split_once(q) else {
            break;
        };
        attrs.insert(key.trim(), value);
        rest = left;
    }
    Some(Tag {
        name,
        attrs,
        closing,
        empty,
    })
}

/// The formula as a scene in the units of its `viewBox`, drawn in `ink`.
pub(crate) fn read(svg: &[u8], ink: Color) -> Result<(Scene, Vec<String>), String> {
    let s = std::str::from_utf8(svg).map_err(|_| "its SVG is not text")?;
    let mut at = 0;
    let root = tag(s, &mut at).ok_or("its SVG is empty")?;
    let view = root.attrs.get("viewBox").map(|v| numbers(v));
    let Some(&[x, y, width, height]) = view.as_deref() else {
        return Err("its SVG has no view box".into());
    };
    if root.name != "svg" || !(width > 0.0 && height > 0.0) {
        return Err("its SVG has no size".into());
    }
    let mut glyphs: HashMap<&str, Vec<PathCommand>> = HashMap::new();
    let mut stack: Vec<Matrix> = vec![[1.0, 0.0, 0.0, 1.0, -x, -y]];
    let mut items = Vec::new();
    let mut commands_total = 0usize;
    let mut missed = BTreeSet::new();
    while let Some(t) = tag(s, &mut at) {
        if t.closing {
            if matches!(t.name, "g" | "svg") && stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        let a = |k: &str| t.attrs.get(k).copied();
        let n = |k: &str| {
            a(k).and_then(|v| numbers(v).first().copied())
                .unwrap_or(0.0)
        };
        let mut m = stack
            .last()
            .copied()
            .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        if let Some(t) = a("transform") {
            m = chain(m, transform(t));
        }
        let drawn = match t.name {
            "g" => {
                if !t.empty {
                    if stack.len() >= MAX_DEPTH {
                        return Err("its SVG is nested too deeply".into());
                    }
                    stack.push(m);
                }
                None
            }
            "defs" => None,
            "path" => {
                let d = path(a("d").unwrap_or_default())?;
                match a("id") {
                    Some(id) => {
                        commands_total += d.len();
                        glyphs.insert(id, d);
                        None
                    }
                    None => Some(d),
                }
            }
            "use" => {
                let id = a("xlink:href").or_else(|| a("href")).unwrap_or_default();
                m = chain(m, [1.0, 0.0, 0.0, 1.0, n("x"), n("y")]);
                let glyph = glyphs.get(id.trim_start_matches('#'));
                if glyph.is_none() {
                    missed.insert("a glyph the picture does not hold".to_string());
                }
                glyph.cloned()
            }
            "rect" => {
                let (x, y, w, h) = (n("x"), n("y"), n("width"), n("height"));
                let p = |x, y| Point { x, y };
                (w > 0.0 && h > 0.0).then(|| {
                    vec![
                        PathCommand::MoveTo(p(x, y)),
                        PathCommand::LineTo(p(x + w, y)),
                        PathCommand::LineTo(p(x + w, y + h)),
                        PathCommand::LineTo(p(x, y + h)),
                        PathCommand::Close,
                    ]
                })
            }
            other => {
                missed.insert(format!("SVG element <{other}>"));
                None
            }
        };
        let Some(d) = drawn else {
            continue;
        };
        commands_total += d.len();
        if items.len() >= MAX_ITEMS || commands_total > MAX_COMMANDS {
            return Err("its SVG draws too much".into());
        }
        let map = |p: Point| Point {
            x: m[0] * p.x + m[2] * p.y + m[4],
            y: m[1] * p.x + m[3] * p.y + m[5],
        };
        items.push(Item::Path {
            commands: d
                .into_iter()
                .map(|c| match c {
                    PathCommand::MoveTo(p) => PathCommand::MoveTo(map(p)),
                    PathCommand::LineTo(p) => PathCommand::LineTo(map(p)),
                    PathCommand::CubicTo(a, b, c) => PathCommand::CubicTo(map(a), map(b), map(c)),
                    PathCommand::Close => PathCommand::Close,
                })
                .collect(),
            stroke: None,
            fill: Some(ink),
        });
    }
    if items.is_empty() {
        return Err("its SVG draws nothing".into());
    }
    let scene = Scene {
        width,
        height,
        background: None,
        items,
    };
    Ok((scene, missed.into_iter().collect()))
}

/// The paths of `scene` turned by `angle` radians, clockwise on the page, in a frame that
/// holds them: `21966320__ProteinDenat_Analysis` Graph3 stores 3 pi / 2 for the y title, which
/// reads from the bottom up in Origin's preview.
pub(crate) fn turned(mut scene: Scene, angle: f64) -> Scene {
    let (sin, cos) = angle.sin_cos();
    let turn = |x: f64, y: f64| (x * cos - y * sin, x * sin + y * cos);
    let (w, h) = (scene.width, scene.height);
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| turn(x, y));
    let low = |v: fn(&(f64, f64)) -> f64| corners.iter().map(v).fold(f64::MAX, f64::min);
    let high = |v: fn(&(f64, f64)) -> f64| corners.iter().map(v).fold(f64::MIN, f64::max);
    let (x0, y0) = (low(|c| c.0), low(|c| c.1));
    (scene.width, scene.height) = (high(|c| c.0) - x0, high(|c| c.1) - y0);
    let map = |p: Point| {
        let (x, y) = turn(p.x, p.y);
        Point {
            x: x - x0,
            y: y - y0,
        }
    };
    for item in &mut scene.items {
        if let Item::Path { commands, .. } = item {
            for c in commands {
                *c = match *c {
                    PathCommand::MoveTo(p) => PathCommand::MoveTo(map(p)),
                    PathCommand::LineTo(p) => PathCommand::LineTo(map(p)),
                    PathCommand::CubicTo(a, b, c) => PathCommand::CubicTo(map(a), map(b), map(c)),
                    PathCommand::Close => PathCommand::Close,
                };
            }
        }
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_are_placed_by_their_groups() {
        let svg = br##"<svg viewBox="0 -10 20 10"><defs><path id="a" d="M0 0H4V-4Z"></path></defs>
<g transform="scale(1,-1)"><g transform="translate(2,0)"><use xlink:href="#a"></use></g></g>
<rect width="3" height="1" x="1" y="-8"></rect><text>x</text></svg>"##;
        let (scene, missed) = read(svg, Color::BLACK).unwrap();
        assert_eq!(
            (scene.width, scene.height, scene.items.len()),
            (20.0, 10.0, 2)
        );
        assert_eq!(missed, ["SVG element <text>"]);
        let Item::Path { commands, .. } = &scene.items[0] else {
            panic!();
        };
        assert_eq!(commands[0], PathCommand::MoveTo(Point { x: 2.0, y: 10.0 }));
        for n in 0..svg.len() {
            let _ = read(&svg[..n], Color::BLACK);
        }
        assert!(path("M0 0A1 1 0 0 0 1 1").is_err());
    }
}
