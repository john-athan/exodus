//! Origin's drawing rules decoded from the corpus thumbnails: mixed and text columns,
//! categorical axes, axis lines and tick directions, fixed decimals, legend name modes, line
//! connections, box charts and stacked columns. Each rule carries its corpus evidence in the
//! code it tests; these tests pin the behaviour with crafted data.

mod common;
use common::*;
use exodus_model::*;
use exodus_plot::*;
use exodus_scene::{ApproxMetrics, Item, PathCommand, Scene};

fn graph(layers: Vec<Layer>) -> Graph {
    Graph {
        id: Default::default(),
        name: "G".into(),
        label: String::new(),
        width: 300.0,
        height: 220.0,
        layers,
        layout: None,
    }
}

fn frame() -> (f64, f64, f64, f64) {
    (40.0, 20.0, 220.0, 160.0)
}

fn lay(g: &Graph, books: &[Workbook]) -> Layout {
    layout_with_warnings(g, &data(books), &ApproxMetrics).unwrap()
}

fn texts(s: &Scene) -> Vec<String> {
    s.items
        .iter()
        .filter_map(|it| match it {
            Item::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect()
}

fn filled_rects(s: &Scene, rgb: (u8, u8, u8)) -> Vec<(f64, f64)> {
    // (top, bottom) of every rectangle filled with the colour.
    let mut out = Vec::new();
    for it in &s.items {
        let Item::Path {
            commands,
            fill: Some(c),
            ..
        } = it
        else {
            continue;
        };
        if (c.r, c.g, c.b) != rgb {
            continue;
        }
        for chunk in commands.chunks(5) {
            let ys: Vec<f64> = chunk
                .iter()
                .filter_map(|c| match c {
                    PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(p.y),
                    _ => None,
                })
                .collect();
            if ys.len() >= 4 {
                let top = ys.iter().copied().fold(f64::INFINITY, f64::min);
                let bottom = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                out.push((top, bottom));
            }
        }
    }
    out
}

#[test]
fn mixed_column_plots_its_numbers_and_names_the_text_cells() {
    let mut books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0]),
        col("B", Designation::Y, vec![]),
    ]);
    books[0].sheets[0].columns[1].data = ColumnData::Mixed(vec![
        Cell::Text("n/a".into()),
        Cell::Number(2.0),
        Cell::Empty,
    ]);
    let g = graph(vec![layer(
        frame(),
        axis(0.0, 4.0, "x"),
        axis(0.0, 4.0, "y"),
        vec![plot(PlotKind::Scatter, "A", "B", (0, 0, 0), Symbol::Square)],
    )]);
    let l = lay(&g, &books);
    let w: Vec<&str> = l.warnings.iter().map(|w| w.message.as_str()).collect();
    assert!(
        w.contains(&"[Book1]Sheet1!B has 1 text cell(s), plotted as missing"),
        "{w:?}"
    );
}

#[test]
fn x_column_of_names_and_empty_cells_plots_at_row_numbers() {
    // 22937353__AchE_docking.opju Graph33: x holds Control, PiB, Donepezil and empty cells.
    let mut books = book(vec![
        col("A", Designation::X, vec![]),
        col("B", Designation::Y, vec![1.0, 3.0, 2.0]),
    ]);
    books[0].sheets[0].columns[0].data = ColumnData::Mixed(vec![
        Cell::Text("Control".into()),
        Cell::Text("PiB".into()),
        Cell::Text("Donepezil".into()),
        Cell::Empty,
    ]);
    let g = graph(vec![layer(
        frame(),
        axis(0.5, 3.5, "x"),
        axis(0.0, 4.0, "y"),
        vec![{
            let mut p = plot(PlotKind::Column, "A", "B", (0, 0, 0), Symbol::None);
            p.style.fill = Some(Rgba(9, 9, 9, 255));
            p
        }],
    )]);
    let l = lay(&g, &books);
    assert!(
        !l.warnings.iter().any(|w| w.message.contains("text cell")),
        "{:?}",
        l.warnings
    );
    assert_eq!(
        filled_rects(&l.scene, (9, 9, 9)).len(),
        3,
        "{:?}",
        l.warnings
    );
}

