//! Renders scenes offscreen and checks pixels.

use ordinate_platform_mac::{
    CoreTextMetrics, Error, Frame, Image, render_frame_png, render_png, render_rgba,
};
use ordinate_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextMetrics, TextRun, VAlign,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const BLUE: Color = Color {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn rect_path(x: f64, y: f64, w: f64, h: f64, fill: Color) -> Item {
    Item::Path {
        commands: vec![
            PathCommand::MoveTo(p(x, y)),
            PathCommand::LineTo(p(x + w, y)),
            PathCommand::LineTo(p(x + w, y + h)),
            PathCommand::LineTo(p(x, y + h)),
            PathCommand::Close,
        ],
        stroke: None,
        fill: Some(fill),
    }
}

fn scene(width: f64, height: f64, items: Vec<Item>) -> Scene {
    Scene {
        width,
        height,
        background: Some(Color::WHITE),
        items,
    }
}

fn px(img: &Image, x: usize, y: usize) -> [u8; 3] {
    let [r, g, b, _] = img.pixel(x, y);
    [r, g, b]
}

const WHITE: [u8; 3] = [255, 255, 255];

fn run(text: &str, size: f64) -> TextRun {
    TextRun {
        text: text.to_string(),
        family: FontFamily::Sans,
        size,
        bold: false,
        italic: false,
        underline: false,
        shift: Shift::None,
        color: Color::BLACK,
    }
}

fn text_item(at: Point, runs: Vec<TextRun>, h: HAlign, v: VAlign, rotation: f64) -> Item {
    Item::Text {
        at,
        runs,
        h,
        v,
        rotation,
    }
}

/// Bounding box (x0, y0, x1, y1 exclusive) of the pixels that are not white.
fn ink_box(img: &Image) -> Option<(usize, usize, usize, usize)> {
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for y in 0..img.height {
        for x in 0..img.width {
            if px(img, x, y) != WHITE {
                b = Some(match b {
                    None => (x, y, x + 1, y + 1),
                    Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x + 1), e.max(y + 1)),
                });
            }
        }
    }
    b
}

fn ink_in_row(img: &Image, y: usize) -> usize {
    (0..img.width).filter(|&x| px(img, x, y) != WHITE).count()
}

#[test]
fn filled_rect_has_its_color_inside_and_background_outside() {
    let s = scene(100.0, 80.0, vec![rect_path(20.0, 10.0, 40.0, 30.0, RED)]);
    let img = render_rgba(&s, 1.0).unwrap();
    assert_eq!((img.width, img.height), (100, 80));
    assert_eq!(px(&img, 40, 25), [255, 0, 0]);
    assert_eq!(px(&img, 5, 25), WHITE);
    assert_eq!(px(&img, 70, 25), WHITE);
    assert_eq!(px(&img, 40, 60), WHITE);
    // Edges: just inside and just outside.
    assert_eq!(px(&img, 20, 10), [255, 0, 0]);
    assert_eq!(px(&img, 19, 10), WHITE);
    assert_eq!(px(&img, 59, 39), [255, 0, 0]);
    assert_eq!(px(&img, 60, 39), WHITE);
    assert_eq!(px(&img, 59, 40), WHITE);
}

#[test]
fn y_is_not_flipped() {
    // Red near the top, blue near the bottom: row 0 is the top of the picture.
    let s = scene(
        50.0,
        100.0,
        vec![
            rect_path(0.0, 0.0, 50.0, 20.0, RED),
            rect_path(0.0, 80.0, 50.0, 20.0, BLUE),
        ],
    );
    let img = render_rgba(&s, 1.0).unwrap();
    assert_eq!(px(&img, 25, 5), [255, 0, 0]);
    assert_eq!(px(&img, 25, 95), [0, 0, 255]);
    assert_eq!(px(&img, 25, 50), WHITE);
}

