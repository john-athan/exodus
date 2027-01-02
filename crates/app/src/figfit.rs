//! Room for the texts of figures made here: where a legend goes inside its frame, how large it
//! is drawn, and where the texts of a laid out figure end. Only figures and edits made in
//! Exodus use this; the legends a file stores are drawn as they are.

use crate::paint::sans;
use crate::panels::points;
use exodus_model::{Graph, Layer, Plot, Project, Rect, Scale, TextLabel};
use exodus_plot::{ProjectData, layout_with_warnings};
use exodus_scene::{HAlign, Item, Shift, TextMetrics, VAlign};

/// The sizes `exodus-plot` draws at when a graph stores none.
pub const LEGEND_SIZE: f64 = 10.0;
pub const TEXT_SIZE: f64 = 12.0;
pub const TITLE_SIZE: f64 = 12.0;
pub const LABEL_SIZE: f64 = 10.0;

/// The width of a line of rich text, near enough: escapes are left out.
pub fn text_width(metrics: &dyn TextMetrics, text: &str, size: f64) -> f64 {
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        // `\b(x)`, `\+(2)`, `\f:Arial(x)`: the escape goes, what it holds stays.
        if c == '\\' && chars.peek().is_some_and(|&n| n != '\\') {
            let mut skipped = String::new();
            while let Some(&n) = chars.peek() {
                chars.next();
                if n == '(' {
                    break;
                }
                skipped.push(n);
                if skipped.len() > 24 {
                    break;
                }
            }
            continue;
        }
        if c != ')' {
            plain.push(c);
        }
    }
    metrics.width(&sans(&plain, size, false, exodus_scene::Color::BLACK))
}

/// The name `%(n)` stands for: the column's comments, else long name, else short name.
fn name_of(p: &Project, plot: &Plot) -> String {
    let first = |s: &str| s.lines().next().unwrap_or("").trim().to_string();
    let c = p.root.find_column(&plot.y);
    c.map(|c| first(&c.comments))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            c.map(|c| first(&c.long_name))
                .filter(|s: &String| !s.is_empty())
        })
        .unwrap_or_else(|| plot.y.column.clone())
}

/// A legend line: how many samples it draws and its words.
struct Line {
    samples: usize,
    words: String,
}

fn lines(p: &Project, g: &Graph, li: usize, text: &str) -> Vec<Line> {
    let layer = &g.layers[li];
    if text.trim().is_empty() {
        return layer
            .plots
            .iter()
            .map(|pl| Line {
                samples: 1,
                words: name_of(p, pl),
            })
            .collect();
    }
    text.split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut samples = 0;
            let mut words = String::new();
            let mut rest = l;
            loop {
                let at = ["\\l(", "\\L(", "%("]
                    .iter()
                    .filter_map(|m| rest.find(m).map(|i| (i, *m)))
                    .min();
                let Some((i, lead)) = at else { break };
                let Some(close) = rest[i + lead.len()..].find(')') else {
                    break;
                };
                words.push_str(&rest[..i]);
                let body = &rest[i + lead.len()..i + lead.len() + close];
                if lead == "%(" {
                    let r = body.split(',').next().unwrap_or("").trim();
                    let (l, n) = match r.split_once('.') {
                        Some((l, n)) => (
                            l.parse::<usize>().ok().and_then(|l| l.checked_sub(1)),
                            n.parse::<usize>().ok(),
                        ),
                        None => (Some(li), r.parse().ok()),
                    };
                    if let Some(pl) = l
                        .and_then(|l| g.layers.get(l))
                        .zip(n.and_then(|n| n.checked_sub(1)))
                        .and_then(|(l, k)| l.plots.get(k))
                    {
                        words.push_str(&name_of(p, pl));
                    }
                } else {
                    samples += 1;
                }
                rest = &rest[i + lead.len() + close + 1..];
            }
            words.push_str(rest);
            Line {
                samples,
                words: words.trim().to_string(),
            }
        })
        .collect()
}

