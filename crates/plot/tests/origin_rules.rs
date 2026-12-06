//! Origin's drawing rules decoded from the corpus thumbnails: mixed and text columns,
//! categorical axes, axis lines and tick directions, fixed decimals, legend name modes, line
//! connections, box charts and stacked columns. Each rule carries its corpus evidence in the
//! code it tests; these tests pin the behaviour with crafted data.

mod common;
use common::*;
use ordinate_model::*;
use ordinate_plot::*;
use ordinate_scene::{ApproxMetrics, Item, PathCommand, Scene};

fn graph(layers: Vec<Layer>) -> Graph {
    Graph {
        id: Default::default(),
        name: "G".into(),
        label: String::new(),
        width: 300.0,
        height: 220.0,
        layers,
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

/// Values 1..9: quartiles 2.5 and 7.5 by rank p (n + 1), median 5; the box spans 2.5..7.5.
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
    assert!((rects[0].0 - to_y(7.5)).abs() < 1e-6, "{rects:?}");
    assert!((rects[0].1 - to_y(2.5)).abs() < 1e-6, "{rects:?}");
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