#[test]
fn text_is_upright() {
    // A "T" has a wide bar on top and a narrow stem below.
    let s = scene(
        120.0,
        120.0,
        vec![text_item(
            p(60.0, 100.0),
            vec![run("T", 90.0)],
            HAlign::Center,
            VAlign::Baseline,
            0.0,
        )],
    );
    let img = render_rgba(&s, 1.0).unwrap();
    let (_, y0, _, y1) = ink_box(&img).unwrap();
    let top = ink_in_row(&img, y0 + 3);
    let bottom = ink_in_row(&img, y1 - 3);
    assert!(
        top > 3 * bottom,
        "bar {top} should be much wider than stem {bottom}"
    );
}

#[test]
fn clip_really_clips() {
    let clip = Rect {
        x: 20.0,
        y: 20.0,
        width: 30.0,
        height: 30.0,
    };
    let s = scene(
        100.0,
        100.0,
        vec![
            Item::PushClip(clip),
            rect_path(0.0, 0.0, 100.0, 100.0, RED),
            Item::PopClip,
            rect_path(80.0, 80.0, 10.0, 10.0, BLUE),
        ],
    );
    let img = render_rgba(&s, 1.0).unwrap();
    assert_eq!(px(&img, 30, 30), [255, 0, 0]);
    assert_eq!(px(&img, 10, 10), WHITE);
    assert_eq!(px(&img, 70, 30), WHITE);
    assert_eq!(px(&img, 30, 70), WHITE);
    // After PopClip drawing is unclipped again.
    assert_eq!(px(&img, 85, 85), [0, 0, 255]);
}

#[test]
fn unbalanced_clips_are_errors() {
    let pop = scene(10.0, 10.0, vec![Item::PopClip]);
    assert!(matches!(render_rgba(&pop, 1.0), Err(Error::UnbalancedClip)));
    let push = scene(
        10.0,
        10.0,
        vec![Item::PushClip(Rect {
            x: 0.0,
            y: 0.0,
            width: 5.0,
            height: 5.0,
        })],
    );
    assert!(matches!(
        render_rgba(&push, 1.0),
        Err(Error::UnbalancedClip)
    ));
}

#[test]
fn bad_sizes_and_coordinates_are_errors() {
    let empty = scene(0.0, 10.0, vec![]);
    assert!(matches!(
        render_rgba(&empty, 1.0),
        Err(Error::InvalidSize { .. })
    ));
    let ok = scene(10.0, 10.0, vec![]);
    assert!(render_rgba(&ok, f64::NAN).is_err());
    assert!(render_rgba(&ok, 0.0).is_err());
    let nan = scene(
        10.0,
        10.0,
        vec![Item::Path {
            commands: vec![PathCommand::MoveTo(p(f64::NAN, 0.0))],
            stroke: None,
            fill: Some(RED),
        }],
    );
    assert!(matches!(render_rgba(&nan, 1.0), Err(Error::NonFinite(_))));
}

#[test]
fn retina_scale_doubles_the_pixels() {
    let s = scene(100.0, 80.0, vec![rect_path(20.0, 10.0, 40.0, 30.0, RED)]);
    let one = render_rgba(&s, 1.0).unwrap();
    let two = render_rgba(&s, 2.0).unwrap();
    assert_eq!((two.width, two.height), (one.width * 2, one.height * 2));
    assert_eq!(two.rgba.len(), one.rgba.len() * 4);
    // The rect covers columns 40..120 and rows 20..80 at scale 2.
    assert_eq!(px(&two, 40, 20), [255, 0, 0]);
    assert_eq!(px(&two, 39, 20), WHITE);
    assert_eq!(px(&two, 119, 79), [255, 0, 0]);
    assert_eq!(px(&two, 120, 79), WHITE);
    assert_eq!(px(&two, 119, 80), WHITE);
}

#[test]
fn fractional_scale_rounds_the_pixel_size_up() {
    let s = scene(10.0, 10.0, vec![]);
    let img = render_rgba(&s, 1.25).unwrap();
    assert_eq!((img.width, img.height), (13, 13));
}