#[test]
fn text_only_y_column_is_a_warning_not_an_error() {
    let mut books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![]),
    ]);
    books[0].sheets[0].columns[1].data = ColumnData::Text(vec!["a".into(), "b".into()]);
    let g = graph(vec![layer(
        frame(),
        axis(0.0, 4.0, "x"),
        axis(0.0, 4.0, "y"),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
    )]);
    let l = lay(&g, &books);
    assert!(
        l.warnings
            .iter()
            .any(|w| w.message.contains("holds only text; plot not drawn")),
        "{:?}",
        l.warnings
    );
}

#[test]
fn category_names_label_the_row_positions() {
    let books = book(vec![col("B", Designation::Y, vec![3.0, 1.0, 2.0])]);
    let mut x = axis(0.5, 3.5, "");
    x.categories = Some(Categories::Names(vec![
        "C20".into(),
        "C24".into(),
        "C35".into(),
    ]));
    let mut p = plot(PlotKind::Column, "A", "B", (0, 0, 0), Symbol::None);
    p.x = None;
    let g = graph(vec![layer(frame(), x, axis(0.0, 4.0, ""), vec![p])]);
    let t = texts(&lay(&g, &books).scene);
    for name in ["C20", "C24", "C35"] {
        assert!(t.iter().any(|s| s == name), "{name} missing in {t:?}");
    }
}

/// A crafted range of a billion categories asks for at most the names plus one tick.
#[test]
fn category_ticks_are_bounded_by_the_names() {
    let books = book(vec![col("B", Designation::Y, vec![1.0, 2.0])]);
    let mut x = axis(-1e9, 1e9, "");
    x.categories = Some(Categories::Names(vec!["a".into(), "b".into()]));
    let mut p = plot(PlotKind::Column, "A", "B", (0, 0, 0), Symbol::None);
    p.x = None;
    let g = graph(vec![layer(frame(), x, axis(0.0, 4.0, ""), vec![p])]);
    let t = texts(&lay(&g, &books).scene);
    assert!(t.len() < 20, "{} texts", t.len());
}

#[test]
fn hidden_opposite_axis_line_draws_no_far_side() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![1.0, 2.0]),
    ]);
    let count = |shown: bool| {
        let mut x = axis(0.0, 3.0, "");
        let mut y = axis(0.0, 3.0, "");
        x.opposite.shown = shown;
        y.opposite.shown = shown;
        let g = graph(vec![layer(
            frame(),
            x,
            y,
            vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
        )]);
        lay(&g, &books)
            .scene
            .items
            .iter()
            .map(|it| match it {
                Item::Path { commands, .. } => commands.len(),
                _ => 0,
            })
            .sum::<usize>()
    };
    assert!(count(false) < count(true));
}

#[test]
fn fixed_decimals_from_the_file() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![0.2, 0.8]),
    ]);
    let mut y = axis(0.0, 1.0, "");
    y.major_step = Some(0.2);
    y.format.decimals = Some(2);
    let g = graph(vec![layer(
        frame(),
        axis(0.0, 3.0, ""),
        y,
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
    )]);
    let t = texts(&lay(&g, &books).scene);
    assert!(t.iter().any(|s| s == "0.40"), "{t:?}");
    assert!(t.iter().any(|s| s == "1.00"), "{t:?}");
}

