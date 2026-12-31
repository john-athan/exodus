//! Axis factors and sides, plot offsets, hollow and absent symbols, and legend text.

mod common;
use common::*;
use exodus_model::*;
use exodus_plot::*;
use exodus_scene::{ApproxMetrics, Item, LineCap, PathCommand, Point, Scene};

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
        x: 0.125,
        y: 0.125,
        size: 0.0,
        ..TextLabel::default()
    });
    let l2 = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![b],
    );
    let out = lay(&graph(vec![l1, l2]), &books);
    let t: Vec<String> = texts(&out.scene).into_iter().map(|(s, _)| s).collect();
    for want in ["Header", "B", "C"] {
        assert!(t.iter().any(|s| s == want), "{want} not in {t:?}");
    }
    // A code that names no plot is not drawn, only warned.
    assert!(!t.iter().any(|s| s.contains("%(")), "{t:?}");
    assert!(
        out.warnings.iter().any(|w| w.message.contains("%(9)")),
        "{:?}",
        out.warnings
    );
    // The sample of layer 2's plot is drawn: a path for each of its three symbols, and one
    // for the sample.
    let blue_fill = out
        .scene
        .items
        .iter()
        .filter(|it| matches!(it, Item::Path { fill: Some(f), .. } if f.b == 200))
        .count();
    assert_eq!(blue_fill, 4, "three data symbols and one legend sample");
}

/// The box of the first legend: the first white-filled path.
fn legend_box(s: &Scene) -> Vec<PathCommand> {
    s.items
        .iter()
        .find_map(|it| match it {
            Item::Path {
                commands,
                fill: Some(f),
                ..
            } if (f.r, f.g, f.b) == (255, 255, 255) => Some(commands.clone()),
            _ => None,
        })
        .expect("legend box")
}

#[test]
fn a_range_edit_does_not_move_the_legend_or_a_text() {
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    l.legend = Some(TextLabel {
        text: "\\l(1) %(1)".into(),
        x: 0.6,
        y: 0.1,
        size: 8.0,
        ..TextLabel::default()
    });
    l.texts.push(TextLabel {
        text: "note".into(),
        x: 0.2,
        y: 0.5,
        ..TextLabel::default()
    });
    let before = lay(&graph(vec![l.clone()]), &books());
    // The range of 1482093 R0-2 Graph2 after an edit: the legend used to vanish.
    l.x.from = -50.0;
    l.x.to = 356.0;
    l.y.from = 2.0;
    l.y.to = 3.0;
    let after = lay(&graph(vec![l]), &books());
    assert_eq!(legend_box(&before.scene), legend_box(&after.scene));
    assert_eq!(
        legend_box(&after.scene)[0],
        PathCommand::MoveTo(Point { x: 160.0, y: 35.0 })
    );
    let note = |s: &Scene| texts(s).into_iter().find(|(t, _)| t == "note").unwrap().1;
    assert_eq!(note(&before.scene), note(&after.scene));
    assert_eq!(note(&after.scene), Point { x: 80.0, y: 95.0 });
}

#[test]
fn a_legend_stored_off_the_page_is_not_drawn() {
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    // Page 300 wide: x = 1.4 of the frame is 320, right of the page.
    l.legend = Some(TextLabel {
        x: 1.4,
        y: 0.1,
        ..TextLabel::default()
    });
    let out = lay(&graph(vec![l]), &books());
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("moved off the page"))
    );
    assert!(!out.scene.items.iter().any(
        |it| matches!(it, Item::Path { fill: Some(f), .. } if (f.r, f.g, f.b) == (255, 255, 255))
    ));
}

#[test]
fn an_offset_axis_moves_outward_with_its_labels() {
    let mut y = axis(0.0, 4.0, "right");
    y.side = AxisSide::Right;
    y.position = AxisPosition::Offset(0.1);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        y,
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books());
    // Frame right edge 240, moved by 10 % of the width 200: tick labels start right of 260.
    let numbers: Vec<Point> = texts(&out.scene)
        .into_iter()
        .filter(|(s, _)| s.parse::<f64>().is_ok())
        .map(|(_, p)| p)
        .filter(|p| p.x > 240.0)
        .collect();
    assert!(!numbers.is_empty());
    assert!(numbers.iter().all(|p| p.x > 260.0), "{numbers:?}");
    let mut x = axis(0.0, 4.0, "");
    x.position = AxisPosition::At(2.0);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books());
    // The x axis crosses y = 2, the middle of the frame (y 95): its labels hang below it.
    let xs: Vec<Point> = texts(&out.scene)
        .into_iter()
        .filter(|(s, _)| s.parse::<f64>().is_ok())
        .map(|(_, p)| p)
        .filter(|p| p.x > 40.0)
        .collect();
    assert!(xs.iter().any(|p| p.y > 95.0 && p.y < 110.0), "{xs:?}");
}