#[test]
fn png_has_the_right_signature_and_size() {
    let s = scene(100.0, 80.0, vec![rect_path(0.0, 0.0, 10.0, 10.0, RED)]);
    let png = render_png(&s, 2.0).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert_eq!((w, h), (200, 160));
}

#[test]
fn text_lands_inside_its_measured_box() {
    let m = CoreTextMetrics::new();
    for (family, bold, italic) in [
        (FontFamily::Sans, false, false),
        (FontFamily::Serif, false, true),
        (FontFamily::Mono, true, false),
    ] {
        let r = TextRun {
            family,
            bold,
            italic,
            ..run("Hamburgefonstiv 0123", 30.0)
        };
        let (w, a, d) = (m.width(&r), m.ascent(&r), m.descent(&r));
        let (x, y) = (40.0, 80.0);
        let s = scene(
            w + 80.0,
            140.0,
            vec![text_item(
                p(x, y),
                vec![r],
                HAlign::Left,
                VAlign::Baseline,
                0.0,
            )],
        );
        let img = render_rgba(&s, 1.0).unwrap();
        let (x0, y0, x1, y1) = ink_box(&img).expect("text drew nothing");
        let slack = 1.5;
        assert!(
            x0 as f64 >= x - slack && x1 as f64 <= x + w + slack,
            "{family:?}: x {x0}..{x1} vs {x}..{}",
            x + w
        );
        assert!(
            y0 as f64 >= y - a - slack && y1 as f64 <= y + d + slack,
            "{family:?}: y {y0}..{y1} vs {}..{}",
            y - a,
            y + d
        );
        // And it fills most of the box, so the measure is not wildly generous.
        assert!(
            (x1 - x0) as f64 > 0.8 * w,
            "{family:?}: ink {} of {w}",
            x1 - x0
        );
        assert!(
            (y1 - y0) as f64 > 0.5 * (a + d),
            "{family:?}: ink height {}",
            y1 - y0
        );
    }
}

#[test]
fn metrics_scale_and_shift() {
    let m = CoreTextMetrics::new();
    let base = run("x2", 20.0);
    let sup = TextRun {
        shift: Shift::Super,
        ..base.clone()
    };
    let sub = TextRun {
        shift: Shift::Sub,
        ..base.clone()
    };
    let ratio = m.width(&sup) / m.width(&base);
    assert!(
        (ratio - ordinate_scene::SHIFT_SCALE).abs() < 0.01,
        "ratio {ratio}"
    );
    assert!(m.ascent(&sup) > m.ascent(&sub));
    assert!(m.descent(&sub) > m.descent(&sup));
    // Mono is monospaced: every character is as wide as the others.
    let mono = |t: &str| TextRun {
        family: FontFamily::Mono,
        ..run(t, 20.0)
    };
    assert!((m.width(&mono("iiii")) - m.width(&mono("WWWW"))).abs() < 1e-9);
    // Width is additive over runs with no kerning across them.
    assert!(m.width(&run("", 20.0)).abs() < 1e-9);
    // Greek in the Symbol family is measured as something, not as nothing.
    let mu = TextRun {
        family: FontFamily::Symbol,
        ..run("\u{03bc}", 20.0)
    };
    assert!(m.width(&mu) > 3.0);
}