#[test]
fn legend_name_modes() {
    let mut books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![1.0, 2.0]),
    ]);
    let c = &mut books[0].sheets[0].columns[1];
    c.long_name = "Current".into();
    c.comments = "Area del electrodo".into();
    let legend = |text: &str| {
        let mut l = layer(
            frame(),
            axis(0.0, 3.0, ""),
            axis(0.0, 3.0, ""),
            vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
        );
        l.legend = Some(TextLabel {
            text: text.into(),
            ..TextLabel::default()
        });
        texts(&lay(&graph(vec![l]), &books).scene)
    };
    assert!(
        legend("%(1)")
            .iter()
            .any(|s| s.contains("Area del electrodo"))
    );
    assert!(legend("%(1,@LG)").iter().any(|s| s.contains("Current")));
    assert!(
        legend("%(1,@C)")
            .iter()
            .any(|s| s == "B" || s.ends_with(" B"))
    );
}

#[test]
fn spline_connections_draw_curves() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0]),
        col("B", Designation::Y, vec![1.0, 3.0, 2.0, 3.0]),
    ]);
    for connect in [Connect::Spline, Connect::BSpline, Connect::Bezier] {
        let mut p = plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None);
        p.style.connect = connect;
        let g = graph(vec![layer(
            frame(),
            axis(0.0, 5.0, ""),
            axis(0.0, 4.0, ""),
            vec![p],
        )]);
        let curves = lay(&g, &books)
            .scene
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Path { commands, .. } => Some(commands),
                _ => None,
            })
            .flatten()
            .filter(|c| matches!(c, PathCommand::CubicTo(..)))
            .count();
        assert!(curves >= 1, "{connect:?}");
    }
}

/// Values 1..9: empirical distribution with averaging (Origin's default) gives quartiles 3 and
/// 7, median 5; the box spans 3..7.
#[test]
fn box_chart_spans_the_quartiles() {
    let books = book(vec![col(
        "B",
        Designation::Y,
        (1..=9).map(f64::from).collect(),
    )]);
    let mut p = plot(PlotKind::Box, "A", "B", (0, 0, 0), Symbol::None);
    p.x = None;
    p.style.fill = Some(Rgba(10, 20, 30, 255));
    let (fy, fh) = (20.0, 160.0);
    let g = graph(vec![layer(
        (40.0, fy, 220.0, fh),
        axis(0.0, 2.0, ""),
        axis(0.0, 10.0, ""),
        vec![p],
    )]);
    let l = lay(&g, &books);
    let rects = filled_rects(&l.scene, (10, 20, 30));
    assert_eq!(rects.len(), 1, "{rects:?}");
    let to_y = |v: f64| fy + fh - v / 10.0 * fh;
    assert!((rects[0].0 - to_y(7.0)).abs() < 1e-6, "{rects:?}");
    assert!((rects[0].1 - to_y(3.0)).abs() < 1e-6, "{rects:?}");
}

#[test]
fn stacked_columns_stand_on_each_other() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0]),
        col("B", Designation::Y, vec![2.0]),
        col("C", Designation::Y, vec![3.0]),
    ]);
    let mut a = plot(PlotKind::StackedColumn, "A", "B", (1, 1, 1), Symbol::None);
    let mut b = plot(PlotKind::StackedColumn, "A", "C", (2, 2, 2), Symbol::None);
    a.style.fill = Some(Rgba(1, 1, 1, 255));
    b.style.fill = Some(Rgba(2, 2, 2, 255));
    let (fy, fh) = (20.0, 160.0);
    let g = graph(vec![layer(
        (40.0, fy, 220.0, fh),
        axis(0.0, 2.0, ""),
        axis(0.0, 10.0, ""),
        vec![a, b],
    )]);
    let s = lay(&g, &books).scene;
    let to_y = |v: f64| fy + fh - v / 10.0 * fh;
    let lower = filled_rects(&s, (1, 1, 1));
    let upper = filled_rects(&s, (2, 2, 2));
    assert!((lower[0].0 - to_y(2.0)).abs() < 1e-6, "{lower:?}");
    assert!((upper[0].1 - to_y(2.0)).abs() < 1e-6, "{upper:?}");
    assert!((upper[0].0 - to_y(5.0)).abs() < 1e-6, "{upper:?}");
}