#[test]
fn grouped_columns_carry_their_error_bars_and_edge_symbols_are_whole() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0]),
        col("B", Designation::Y, vec![1.0, 2.0, 3.0]),
        col("C", Designation::Y, vec![2.0, 1.0, 2.0]),
        col("E", Designation::YError, vec![0.5, 0.5, 0.5]),
    ]);
    let mut a = plot(PlotKind::Column, "A", "B", (200, 0, 0), Symbol::None);
    a.y_error = Some(cref("E"));
    let mut b = plot(PlotKind::Column, "A", "C", (0, 0, 200), Symbol::None);
    b.y_error = Some(cref("E"));
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![a, b],
    );
    let out = lay(&graph(vec![l]), &books);
    // Columns: category x = 1 at 90, slot 0.8 * 50 = 40, two columns of 20 centred at 80 and
    // 100. The error bars (stroked in the plot colour, no fill) stand at those centres.
    let bar_x = |r: u8| {
        out.scene.items.iter().find_map(|it| match it {
            Item::Path {
                commands,
                stroke: Some(s),
                fill: None,
            } if s.color.r == r => match commands[0] {
                PathCommand::MoveTo(p) => Some(p.x),
                _ => None,
            },
            _ => None,
        })
    };
    assert_eq!(bar_x(200), Some(80.0));
    assert_eq!(bar_x(0), Some(100.0));
    // A symbol at x = 4, the right frame edge (240): drawn in a clip wider than the frame.
    let books = book(vec![
        col("A", Designation::X, vec![4.0]),
        col("B", Designation::Y, vec![2.0]),
    ]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Scatter, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(vec![l]), &books);
    let clips: Vec<_> = out
        .scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::PushClip(r) => Some(*r),
            _ => None,
        })
        .collect();
    let last = clips.last().unwrap();
    assert!(last.x + last.width >= 240.0 + 3.5, "{clips:?}");
}

#[test]
fn free_text_with_plot_samples_draws_them_without_a_box() {
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 200), Symbol::None)],
    );
    l.texts.push(TextLabel {
        text: "\\l(1) fit".into(),
        x: 0.1,
        y: 0.1,
        ..TextLabel::default()
    });
    let out = lay(&graph(vec![l]), &books());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(texts(&out.scene).iter().any(|(t, _)| t == "fit"));
    assert!(!texts(&out.scene).iter().any(|(t, _)| t.contains("\\l")));
    // A sample line in the plot colour, and no white legend box.
    assert!(out.scene.items.iter().any(
        |it| matches!(it, Item::Path { stroke: Some(s), .. } if (s.color.r, s.color.b) == (0, 200))
    ));
    assert!(!out.scene.items.iter().any(
        |it| matches!(it, Item::Path { fill: Some(f), .. } if (f.r, f.g, f.b) == (255, 255, 255))
    ));
}

fn red_blue_books() -> Vec<Workbook> {
    books()
}

#[test]
fn several_samples_on_one_legend_line_are_all_drawn() {
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![
            plot(PlotKind::Line, "A", "B", (200, 0, 0), Symbol::None),
            plot(PlotKind::Line, "A", "C", (0, 0, 200), Symbol::None),
        ],
    );
    l.legend = Some(TextLabel {
        text: "\\b(\\l(1) first \\l(2) second)".into(),
        x: 0.1,
        y: 0.1,
        ..TextLabel::default()
    });
    let out = lay(&graph(vec![l]), &red_blue_books());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // Each colour: the data line and one legend sample.
    for (r, b) in [(200, 0), (0, 200)] {
        let n = out
            .scene
            .items
            .iter()
            .filter(|it| matches!(it, Item::Path { stroke: Some(s), .. } if (s.color.r, s.color.b) == (r, b)))
            .count();
        assert_eq!(n, 2, "colour {r},{b}");
    }
    let t = texts(&out.scene);
    let a = t.iter().find(|(s, _)| s == "first").expect("first");
    let b = t.iter().find(|(s, _)| s == "second").expect("second");
    assert_eq!(a.1.y, b.1.y);
    assert!(b.1.x > a.1.x);
}