#[test]
fn all_vertical_alignments_put_the_box_where_they_say() {
    let m = CoreTextMetrics::new();
    let r = run("HEH", 40.0);
    let (a, d) = (m.ascent(&r), m.descent(&r));
    let y = 100.0;
    for (v, top, bottom) in [
        (VAlign::Top, y, y + a + d),
        (VAlign::Middle, y - (a + d) / 2.0, y + (a + d) / 2.0),
        (VAlign::Baseline, y - a, y + d),
        (VAlign::Bottom, y - a - d, y),
    ] {
        let s = scene(
            200.0,
            200.0,
            vec![text_item(p(60.0, y), vec![r.clone()], HAlign::Left, v, 0.0)],
        );
        let img = render_rgba(&s, 1.0).unwrap();
        let (_, y0, _, y1) = ink_box(&img).unwrap();
        // Capital letters sit on the baseline and are as tall as the cap height, which is
        // inside [-ascent, 0]. Check the ink is inside the promised box, and that the baseline
        // (bottom of "H") is at the right place.
        assert!(
            y0 as f64 >= top - 1.5 && y1 as f64 <= bottom + 1.5,
            "{v:?}: {y0}..{y1} vs {top}..{bottom}"
        );
        let baseline = match v {
            VAlign::Top => y + a,
            VAlign::Middle => y + (a - d) / 2.0,
            VAlign::Baseline => y,
            VAlign::Bottom => y - d,
        };
        assert!(
            (y1 as f64 - baseline).abs() <= 1.5,
            "{v:?}: ink bottom {y1} vs baseline {baseline}"
        );
    }
}

#[test]
fn horizontal_alignment_and_rotation() {
    let m = CoreTextMetrics::new();
    let r = run("HHHH", 30.0);
    let w = m.width(&r);
    for (h, left) in [
        (HAlign::Left, 100.0),
        (HAlign::Center, 100.0 - w / 2.0),
        (HAlign::Right, 100.0 - w),
    ] {
        let s = scene(
            250.0,
            100.0,
            vec![text_item(
                p(100.0, 60.0),
                vec![r.clone()],
                h,
                VAlign::Baseline,
                0.0,
            )],
        );
        let (x0, _, x1, _) = ink_box(&render_rgba(&s, 1.0).unwrap()).unwrap();
        assert!(
            x0 as f64 >= left - 1.5 && x1 as f64 <= left + w + 1.5,
            "{h:?}"
        );
        assert!((x1 - x0) as f64 > 0.8 * w, "{h:?}");
    }
    // 90 degrees counter-clockwise: the text now runs upward from the anchor.
    let s = scene(
        200.0,
        200.0,
        vec![text_item(
            p(100.0, 150.0),
            vec![r.clone()],
            HAlign::Left,
            VAlign::Baseline,
            90.0,
        )],
    );
    let (x0, y0, x1, y1) = ink_box(&render_rgba(&s, 1.0).unwrap()).unwrap();
    assert!(
        y1 as f64 <= 150.0 + 1.5 && (y1 - y0) as f64 > 0.8 * w,
        "{y0}..{y1}"
    );
    assert!(
        (x1 - x0) as f64 > 15.0 && (x1 - x0) as f64 <= 31.0,
        "{x0}..{x1}"
    );
    // Letters rotate with the baseline, which now has the ink on its left side.
    assert!(x0 >= 100 - 31 && x1 as f64 <= 100.0 + 1.5, "{x0}..{x1}");
}

#[test]
fn super_and_subscripts_move_off_the_baseline() {
    let draw = |shift: Shift| {
        let r = TextRun {
            shift,
            ..run("H", 40.0)
        };
        let s = scene(
            100.0,
            140.0,
            vec![text_item(
                p(20.0, 100.0),
                vec![r],
                HAlign::Left,
                VAlign::Baseline,
                0.0,
            )],
        );
        ink_box(&render_rgba(&s, 1.0).unwrap()).unwrap()
    };
    let (_, n0, _, n1) = draw(Shift::None);
    let (_, u0, _, u1) = draw(Shift::Super);
    let (_, l0, _, l1) = draw(Shift::Sub);
    assert!(u1 < n1 - 8, "superscript bottom {u1} vs {n1}");
    assert!(u1 - u0 < n1 - n0, "superscript is smaller");
    assert!(l1 > n1 + 1, "subscript bottom {l1} vs {n1}");
    assert!(l0 > n0, "subscript top {l0} vs {n0}");
}

