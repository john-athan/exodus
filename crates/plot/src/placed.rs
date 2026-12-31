//! The windows on a layout page: a graph is laid out at its own page size, as it is now, and
//! scaled into its place. Anything else is an empty frame with its name.

use crate::Warning;
use crate::layout::Ctx;
use exodus_model as m;
use exodus_scene::{
    Color, FontFamily, HAlign, Item, PathCommand, Point, Rect, Scene, Shift, Stroke, TextRun,
    VAlign,
};

const EDGE: Color = Color {
    r: 140,
    g: 140,
    b: 140,
    a: 255,
};

pub(crate) fn draw(cx: &mut Ctx<'_>, p: &m::Placed) {
    let r = Rect {
        x: p.frame.x,
        y: p.frame.y,
        width: p.frame.width,
        height: p.frame.height,
    };
    let sane = [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite())
        && r.width > 0.0
        && r.height > 0.0;
    if !sane {
        cx.warnings.push(Warning {
            severity: exodus_model::Severity::Gap,
            context: format!("placed window {}", p.name),
            message: "has no usable size; not drawn".into(),
        });
        return;
    }
    let data = cx.data;
    // A layout is never placed on a layout, so this goes one level deep.
    if let Some(g) = p
        .window
        .and_then(|id| data.graph(id))
        .filter(|g| g.layout.is_none() && !g.layers.is_empty())
    {
        match crate::layout_with_warnings(g, data, cx.metrics) {
            Ok(child) => {
                cx.warnings
                    .extend(child.warnings.into_iter().map(|w| Warning {
                        severity: w.severity,
                        context: format!("{}: {}", g.name, w.context),
                        message: w.message,
                    }));
                // Scaled by the graph's page; clipped at the scene, which grows for a legend
                // past the page's edge, as Origin's layout preview shows it whole
                // (`22077956__layout4.opju` Layout2, Graph18).
                let (sx, sy) = (r.width / g.width, r.height / g.height);
                cx.items.push(Item::PushClip(Rect {
                    width: child.scene.width * sx,
                    height: child.scene.height * sy,
                    ..r
                }));
                place(&mut cx.items, child.scene, r, sx, sy);
                cx.items.push(Item::PopClip);
                return;
            }
            Err(e) => cx.warnings.push(Warning {
                severity: exodus_model::Severity::Gap,
                context: format!("placed window {}", g.name),
                message: e.to_string(),
            }),
        }
    }
    let label = match p.window.and_then(|id| data.book_name(id)) {
        Some(book) => format!("Sheet {book} (tables are not drawn yet)"),
        None => p
            .window
            .and_then(|id| data.graph(id))
            .map_or_else(|| p.name.clone(), |g| format!("{} (not drawn)", g.name)),
    };
    frame(&mut cx.items, r, &label);
}

/// A dashed outline with `label` in its middle.
fn frame(items: &mut Vec<Item>, r: Rect, label: &str) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.width, r.y + r.height);
    let p = |x, y| Point { x, y };
    items.push(Item::Path {
        commands: vec![
            PathCommand::MoveTo(p(x0, y0)),
            PathCommand::LineTo(p(x1, y0)),
            PathCommand::LineTo(p(x1, y1)),
            PathCommand::LineTo(p(x0, y1)),
            PathCommand::Close,
        ],
        stroke: Some(Stroke {
            color: EDGE,
            width: 0.75,
            dash: vec![4.0, 3.0],
            cap: exodus_scene::LineCap::Butt,
            join: exodus_scene::LineJoin::Miter,
        }),
        fill: None,
    });
    let size = (r.height / 8.0).clamp(4.0, 14.0);
    items.push(Item::PushClip(r));
    items.push(Item::Text {
        at: p((x0 + x1) / 2.0, (y0 + y1) / 2.0),
        runs: vec![TextRun {
            text: label.to_string(),
            family: FontFamily::Sans,
            size,
            bold: false,
            italic: false,
            underline: false,
            shift: Shift::None,
            color: EDGE,
        }],
        h: HAlign::Center,
        v: VAlign::Middle,
        rotation: 0.0,
    });
    items.push(Item::PopClip);
}

/// Appends the items of a page scaled by `sx` and `sy` to stand in `into`. Text, line widths and
/// dashes scale by the mean of the two, which is both of them when the place has the page's
/// shape.
fn place(out: &mut Vec<Item>, child: Scene, into: Rect, sx: f64, sy: f64) {
    let s = (sx * sy).sqrt();
    let at = |p: Point| Point {
        x: into.x + p.x * sx,
        y: into.y + p.y * sy,
    };
    let area = |r: Rect| Rect {
        x: into.x + r.x * sx,
        y: into.y + r.y * sy,
        width: r.width * sx,
        height: r.height * sy,
    };
    out.extend(child.items.into_iter().map(|item| {
        match item {
            Item::Path {
                commands,
                stroke,
                fill,
            } => Item::Path {
                commands: commands
                    .into_iter()
                    .map(|c| match c {
                        PathCommand::MoveTo(a) => PathCommand::MoveTo(at(a)),
                        PathCommand::LineTo(a) => PathCommand::LineTo(at(a)),
                        PathCommand::CubicTo(a, b, c) => PathCommand::CubicTo(at(a), at(b), at(c)),
                        PathCommand::Close => PathCommand::Close,
                    })
                    .collect(),
                stroke: stroke.map(|mut st| {
                    st.width *= s;
                    st.dash.iter_mut().for_each(|d| *d *= s);
                    st
                }),
                fill,
            },
            Item::Text {
                at: a,
                mut runs,
                h,
                v,
                rotation,
            } => {
                runs.iter_mut().for_each(|r| r.size *= s);
                Item::Text {
                    at: at(a),
                    runs,
                    h,
                    v,
                    rotation,
                }
            }
            Item::PushClip(r) => Item::PushClip(area(r)),
            Item::PopClip => Item::PopClip,
            Item::Image {
                rect,
                width,
                height,
                rgba,
            } => Item::Image {
                rect: area(rect),
                width,
                height,
                rgba,
            },
        }
    }));
}