#[test]
fn a_stored_step_does_not_fix_log_ticks_and_labels_never_overlap() {
    // 16144462 Fig-7 (i): a log axis 1.6e7 to 8e7 stores the linear step 2e7.
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![2e7, 7e7]),
    ]);
    let mut y = axis(1.56e7, 8e7, "");
    y.scale = Scale::Log10;
    y.major_step = Some(2e7);
    let l = layer(
        (40.0, 20.0, 200.0, 114.0),
        axis(0.0, 4.0, ""),
        y,
        vec![plot(PlotKind::Scatter, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(vec![l]), &books);
    let mut ys: Vec<f64> = texts(&out.scene)
        .into_iter()
        .filter(|(_, p)| p.x < 40.0)
        .map(|(_, p)| p.y)
        .collect();
    ys.sort_by(f64::total_cmp);
    assert!((1..=3).contains(&ys.len()), "{ys:?}");
    // Linear axis, absurdly dense stored step: labels are left out, not stacked.
    let mut x = axis(0.0, 100.0, "");
    x.major_step = Some(1.0);
    let l = layer(
        (40.0, 20.0, 200.0, 114.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books);
    let mut xs: Vec<f64> = texts(&out.scene)
        .into_iter()
        .filter(|(_, p)| p.y > 134.0)
        .map(|(_, p)| p.x)
        .collect();
    xs.sort_by(f64::total_cmp);
    assert!(xs.len() >= 3 && xs.len() < 60, "{}", xs.len());
    assert!(xs.windows(2).all(|w| w[1] - w[0] >= 8.0), "{xs:?}");
}

#[test]
fn a_stored_title_offset_places_the_title() {
    let mut x = axis(0.0, 4.0, "Title");
    x.tick_labels_hidden = true;
    x.title_offset = Some(40.0);
    let l = layer(
        (40.0, 20.0, 200.0, 100.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books());
    let t = texts(&out.scene);
    let title = t.iter().find(|(s, _)| s == "Title").expect("title");
    // Frame bottom 120, title's top edge 40 pt below it.
    assert!((title.1.y - 160.0).abs() < 1e-9, "{:?}", title.1);
}

#[test]
fn a_stored_step_with_too_many_ticks_falls_back_to_an_automatic_step() {
    // 21960974 KineticsAtMinimumBiexp: the stored x step would give about 14420 ticks. The graph
    // is still drawn, with automatic ticks, and the warning names the stored step.
    let books = book(vec![
        col("A", Designation::X, vec![0.0, 14420.0]),
        col("B", Designation::Y, vec![1.0, 2.0]),
    ]);
    let mut x = axis(0.0, 14420.0, "");
    x.major_step = Some(1.0);
    let l = layer(
        (40.0, 20.0, 200.0, 114.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::None)],
    );
    let out = lay(&graph(vec![l]), &books);
    let xs: Vec<String> = texts(&out.scene)
        .into_iter()
        .filter(|(_, p)| p.y > 134.0)
        .map(|(s, _)| s)
        .collect();
    assert!((2..=10).contains(&xs.len()), "{xs:?}");
    assert!(xs.iter().any(|s| s == "0"), "{xs:?}");
    let w: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.message.contains("stored major step 1 "))
        .collect();
    assert_eq!(w.len(), 1, "{:?}", out.warnings);
    assert_eq!(w[0].context, "layer 0 x axis");
    assert!(w[0].message.contains("14420 ticks"), "{}", w[0].message);
}

#[test]
fn a_tabbed_text_lines_up_its_columns_inside_its_stored_box() {
    // Origin's analysis "Results" box (13959907 Graph33): a tab starts a column, the cells line
    // up across lines, and the stored outline and fill make a framed white box.
    let books = books();
    let mut l = layer(
        (40.0, 20.0, 200.0, 114.0),
        axis(1.0, 3.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (0, 0, 0), Symbol::None)],
    );
    l.texts.push(TextLabel {
        text: "Results\r\n  Area\t250.45\r\n  Max Height\t119.2\r\n".into(),
        x: 0.1,
        y: 0.1,
        size: 10.0,
        frame: Some(TextFrame {
            border: Some(Rgba(0, 0, 0, 255)),
            width: 1.0,
            fill: Some(Rgba(255, 255, 255, 255)),
        }),
        ..TextLabel::default()
    });
    let out = lay(&graph(vec![l]), &books);
    let t = texts(&out.scene);
    let at = |s: &str| t.iter().find(|(x, _)| x == s).map(|(_, p)| *p).expect(s);
    let (a, b) = (at("250.45"), at("119.2"));
    assert!((a.x - b.x).abs() < 1e-9, "{a:?} {b:?}");
    assert!(a.x > at("  Max Height").x + 40.0, "{a:?}");
    assert!(b.y > a.y);
    let boxed = out.scene.items.iter().any(|it| {
        matches!(it, Item::Path { stroke: Some(s), fill: Some(f), .. }
            if s.width == 1.0 && (f.r, f.g, f.b) == (255, 255, 255))
    });
    assert!(boxed, "no framed white box");
}