#[test]
fn stacked_columns_stack_positive_up_and_negative_down() {
    // Origin stacks the positive values of a row upward and the negative ones downward, each
    // from zero: a temperature of 60 over an energy of -1000 stands on zero, not on -1000.
    let books = book(vec![
        col("A", Designation::X, vec![1.0]),
        col("B", Designation::Y, vec![-5.0]),
        col("C", Designation::Y, vec![3.0]),
        col("D", Designation::Y, vec![-2.0]),
    ]);
    let mut a = plot(PlotKind::StackedColumn, "A", "B", (1, 1, 1), Symbol::None);
    let mut b = plot(PlotKind::StackedColumn, "A", "C", (2, 2, 2), Symbol::None);
    let mut c = plot(PlotKind::StackedColumn, "A", "D", (3, 3, 3), Symbol::None);
    a.style.fill = Some(Rgba(1, 1, 1, 255));
    b.style.fill = Some(Rgba(2, 2, 2, 255));
    c.style.fill = Some(Rgba(3, 3, 3, 255));
    let (fy, fh) = (20.0, 160.0);
    let g = graph(vec![layer(
        (40.0, fy, 220.0, fh),
        axis(0.0, 2.0, ""),
        axis(-10.0, 10.0, ""),
        vec![a, b, c],
    )]);
    let s = lay(&g, &books).scene;
    let to_y = |v: f64| fy + fh / 2.0 - v / 20.0 * fh;
    let near = |r: &[(f64, f64)], top: f64, bottom: f64| {
        (r[0].0 - to_y(top)).abs() < 1e-6 && (r[0].1 - to_y(bottom)).abs() < 1e-6
    };
    let (ra, rb, rc) = (
        filled_rects(&s, (1, 1, 1)),
        filled_rects(&s, (2, 2, 2)),
        filled_rects(&s, (3, 3, 3)),
    );
    assert!(near(&ra, 0.0, -5.0), "{ra:?}");
    assert!(near(&rb, 3.0, 0.0), "{rb:?}");
    assert!(near(&rc, -5.0, -7.0), "{rc:?}");
}

#[test]
fn a_zero_length_break_gives_each_side_its_own_scale_and_step() {
    // Graph "Y Axis Break with Zero Gap & Different Scale Before/After the Break": 0..0 at 50 %
    // with a step of 10 after it on a -1000..80 axis.
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![-800.0, -400.0]),
        col("C", Designation::Y, vec![60.0, 30.0]),
    ]);
    let mut a = plot(PlotKind::Column, "A", "B", (1, 1, 1), Symbol::None);
    let mut b = plot(PlotKind::Column, "A", "C", (2, 2, 2), Symbol::None);
    a.style.fill = Some(Rgba(1, 1, 1, 255));
    b.style.fill = Some(Rgba(2, 2, 2, 255));
    let mut y = axis(-1000.0, 80.0, "");
    y.major_step = Some(500.0);
    y.breaks = vec![AxisBreak {
        from: 0.0,
        to: 0.0,
        position: 0.5,
        step_after: Some(20.0),
        ..AxisBreak::default()
    }];
    let (fy, fh) = (20.0, 160.0);
    let g = graph(vec![layer(
        (40.0, fy, 220.0, fh),
        axis(0.0, 3.0, ""),
        y,
        vec![a, b],
    )]);
    let out = lay(&g, &books);
    assert!(out.warnings.iter().all(|w| !w.message.contains("break")));
    let mid = fy + fh / 2.0;
    let low = filled_rects(&out.scene, (1, 1, 1));
    let high = filled_rects(&out.scene, (2, 2, 2));
    // Each segment draws every bar under its own clip. The positive bar rises from the break
    // line over the upper half (60 of 80 is 3/4 of it), the negative one hangs from it over the
    // lower half (-800 of -1000 is 4/5 of it).
    let has = |r: &[(f64, f64)], top: f64, bottom: f64| {
        r.iter()
            .any(|p| (p.0 - top).abs() < 1e-6 && (p.1 - bottom).abs() < 1e-6)
    };
    assert!(has(&high, mid - 0.75 * fh / 2.0, mid), "{high:?}");
    assert!(has(&low, mid, mid + 0.8 * fh / 2.0), "{low:?}");
    let t = texts(&out.scene);
    assert!(t.iter().any(|s| s == "60"), "{t:?}");
    assert!(t.iter().any(|s| s == "-500" || s == "\u{2212}500"), "{t:?}");
}