#[test]
fn strokes_have_width_dash_cap_and_join() {
    let line = |dash: Vec<f64>, cap: LineCap| Item::Path {
        commands: vec![
            PathCommand::MoveTo(p(10.0, 20.0)),
            PathCommand::LineTo(p(90.0, 20.0)),
        ],
        stroke: Some(Stroke {
            color: BLUE,
            width: 10.0,
            dash,
            cap,
            join: LineJoin::Miter,
        }),
        fill: None,
    };
    let render = |item| render_rgba(&scene(100.0, 40.0, vec![item]), 1.0).unwrap();
    let solid = render(line(vec![], LineCap::Butt));
    assert_eq!(px(&solid, 50, 20), [0, 0, 255]);
    assert_eq!(px(&solid, 50, 16), [0, 0, 255]);
    assert_eq!(px(&solid, 50, 12), WHITE);
    assert_eq!(px(&solid, 50, 28), WHITE);
    assert_eq!(px(&solid, 8, 20), WHITE, "butt cap does not extend");
    let square = render(line(vec![], LineCap::Square));
    assert_eq!(
        px(&square, 7, 20),
        [0, 0, 255],
        "square cap extends by half the width"
    );
    let dashed = render(line(vec![10.0, 10.0], LineCap::Butt));
    assert_eq!(px(&dashed, 15, 20), [0, 0, 255]);
    assert_eq!(px(&dashed, 25, 20), WHITE);
    assert_eq!(px(&dashed, 35, 20), [0, 0, 255]);
}

#[test]
fn stroke_and_fill_together_and_bezier() {
    let item = Item::Path {
        commands: vec![
            PathCommand::MoveTo(p(10.0, 50.0)),
            PathCommand::CubicTo(p(10.0, 0.0), p(90.0, 0.0), p(90.0, 50.0)),
            PathCommand::Close,
        ],
        stroke: Some(Stroke {
            color: BLUE,
            width: 4.0,
            dash: vec![],
            cap: LineCap::Butt,
            join: LineJoin::Round,
        }),
        fill: Some(RED),
    };
    let img = render_rgba(&scene(100.0, 60.0, vec![item]), 1.0).unwrap();
    assert_eq!(px(&img, 50, 35), [255, 0, 0], "inside is filled");
    assert_eq!(px(&img, 50, 50), [0, 0, 255], "the closing edge is stroked");
    assert_eq!(px(&img, 50, 5), WHITE, "above the curve is empty");
}

#[test]
fn a_transparent_background_stays_transparent() {
    let mut s = scene(10.0, 10.0, vec![rect_path(0.0, 0.0, 5.0, 5.0, RED)]);
    s.background = None;
    let img = render_rgba(&s, 1.0).unwrap();
    assert_eq!(img.pixel(8, 8)[3], 0);
    assert_eq!(img.pixel(2, 2), [255, 0, 0, 255]);
}

#[test]
fn interface_text_uses_the_system_font_and_figures_keep_theirs() {
    let doc = CoreTextMetrics::new();
    let ui = CoreTextMetrics::interface();
    let r = run("Wavenumber 1234567890", 13.0);
    let (wd, wu) = (doc.width(&r), ui.width(&r));
    assert!(wd > 50.0 && wu > 50.0);
    // Helvetica and the system font set the same words to different widths.
    assert!((wd - wu).abs() > 0.5, "document {wd} vs interface {wu}");
    let bold = TextRun {
        bold: true,
        ..r.clone()
    };
    assert!(ui.width(&bold) > wu);
    let mono = TextRun {
        family: FontFamily::Mono,
        ..run("0000", 12.0)
    };
    let ones = TextRun {
        text: "1111".into(),
        ..mono.clone()
    };
    assert_eq!(ui.width(&mono), ui.width(&ones));
    // A frame draws its document range with document fonts: the same text, two widths.
    let item = |y: f64| text_item(p(4.0, y), vec![r.clone()], HAlign::Left, VAlign::Top, 0.0);
    let frame = Frame {
        scene: scene(300.0, 60.0, vec![item(4.0), item(30.0)]),
        document: std::iter::once(1..2).collect(),
    };
    let png = render_frame_png(&frame, 1.0).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(frame.fonts_of(0), ordinate_platform_mac::Fonts::Interface);
    assert_eq!(frame.fonts_of(1), ordinate_platform_mac::Fonts::Document);
}