/// The width of the samples in front of a line, and the room a line takes besides its words:
/// the same sizes the plot crate draws a legend with.
fn sample_width(layer: &Layer, t: &TextLabel, size: f64, samples: usize) -> f64 {
    let factor = if t.sample_length > 0.0 {
        t.sample_length
    } else {
        1.0
    };
    // A stored line width draws the samples with square ends.
    let ends = if t.sample_width > 0.0 {
        let widest = layer.plots.iter().map(|p| match p.style.line_width {
            w if w > 0.0 => w,
            _ => 1.0,
        });
        widest.fold(0.0, f64::max) * t.sample_width
    } else {
        0.0
    };
    samples as f64 * (2.0 * size * factor + ends + 0.5 * size)
        + samples.saturating_sub(1) as f64 * 0.6 * size
}

/// The size of the box of the legend of layer `li` at font size `size`.
pub fn legend_box(
    p: &Project,
    g: &Graph,
    li: usize,
    size: f64,
    metrics: &dyn TextMetrics,
) -> Option<(f64, f64)> {
    let t = g.layers.get(li)?.legend.as_ref()?;
    let lines = lines(p, g, li, &t.text);
    let width = lines
        .iter()
        .map(|l| {
            sample_width(&g.layers[li], t, size, l.samples) + text_width(metrics, &l.words, size)
        })
        .fold(0.0_f64, f64::max);
    Some((
        width + 0.5 * size,
        0.5 * size + 1.2 * size * lines.len() as f64,
    ))
}

/// `name` cut in the middle until it is at most `max` wide; the end, which tells names that
/// begin alike apart, keeps the larger half.
pub fn cut_middle(metrics: &dyn TextMetrics, name: &str, size: f64, max: f64) -> String {
    if text_width(metrics, name, size) <= max {
        return name.to_string();
    }
    let c: Vec<char> = name.chars().collect();
    let mut keep = c.len().saturating_sub(1);
    loop {
        let head = keep / 2;
        let tail = keep - head;
        let out: String = c[..head]
            .iter()
            .chain(['\u{2026}'].iter())
            .chain(&c[c.len() - tail..])
            .collect();
        if keep <= 4 || text_width(metrics, &out, size) <= max {
            return out;
        }
        keep -= 1;
    }
}

/// The legend text with every name too wide for `max` written out cut in the middle.
fn cut_legend(
    p: &Project,
    g: &Graph,
    li: usize,
    size: f64,
    max: f64,
    metrics: &dyn TextMetrics,
) -> Option<String> {
    let t = g.layers.get(li)?.legend.as_ref()?;
    let whole: Vec<String> = if t.text.trim().is_empty() {
        (1..=g.layers[li].plots.len())
            .map(|n| format!("\\l({n}) %({n})"))
            .collect()
    } else {
        t.text
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect()
    };
    let out: Vec<String> = whole
        .iter()
        .map(|raw| {
            let Some(line) = lines(p, g, li, raw).into_iter().next() else {
                return raw.clone();
            };
            let room = max - 0.5 * size - sample_width(&g.layers[li], t, size, line.samples);
            if line.words.is_empty() || text_width(metrics, &line.words, size) <= room {
                return raw.clone();
            }
            // The samples stay; the words are written out.
            let mut kept = String::new();
            let mut rest = raw.as_str();
            while let Some(i) = rest.find("\\l(").or_else(|| rest.find("\\L(")) {
                let Some(close) = rest[i..].find(')') else {
                    break;
                };
                kept.push_str(&rest[i..i + close + 1]);
                kept.push(' ');
                rest = &rest[i + close + 1..];
            }
            kept + &cut_middle(metrics, &line.words, size, room)
        })
        .collect();
    Some(out.join("\r\n"))
}

/// Where value `v` lies on an axis, as a fraction from its start.
fn along(v: f64, from: f64, to: f64, scale: Scale) -> Option<f64> {
    let f = |v: f64| match scale {
        Scale::Linear => Some(v),
        _ => (v > 0.0).then(|| v.ln()),
    };
    let (v, a, b) = (f(v)?, f(from)?, f(to)?);
    (a != b).then_some((v - a) / (b - a))
}