#[test]
fn line_symbol_plots_draw_symbols_in_their_own_colour() {
    // 19160428 C_T_H0: a black line through blue symbols.
    let books = books();
    let mut p = plot(PlotKind::LineSymbol, "A", "C", (0, 0, 0), Symbol::Square);
    p.style.symbol_color = Some(Rgba(0, 0, 255, 255));
    let l = layer(
        (40.0, 20.0, 200.0, 114.0),
        axis(1.0, 3.0, ""),
        axis(0.0, 4.0, ""),
        vec![p],
    );
    let out = lay(&graph(vec![l]), &books);
    let blue = |c: &exodus_scene::Color| (c.r, c.g, c.b) == (0, 0, 255);
    let (mut lines, mut symbols) = (0, 0);
    for it in &out.scene.items {
        if let Item::Path { stroke, fill, .. } = it {
            if stroke
                .as_ref()
                .is_some_and(|s| s.width > 0.0 && !blue(&s.color))
                && fill.is_none()
            {
                lines += 1;
            }
            if fill.as_ref().is_some_and(blue) || stroke.as_ref().is_some_and(|s| blue(&s.color)) {
                symbols += 1;
            }
        }
    }
    assert!(symbols >= 3, "{symbols}");
    assert!(lines >= 1);
}

/// A legend's stored sample length and line width: 0.2 of the usual 2 font sizes and 5 times
/// the plot's line, with square ends inside the sample (`24688792` TGA Graph13).
#[test]
fn legend_sample_length_and_width() {
    let mut p = plot(PlotKind::Line, "A", "B", (200, 0, 0), Symbol::None);
    p.style.line_width = 3.0;
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![p],
    );
    let sample = |l: &exodus_model::Layer| {
        let out = lay(&graph(vec![l.clone()]), &books());
        out.scene
            .items
            .iter()
            .rev()
            .find_map(|it| match it {
                Item::Path {
                    commands,
                    stroke: Some(s),
                    ..
                } if s.color.r == 200 && commands.len() == 2 => Some((commands.clone(), s.clone())),
                _ => None,
            })
            .expect("sample")
    };
    l.legend = Some(TextLabel {
        text: "\\l(1) %(1)".into(),
        x: 0.5,
        y: 0.1,
        size: 10.0,
        ..TextLabel::default()
    });
    let (c, s) = sample(&l);
    let len = |c: &[PathCommand]| match (c[0], c[1]) {
        (PathCommand::MoveTo(a), PathCommand::LineTo(b)) => b.x - a.x,
        _ => panic!("{c:?}"),
    };
    assert_eq!((len(&c), s.width, s.cap), (20.0, 3.0, LineCap::Butt));
    let lg = l.legend.as_mut().unwrap();
    lg.sample_length = 0.2;
    lg.sample_width = 5.0;
    let (c, s) = sample(&l);
    // 4 pt of line plus 7.5 pt of square end at each side: 19 pt in all.
    assert_eq!((len(&c), s.width, s.cap), (4.0, 15.0, LineCap::Square));
}

#[test]
fn a_legend_entry_in_another_font_than_the_legend_has_no_space_in_front() {
    // 19151575 Fig3 Graph23: `\l(1)\f:Arial( 2 K)` in a legend set in Times New Roman.
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Line, "A", "C", (200, 0, 0), Symbol::None)],
    );
    l.legend = Some(TextLabel {
        text: "\\l(1)\\f:Arial( 2 K)".into(),
        x: 0.1,
        y: 0.1,
        font: Some(Font::TimesNewRoman),
        ..TextLabel::default()
    });
    let out = lay(&graph(vec![l]), &books());
    let t: Vec<String> = texts(&out.scene).into_iter().map(|(s, _)| s).collect();
    assert!(t.iter().any(|s| s == "2 K"), "{t:?}");
}
