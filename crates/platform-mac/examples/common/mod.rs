//! The hand-built scene the examples show.
#![allow(dead_code)]

use ordinate_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextRun, VAlign,
};

const INK: Color = Color {
    r: 30,
    g: 30,
    b: 40,
    a: 255,
};
const BLUE: Color = Color {
    r: 20,
    g: 90,
    b: 200,
    a: 255,
};
const RED: Color = Color {
    r: 210,
    g: 50,
    b: 40,
    a: 255,
};

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn run(text: &str, family: FontFamily, size: f64, shift: Shift) -> TextRun {
    TextRun {
        text: text.to_string(),
        family,
        size,
        bold: false,
        italic: false,
        underline: false,
        shift,
        color: INK,
    }
}

fn line(commands: Vec<PathCommand>, color: Color, width: f64, dash: Vec<f64>) -> Item {
    Item::Path {
        commands,
        stroke: Some(Stroke {
            color,
            width,
            dash,
            cap: LineCap::Round,
            join: LineJoin::Round,
        }),
        fill: None,
    }
}

fn text(at: Point, runs: Vec<TextRun>, h: HAlign, v: VAlign, rotation: f64) -> Item {
    Item::Text {
        at,
        runs,
        h,
        v,
        rotation,
    }
}

pub fn demo_scene(width: f64, height: f64) -> Scene {
    let (left, right, top, bottom) = (70.0, width - 30.0, 50.0, height - 60.0);
    let mut items = Vec::new();

    // Frame and grid.
    items.push(line(
        vec![
            PathCommand::MoveTo(p(left, top)),
            PathCommand::LineTo(p(left, bottom)),
            PathCommand::LineTo(p(right, bottom)),
        ],
        INK,
        1.5,
        vec![],
    ));
    let grid = Color {
        r: 200,
        g: 205,
        b: 215,
        a: 255,
    };
    for i in 1..=4 {
        let y = bottom - (bottom - top) * f64::from(i) / 4.0;
        items.push(line(
            vec![
                PathCommand::MoveTo(p(left, y)),
                PathCommand::LineTo(p(right, y)),
            ],
            grid,
            0.75,
            vec![4.0, 3.0],
        ));
    }

    // A sine curve as cubic segments.
    let mid = (top + bottom) / 2.0;
    let amp = (bottom - top) * 0.38;
    let n = 48;
    let at = |t: f64| {
        p(
            left + (right - left) * t,
            mid - amp * (t * 6.0 * std::f64::consts::PI).sin(),
        )
    };
    let mut curve = vec![PathCommand::MoveTo(at(0.0))];
    for i in 0..n {
        let (t0, t1) = (f64::from(i) / f64::from(n), f64::from(i + 1) / f64::from(n));
        let h = (t1 - t0) / 3.0;
        let d = |t: f64| -amp * 6.0 * std::f64::consts::PI * (t * 6.0 * std::f64::consts::PI).cos();
        let (a, b) = (at(t0), at(t1));
        curve.push(PathCommand::CubicTo(
            p(a.x + (right - left) * h, a.y + d(t0) * h),
            p(b.x - (right - left) * h, b.y - d(t1) * h),
            b,
        ));
    }
    items.push(line(curve, BLUE, 2.5, vec![]));

    // A clipped region: a big red disc-ish square that only shows inside the clip.
    let clip = Rect {
        x: right - 150.0,
        y: top + 10.0,
        width: 120.0,
        height: 70.0,
    };
    items.push(Item::PushClip(clip));
    items.push(Item::Path {
        commands: vec![
            PathCommand::MoveTo(p(clip.x - 40.0, clip.y + 20.0)),
            PathCommand::LineTo(p(clip.x + 160.0, clip.y - 30.0)),
            PathCommand::LineTo(p(clip.x + 160.0, clip.y + 110.0)),
            PathCommand::LineTo(p(clip.x - 40.0, clip.y + 110.0)),
            PathCommand::Close,
        ],
        stroke: Some(Stroke {
            color: INK,
            width: 3.0,
            dash: vec![],
            cap: LineCap::Butt,
            join: LineJoin::Miter,
        }),
        fill: Some(Color { a: 200, ..RED }),
    });
    items.push(Item::PopClip);
    items.push(line(
        vec![
            PathCommand::MoveTo(p(clip.x, clip.y)),
            PathCommand::LineTo(p(clip.x + clip.width, clip.y)),
            PathCommand::LineTo(p(clip.x + clip.width, clip.y + clip.height)),
            PathCommand::LineTo(p(clip.x, clip.y + clip.height)),
            PathCommand::Close,
        ],
        INK,
        0.5,
        vec![2.0, 2.0],
    ));

    // Text: title with sub/superscripts, rotated axis label, tick labels, all four VAligns.
    items.push(text(
        p(width / 2.0, 12.0),
        vec![
            run("H", FontFamily::Sans, 18.0, Shift::None),
            run("2", FontFamily::Sans, 18.0, Shift::Sub),
            run("O at 10", FontFamily::Sans, 18.0, Shift::None),
            run("-3", FontFamily::Sans, 18.0, Shift::Super),
            run(" m", FontFamily::Serif, 18.0, Shift::None),
        ],
        HAlign::Center,
        VAlign::Top,
        0.0,
    ));
    items.push(text(
        p(22.0, mid),
        vec![
            run("Signal ", FontFamily::Serif, 15.0, Shift::None),
            TextRun {
                italic: true,
                ..run("I", FontFamily::Serif, 15.0, Shift::None)
            },
            run(" (a.u.)", FontFamily::Serif, 15.0, Shift::None),
        ],
        HAlign::Center,
        VAlign::Middle,
        90.0,
    ));
    items.push(text(
        p(width / 2.0, height - 14.0),
        vec![TextRun {
            underline: true,
            ..run("time / s", FontFamily::Sans, 14.0, Shift::None)
        }],
        HAlign::Center,
        VAlign::Bottom,
        0.0,
    ));
    for i in 0..=4 {
        let x = left + (right - left) * f64::from(i) / 4.0;
        items.push(text(
            p(x, bottom + 6.0),
            vec![run(
                &format!("{}", i * 25),
                FontFamily::Mono,
                11.0,
                Shift::None,
            )],
            HAlign::Center,
            VAlign::Top,
            0.0,
        ));
    }
    items.push(text(
        p(left + 20.0, top + 24.0),
        vec![
            TextRun {
                bold: true,
                ..run("y = A sin(", FontFamily::Sans, 13.0, Shift::None)
            },
            run("\u{03c9}", FontFamily::Symbol, 13.0, Shift::None),
            run("t)", FontFamily::Sans, 13.0, Shift::None),
        ],
        HAlign::Left,
        VAlign::Baseline,
        -15.0,
    ));
    // The four vertical anchors on one guide line.
    let gy = bottom - 28.0;
    items.push(line(
        vec![
            PathCommand::MoveTo(p(left + 10.0, gy)),
            PathCommand::LineTo(p(left + 330.0, gy)),
        ],
        RED,
        0.5,
        vec![],
    ));
    for (i, (name, v)) in [
        ("Top", VAlign::Top),
        ("Middle", VAlign::Middle),
        ("Baseline", VAlign::Baseline),
        ("Bottom", VAlign::Bottom),
    ]
    .into_iter()
    .enumerate()
    {
        items.push(text(
            p(left + 20.0 + 80.0 * i as f64, gy),
            vec![run(name, FontFamily::Sans, 12.0, Shift::None)],
            HAlign::Left,
            v,
            0.0,
        ));
    }

    Scene {
        width,
        height,
        background: Some(Color::WHITE),
        items,
    }
}