/// Page points the curves of layer `l` pass through, the gaps between samples filled in.
fn curve(p: &Project, l: &Layer, out: &mut Vec<(f64, f64)>) {
    let f = l.frame;
    for plot in &l.plots {
        let pts: Vec<(f64, f64)> = points(p, plot)
            .into_iter()
            .filter_map(|(x, y)| {
                Some((
                    f.x + along(x, l.x.from, l.x.to, l.x.scale)? * f.width,
                    f.y + f.height - along(y, l.y.from, l.y.to, l.y.scale)? * f.height,
                ))
            })
            .collect();
        let step = pts.len() / 2000 + 1;
        let mut last: Option<(f64, f64)> = None;
        for &q in pts.iter().step_by(step) {
            if let Some(a) = last {
                let n = (((q.0 - a.0).abs().max((q.1 - a.1).abs()) / 6.0) as usize).min(60);
                out.extend((1..n).map(|k| {
                    let t = k as f64 / n as f64;
                    (a.0 + (q.0 - a.0) * t, a.1 + (q.1 - a.1) * t)
                }));
            }
            out.push(q);
            last = Some(q);
        }
    }
}

fn overlap(a: Rect, b: Rect) -> f64 {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0)
}

/// Puts the legend of layer `li` inside its frame, in the corner the curves, insets and texts
/// leave freest. A legend too large for the frame is set in smaller text, and only then are
/// its names cut, in the middle. With `if_cut` a legend that fits on the page stays put.
pub fn place_legend(
    p: &Project,
    g: &mut Graph,
    li: usize,
    metrics: &dyn TextMetrics,
    if_cut: bool,
) {
    let Some(t) = g.layers.get(li).and_then(|l| l.legend.clone()) else {
        return;
    };
    let f = g.layers[li].frame;
    let base = if t.size > 0.0 { t.size } else { LEGEND_SIZE };
    if if_cut && let Some((w, h)) = legend_box(p, g, li, base, metrics) {
        let (x, y) = (f.x + t.x * f.width, f.y + t.y * f.height);
        if x >= 0.0 && y >= 0.0 && x + w <= g.width - 2.0 && y + h <= g.height - 2.0 {
            return;
        }
    }
    let margin = f.width.min(f.height) * 0.02;
    let room = (f.width - 2.0 * margin, f.height - 2.0 * margin);
    let floor = (base * 0.55).max(4.0).min(base);
    let mut size = base;
    let fits = |g: &Graph, size: f64| {
        legend_box(p, g, li, size, metrics).is_some_and(|(w, h)| w <= room.0 && h <= room.1)
    };
    // A little smaller first; names are cut only when that does not do.
    while !fits(g, size) && size > base * 0.8 {
        size = (size - base * 0.05).max(base * 0.8);
    }
    let too_tall =
        |g: &Graph, size: f64| legend_box(p, g, li, size, metrics).is_some_and(|(_, h)| h > room.1);
    while too_tall(g, size) && size > floor {
        size = (size * 0.92).max(floor);
    }
    if !fits(g, size)
        && let Some(text) = cut_legend(p, g, li, size, room.0, metrics)
        && let Some(legend) = g.layers[li].legend.as_mut()
    {
        legend.text = text;
    }
    let Some((w, h)) = legend_box(p, g, li, size, metrics) else {
        return;
    };
    let mut ink = Vec::new();
    let mut boxes = Vec::new();
    for (i, l) in g.layers.iter().enumerate() {
        if overlap(l.frame, f) <= 0.0 {
            continue;
        }
        curve(p, l, &mut ink);
        // An inset drawn on this layer.
        if i != li && l.frame.width < f.width * 0.9 {
            boxes.push(l.frame);
        }
        for text in &l.texts {
            let s = if text.size > 0.0 {
                text.size
            } else {
                TEXT_SIZE
            };
            boxes.push(Rect {
                x: l.frame.x + text.x * l.frame.width,
                y: l.frame.y + text.y * l.frame.height,
                width: text_width(metrics, &text.text, s),
                height: s * 1.2,
            });
        }
    }
    let (left, right) = (f.x + margin, f.x + f.width - margin - w);
    let (top, bottom) = (f.y + margin, f.y + f.height - margin - h);
    let cost = |&(x, y): &(f64, f64)| {
        let r = Rect {
            x,
            y,
            width: w,
            height: h,
        };
        let hit = ink
            .iter()
            .filter(|q| q.0 >= x && q.0 <= x + w && q.1 >= y && q.1 <= y + h)
            .count();
        hit + boxes.iter().filter(|&&b| overlap(r, b) > 0.0).count() * (ink.len() + 1)
    };
    let best = [
        (right, top),
        (left, top),
        (right, bottom),
        (left, bottom),
        ((left + right) / 2.0, top),
        ((left + right) / 2.0, bottom),
    ]
    .into_iter()
    .min_by_key(cost)
    .unwrap_or((right, top));
    if let Some(legend) = g.layers[li].legend.as_mut() {
        legend.x = (best.0 - f.x) / f.width;
        legend.y = (best.1 - f.y) / f.height;
        if (size - base).abs() > 1e-9 {
            legend.size = (size * 10.0).floor() / 10.0;
        }
    }
}