#[test]
fn tight_tick_labels_of_a_segment_are_thinned_with_a_gap() {
    // A fixed step of 100 over 300 units in 120 pt: the labels would touch. Every n-th one is
    // shown, so no two are closer than a gap.
    let books = book(vec![
        col("X", Designation::X, vec![0.0, 300.0]),
        col("Y", Designation::Y, vec![1.0, 2.0]),
    ]);
    let mut x = axis(0.0, 3000.0, "");
    x.major_step = Some(100.0);
    let l = layer(
        (40.0, 20.0, 120.0, 100.0),
        x,
        axis(0.0, 3.0, ""),
        vec![plot(PlotKind::Line, "X", "Y", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books);
    let mut at: Vec<(f64, f64)> = out
        .scene
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Text { at, runs, .. } if at.y > 120.0 && runs[0].text.parse::<f64>().is_ok() => {
                Some((at.x, runs[0].text.len() as f64))
            }
            _ => None,
        })
        .collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(at.len() >= 2, "{at:?}");
    // equal steps, and a gap of at least 4 pt between the label boxes (the approximate font is
    // 0.55 em wide)
    let step = at[1].0 - at[0].0;
    assert!(step > 100.0 / 3000.0 * 120.0 * 1.5, "{at:?}");
    for w in at.windows(2) {
        assert!((w[1].0 - w[0].0 - step).abs() < 1e-6, "{at:?}");
    }
}

#[test]
fn formula_labels_off_their_step_are_reported() {
    let said = |formula: &str| {
        let mut y = axis(-3.354, -0.4, "");
        y.major_step = Some(0.5);
        y.label_formula = Some(formula.into());
        let l = layer(
            (40.0, 20.0, 200.0, 300.0),
            axis(0.0, 4.0, ""),
            y,
            Vec::new(),
        );
        let out = lay(&graph(vec![l]), &book(Vec::new()));
        out.warnings
            .iter()
            .any(|w| w.message.contains("anchor tick"))
    };
    assert!(said("X+1.877"));
    assert!(!said("X+2"));
}

#[test]
fn a_legend_hanging_over_the_page_edge_grows_the_scene_to_hold_it() {
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    // x = 1.1 of the frame is 260 on a page 300 wide; a 20 pt legend line is wider than 40 pt.
    l.legend = Some(TextLabel {
        x: 1.1,
        y: 0.1,
        size: 20.0,
        ..TextLabel::default()
    });
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("C", Designation::Y, vec![1.0, 2.0]),
    ]);
    let out = lay(&graph(vec![l]), &books);
    assert!(out.scene.width > 300.0, "{}", out.scene.width);
    assert_eq!(out.scene.height, 220.0);
}

#[test]
fn a_legend_longer_than_the_page_leaves_the_page_its_size() {
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None); 30],
    );
    l.legend = Some(TextLabel {
        x: 1.1,
        y: 0.1,
        size: 20.0,
        ..TextLabel::default()
    });
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("C", Designation::Y, vec![1.0, 2.0]),
    ]);
    let out = lay(&graph(vec![l]), &books);
    assert_eq!((out.scene.width, out.scene.height), (300.0, 220.0));
}