/// A horizontal stroke through `n` points along the middle of pixel row 5, 1 px wide.
fn long_line(n: usize, color: Color, dash: Vec<f64>) -> Item {
    let mut commands = vec![PathCommand::MoveTo(p(2.0, 5.5))];
    for i in 1..n {
        commands.push(PathCommand::LineTo(p(
            2.0 + 96.0 * i as f64 / (n - 1) as f64,
            5.5,
        )));
    }
    Item::Path {
        commands,
        stroke: Some(Stroke {
            color,
            width: 1.0,
            dash,
            cap: LineCap::Butt,
            join: LineJoin::Round,
        }),
        fill: None,
    }
}

#[test]
fn a_long_stroke_drawn_in_parts_looks_like_one_path() {
    // 3000 points are drawn in parts that overlap by a segment; a translucent line must not get
    // darker where they overlap. (As one path CoreGraphics itself is 57 levels off here.)
    let half_red = Color { a: 128, ..RED };
    for color in [RED, half_red] {
        let long = render_rgba(
            &scene(100.0, 10.0, vec![long_line(3000, color, vec![])]),
            1.0,
        )
        .unwrap();
        let short =
            render_rgba(&scene(100.0, 10.0, vec![long_line(2, color, vec![])]), 1.0).unwrap();
        let worst = long
            .rgba
            .iter()
            .zip(&short.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 2, "{color:?}: differs by {worst}");
        assert_ne!(px(&long, 50, 5), WHITE);
    }
    // A dashed line is never cut, so its pattern runs on: about half of the row is inked. (The
    // points are 1 pt apart: on much shorter segments CoreGraphics loses the pattern by itself.)
    let mut commands = vec![PathCommand::MoveTo(p(2.0, 5.5))];
    commands.extend((1..2000).map(|i| PathCommand::LineTo(p(2.0 + i as f64, 5.5))));
    let dashed = Item::Path {
        commands,
        stroke: Some(Stroke {
            color: RED,
            width: 1.0,
            dash: vec![4.0, 4.0],
            cap: LineCap::Butt,
            join: LineJoin::Round,
        }),
        fill: None,
    };
    let img = render_rgba(&scene(2010.0, 10.0, vec![dashed]), 1.0).unwrap();
    let ink = ink_in_row(&img, 5);
    assert!((980..=1020).contains(&ink), "{ink}");
}

/// The commands of a circle of radius `r` around (`x`, `y`) as four cubic curves, clockwise on
/// screen when `clockwise`, as a scatter symbol is drawn.
fn circle(x: f64, y: f64, r: f64, clockwise: bool, out: &mut Vec<PathCommand>) {
    let k = 0.552_284_749_830_793_6 * r;
    let s = if clockwise { 1.0 } else { -1.0 };
    out.push(PathCommand::MoveTo(p(x + r, y)));
    let quarter = [
        ((x + r, y + s * k), (x + k, y + s * r), (x, y + s * r)),
        ((x - k, y + s * r), (x - r, y + s * k), (x - r, y)),
        ((x - r, y - s * k), (x - k, y - s * r), (x, y - s * r)),
        ((x + k, y - s * r), (x + r, y - s * k), (x + r, y)),
    ];
    for (a, b, c) in quarter {
        out.push(PathCommand::CubicTo(p(a.0, a.1), p(b.0, b.1), p(c.0, c.1)));
    }
    out.push(PathCommand::Close);
}