/// The rectangle a text of a scene covers, or `None` for anything else.
pub fn text_box(item: &Item, metrics: &dyn TextMetrics) -> Option<Rect> {
    let Item::Text {
        at,
        runs,
        h,
        v,
        rotation,
    } = item
    else {
        return None;
    };
    let width: f64 = runs.iter().map(|r| metrics.width(r)).sum();
    if width <= 0.0 {
        return None;
    }
    let asc = runs.iter().map(|r| metrics.ascent(r)).fold(0.0, f64::max);
    let desc = runs.iter().map(|r| metrics.descent(r)).fold(0.0, f64::max);
    let x0 = match h {
        HAlign::Left => 0.0,
        HAlign::Center => -width / 2.0,
        HAlign::Right => -width,
    };
    let y0 = match v {
        VAlign::Top => 0.0,
        VAlign::Middle => -(asc + desc) / 2.0,
        VAlign::Baseline => -asc,
        VAlign::Bottom => -(asc + desc),
    };
    let (sin, cos) = rotation.to_radians().sin_cos();
    let corners = [
        (x0, y0),
        (x0 + width, y0),
        (x0, y0 + asc + desc),
        (x0 + width, y0 + asc + desc),
    ]
    .map(|(dx, dy)| (at.x + dx * cos + dy * sin, at.y - dx * sin + dy * cos));
    let lo = corners
        .iter()
        .fold((f64::MAX, f64::MAX), |a, c| (a.0.min(c.0), a.1.min(c.1)));
    let hi = corners
        .iter()
        .fold((f64::MIN, f64::MIN), |a, c| (a.0.max(c.0), a.1.max(c.1)));
    Some(Rect {
        x: lo.0,
        y: lo.1,
        width: hi.0 - lo.0,
        height: hi.1 - lo.1,
    })
}

/// The boxes of every text the graph draws.
pub fn text_boxes(p: &Project, g: &Graph, metrics: &dyn TextMetrics) -> Vec<Rect> {
    let data = ProjectData::from_project(p);
    match layout_with_warnings(g, &data, metrics) {
        Ok(l) => l
            .scene
            .items
            .iter()
            .filter_map(|i| text_box(i, metrics))
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// The smallest text size of the graph as it is laid out, sub- and superscripts aside.
pub fn smallest_text(items: &[Item]) -> Option<f64> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Text { runs, .. } => runs
                .iter()
                .find(|r| r.shift == Shift::None && !r.text.trim().is_empty())
                .map(|r| r.size),
            _ => None,
        })
        .min_by(f64::total_cmp)
}
