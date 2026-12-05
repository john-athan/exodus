//! Axis factors and sides, plot offsets, hollow and absent symbols, and legend text.

mod common;
use common::*;
use ordinate_model::*;
use ordinate_plot::*;
use ordinate_scene::{ApproxMetrics, Item, PathCommand, Point, Scene};

fn graph(layers: Vec<Layer>) -> Graph {
    Graph {
        name: "G".into(),
        label: String::new(),
        width: 300.0,
        height: 220.0,
        layers,
    }
}

fn lay(g: &Graph, books: &[Workbook]) -> Layout {
    layout_with_warnings(g, &data(books), &ApproxMetrics).unwrap()
}

/// Every text item: its plain text and anchor.
fn texts(s: &Scene) -> Vec<(String, Point)> {
    s.items
        .iter()
        .filter_map(|it| match it {
            Item::Text { at, runs, .. } => {
                Some((runs.iter().map(|r| r.text.as_str()).collect(), *at))
            }
            _ => None,
        })
        .collect()
}

fn books() -> Vec<Workbook> {
    book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0]),
        col("B", Designation::Y, vec![1e-10, 1.5e-9, 2.4e-9]),
        col("C", Designation::Y, vec![1.0, 2.0, 3.0]),
    ])
}

#[test]
fn a_factor_divides_the_tick_labels_only() {
    let mut y = axis(0.0, 2.5e-9, "t (ns)");
    y.factor = Some(1e-9);
    y.major_step = Some(0.5e-9);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        y,
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books());
    let t: Vec<String> = texts(&out.scene).into_iter().map(|(s, _)| s).collect();
    for label in ["0", "0.5", "1", "1.5", "2", "2.5"] {
        assert!(t.iter().any(|s| s == label), "{label} not in {t:?}");
    }
    // The 2.5 label sits at the top of the frame: positions follow the data values.
    let top = texts(&out.scene)
        .into_iter()
        .find(|(s, _)| s == "2.5")
        .unwrap()
        .1;
    assert!((top.y - 20.0).abs() < 1e-9, "{top:?}");
}

#[test]
fn far_sides_put_labels_above_and_right() {
    let mut x = axis(0.0, 4.0, "top");
    x.side = AxisSide::Top;
    let mut y = axis(0.0, 4.0, "right");
    y.side = AxisSide::Right;
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        x,
        y,
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books());
    let t = texts(&out.scene);
    let at = |name: &str| t.iter().find(|(s, _)| s == name).unwrap().1;
    // Frame: x 40..240, y 20..170.
    assert!(at("top").y < 20.0);
    assert!(at("right").x > 240.0);
    let numbers: Vec<Point> = t
        .iter()
        .filter(|(s, _)| s.parse::<f64>().is_ok())
        .map(|(_, p)| *p)
        .collect();
    assert!(!numbers.is_empty());
    assert!(
        numbers.iter().all(|p| p.y < 20.0 || p.x > 240.0),
        "{numbers:?}"
    );
}

#[test]
fn hidden_tick_labels_keep_the_ticks() {
    let mut x = axis(0.0, 4.0, "");
    x.tick_labels_hidden = true;
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books());
    // Only the y axis has labels: all at the left of the frame.
    assert!(texts(&out.scene).iter().all(|(_, p)| p.x < 40.0));
}

#[test]
fn an_offset_moves_the_plot_not_the_data() {
    let mut p = plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None);
    p.y_offset = 1.0;
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![p],
    );
    let out = lay(&graph(vec![l]), &books());
    let first = out.scene.items.iter().find_map(|it| match it {
        Item::Path { commands, .. } => match commands.first() {
            Some(PathCommand::MoveTo(p)) if (p.x - 90.0).abs() < 1e-9 => Some(*p),
            _ => None,
        },
        _ => None,
    });
    // x = 1 at 40 + 50; y = 1 + 1 = 2 at 170 - 75.
    assert_eq!(first, Some(Point { x: 90.0, y: 95.0 }));
}

#[test]
fn hollow_symbols_are_stroked_and_none_draws_nothing() {
    let mut hollow = plot(PlotKind::Scatter, "A", "C", (9, 9, 9), Symbol::Circle);
    hollow.style.symbol_hollow = true;
    let none = plot(PlotKind::Scatter, "A", "C", (7, 7, 7), Symbol::None);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![hollow, none],
    );
    let out = lay(&graph(vec![l]), &books());
    let mut found = false;
    for it in &out.scene.items {
        if let Item::Path { stroke, fill, .. } = it {
            if stroke.as_ref().is_some_and(|s| s.color.r == 9) {
                assert!(fill.is_none());
                found = true;
            }
            assert!(stroke.as_ref().is_none_or(|s| s.color.r != 7));
            assert!(fill.is_none_or(|f| f.r != 7));
        }
    }
    assert!(found);
}

#[test]
fn legend_text_names_plots_by_number_and_layer() {
    let books = books();
    let mut a = plot(PlotKind::Line, "A", "B", (200, 0, 0), Symbol::None);
    a.name = "Book1_B".into();
    let b = plot(PlotKind::Scatter, "A", "C", (0, 0, 200), Symbol::Square);
    let mut l1 = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![a],
    );
    l1.legend = Some(TextLabel {
        text: "Header\r\n\\l(1) %(1)\r\n\\l(2.1, Size: 10 ) %(2.1,@LG)\r\n%(9)".into(),
        x: 0.5,
        y: 3.5,
        size: 0.0,
    });
    let l2 = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![b],
    );
    let out = lay(&graph(vec![l1, l2]), &books);
    let t: Vec<String> = texts(&out.scene).into_iter().map(|(s, _)| s).collect();
    for want in ["Header", "B", "C", "%(9)"] {
        assert!(t.iter().any(|s| s == want), "{want} not in {t:?}");
    }
    assert!(
        out.warnings.iter().any(|w| w.message.contains("%(9)")),
        "{:?}",
        out.warnings
    );
    // The sample of layer 2's plot is drawn: its symbols are one path, the sample another.
    let blue_fill = out
        .scene
        .items
        .iter()
        .filter(|it| matches!(it, Item::Path { fill: Some(f), .. } if f.b == 200))
        .count();
    assert_eq!(
        blue_fill, 2,
        "one path of data symbols and one legend sample"
    );
}