/// `n` overlapping circles along a noisy band, all in one filled path: the symbols of one
/// dense scatter series as the app joins them.
fn dense_symbols(n: usize, color: Color) -> Item {
    let mut commands = Vec::with_capacity(n * 6);
    let mut seed = 12345_u64;
    let mut rand = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 11) as f64 / (1_u64 << 53) as f64
    };
    for i in 0..n {
        let x = 20.0 + 320.0 * i as f64 / n as f64;
        let y = 60.0 + 25.0 * (x / 40.0).sin() + 15.0 * rand();
        circle(x, y, 2.5, true, &mut commands);
    }
    Item::Path {
        commands,
        stroke: None,
        fill: Some(color),
    }
}

#[test]
fn a_fill_of_many_symbols_in_one_path_finishes_quickly() {
    // 24531040 haikui joins 12734 circles into one path, which took CoreGraphics 8 s at 2x
    // filled as one; 20729971 has 100000 and did not finish in 180 s. Filled in parts this is
    // about 0.1 s; the bound leaves room for a slow machine and a debug build.
    let s = scene(360.0, 120.0, vec![dense_symbols(30_000, BLUE)]);
    let t0 = std::time::Instant::now();
    let img = render_rgba(&s, 2.0).unwrap();
    let secs = t0.elapsed().as_secs_f64();
    assert!(secs < 3.0, "30000 circles in one path took {secs:.1} s");
    assert!(ink_box(&img).is_some());
}

#[test]
fn a_fill_in_parts_looks_like_one_path() {
    // 400 circles in one path fill in parts. Where they overlap a translucent fill must not get
    // darker than one circle, and the edge of the union looks as when filled whole.
    let half_blue = Color { a: 128, ..BLUE };
    for color in [BLUE, half_blue] {
        let mut many = Vec::new();
        for i in 0..400 {
            circle(50.0 + 0.01 * i as f64, 50.0, 20.0, true, &mut many);
        }
        let one = render_rgba(
            &scene(
                100.0,
                100.0,
                vec![Item::Path {
                    commands: many[..6].to_vec(),
                    stroke: None,
                    fill: Some(color),
                }],
            ),
            2.0,
        )
        .unwrap();
        let img = render_rgba(
            &scene(
                100.0,
                100.0,
                vec![Item::Path {
                    commands: many,
                    stroke: None,
                    fill: Some(color),
                }],
            ),
            2.0,
        )
        .unwrap();
        let inside_differs = px(&img, 100, 100)
            .iter()
            .zip(px(&one, 100, 100))
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap();
        assert!(
            inside_differs <= 2,
            "{color:?}: inside differs by {inside_differs}"
        );
        assert_ne!(px(&img, 100, 100), WHITE);
        assert_eq!(px(&img, 100, 10), WHITE);
    }
}

#[test]
fn a_long_path_with_a_hole_keeps_its_hole() {
    // A ring as an outer circle and an inner one winding the other way, far apart in a path
    // long with symbols: the inner circle cancels the outer one only when both are filled
    // together, so this path must not be split.
    let mut commands = Vec::new();
    let pad = |commands: &mut Vec<PathCommand>| {
        for i in 0..150 {
            circle(5.0 + 0.1 * (i % 10) as f64, 5.0, 2.0, true, commands);
        }
    };
    circle(50.0, 50.0, 40.0, true, &mut commands);
    pad(&mut commands);
    circle(50.0, 50.0, 20.0, false, &mut commands);
    pad(&mut commands);
    assert!(commands.len() > 1024);
    let img = render_rgba(
        &scene(
            100.0,
            100.0,
            vec![Item::Path {
                commands,
                stroke: None,
                fill: Some(BLUE),
            }],
        ),
        1.0,
    )
    .unwrap();
    assert_eq!(px(&img, 50, 50), WHITE);
    assert_ne!(px(&img, 50, 20), WHITE);
}
