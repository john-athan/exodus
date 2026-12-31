mod common;
use common::*;
use exodus_model::*;
use exodus_plot::*;
use exodus_scene::{ApproxMetrics, Item, PathCommand, Scene, Shift};

fn graph(l: Layer) -> Graph {
    Graph {
        id: Default::default(),
        name: "G".into(),
        label: String::new(),
        width: 300.0,
        height: 220.0,
        layers: vec![l],
        layout: None,
    }
}

fn lay(g: &Graph, books: &[Workbook]) -> Layout {
    layout_with_warnings(g, &data(books), &ApproxMetrics).unwrap()
}

/// All path items drawn inside clips (the plots), in order.
fn plot_paths(s: &Scene) -> Vec<&Vec<PathCommand>> {
    let mut inside = false;
    let mut out = Vec::new();
    for it in &s.items {
        match it {
            Item::PushClip(_) => inside = true,
            Item::PopClip => inside = false,
            Item::Path { commands, .. } if inside => out.push(commands),
            _ => {}
        }
    }
    out
}

fn count(cmds: &[PathCommand], f: impl Fn(&PathCommand) -> bool) -> usize {
    cmds.iter().filter(|c| f(c)).count()
}

#[test]
fn missing_values_break_the_line() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
        col(
            "B",
            Designation::Y,
            vec![1.0, 2.0, MISSING, 4.0, f64::NAN, 6.0],
        ),
    ]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 7.0, "x"),
        axis(0.0, 7.0, "y"),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 255), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let paths = plot_paths(&out.scene);
    assert_eq!(paths.len(), 1);
    let moves = count(paths[0], |c| matches!(c, PathCommand::MoveTo(_)));
    let lines = count(paths[0], |c| matches!(c, PathCommand::LineTo(_)));
    // runs: (1,2) (4) (6): three pen-downs, one segment
    assert_eq!(moves, 3);
    assert_eq!(lines, 1);
}

#[test]
fn missing_values_draw_no_symbol_and_are_not_zero() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0]),
        col("B", Designation::Y, vec![1.0, MISSING, 3.0]),
    ]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Scatter, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let paths = plot_paths(&out.scene);
    // a square symbol is one path, MoveTo + 3 LineTo + Close; two symbols expected
    assert_eq!(paths.len(), 2);
    assert!(
        paths
            .iter()
            .all(|p| count(p, |c| matches!(c, PathCommand::Close)) == 1)
    );
    // the y of every symbol corner is above the x axis (a value of 0 would sit on it)
    let base = 20.0 + 150.0;
    for c in paths.iter().flat_map(|p| p.iter()) {
        if let PathCommand::MoveTo(p) | PathCommand::LineTo(p) = c {
            assert!(p.y < base - 3.0);
        }
    }
}

#[test]
fn log_axis_skips_non_positive_values_and_warns() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0]),
        col("B", Designation::Y, vec![10.0, 0.0, -5.0, 1000.0]),
    ]);
    let mut y = axis(1.0, 10000.0, "");
    y.scale = Scale::Log10;
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, ""),
        y,
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let paths = plot_paths(&out.scene);
    assert_eq!(count(paths[0], |c| matches!(c, PathCommand::MoveTo(_))), 2);
    assert_eq!(count(paths[0], |c| matches!(c, PathCommand::LineTo(_))), 0);
    assert_eq!(out.warnings.len(), 1);
    assert!(out.warnings[0].message.contains("2 value(s) skipped"));
}

#[test]
fn unknown_column_is_an_error_not_an_empty_plot() {
    let books = book(vec![col("A", Designation::X, vec![1.0])]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, ""),
        axis(0.0, 5.0, ""),
        vec![plot(PlotKind::Line, "A", "Nope", (0, 0, 0), Symbol::Square)],
    );
    let e = layout(&graph(l), &data(&books), &ApproxMetrics).unwrap_err();
    assert!(e.to_string().contains("unknown column"), "{e}");
}

#[test]
fn bad_axis_ranges_are_errors() {
    let books = book(vec![col("A", Designation::X, vec![1.0])]);
    for (from, to) in [(f64::NAN, 1.0), (0.0, f64::INFINITY), (2.0, 2.0)] {
        let l = layer(
            (40.0, 20.0, 200.0, 150.0),
            axis(from, to, ""),
            axis(0.0, 5.0, ""),
            vec![],
        );
        assert!(layout(&graph(l), &data(&books), &ApproxMetrics).is_err());
    }
}

#[test]
fn columns_of_different_length_plot_the_common_rows() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0]),
        col("B", Designation::Y, vec![1.0, 2.0, 3.0]),
        col("E", Designation::YError, vec![0.5]),
    ]);
    let mut p = plot(PlotKind::Scatter, "A", "B", (0, 0, 0), Symbol::Square);
    p.y_error = Some(cref("E"));
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, ""),
        axis(0.0, 5.0, ""),
        vec![p],
    );
    let out = lay(&graph(l), &books);
    assert!(out.warnings.is_empty());
    let paths = plot_paths(&out.scene);
    // one error bar (two caps plus the bar), then three symbols, one path each (x has a
    // fourth value without a y); symbols are drawn after the plots so the frame does not cut
    // them
    assert_eq!(paths.len(), 4);
    assert_eq!(count(paths[0], |c| matches!(c, PathCommand::MoveTo(_))), 3);
    for p in &paths[1..] {
        assert_eq!(count(p, |c| matches!(c, PathCommand::Close)), 1);
    }
}

#[test]
fn column_substitution_in_titles() {
    let mut books = book(vec![
        col("A", Designation::X, vec![1.0]),
        col("B", Designation::Y, vec![1.0]),
    ]);
    let cols = &mut books[0].sheets[0].columns;
    cols[0].long_name = "Voltage".into();
    cols[0].units = "V".into();
    cols[1].units = "(a.u.)".into();
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, "%(?X)"),
        axis(0.0, 5.0, "%(?Y) / %(?X)"),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let texts: Vec<String> = out
        .scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"Voltage (V)".to_string()), "{texts:?}");
    // B has no long name (short name); its units already carry parentheses.
    assert!(
        texts.contains(&"B (a.u.) / Voltage (V)".to_string()),
        "{texts:?}"
    );
    assert!(out.warnings.is_empty());
}

/// `%(?Y,@LC)` names one part of the column, which may be empty; the text is then gone, not
/// drawn as the reference.
#[test]
fn a_title_reference_with_an_option_names_that_part() {
    let mut books = book(vec![
        col("A", Designation::X, vec![1.0]),
        col("B", Designation::Y, vec![1.0]),
    ]);
    books[0].sheets[0].columns[0].long_name = "Voltage".into();
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, "%(?X,@LL)!"),
        axis(0.0, 5.0, "%(?Y,@LC)"),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let texts: Vec<String> = out
        .scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"Voltage!".to_string()), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("%(")), "{texts:?}");
}

/// A plot over a categorical axis has no x; `%(?X)` names the category column.
#[test]
fn x_substitution_names_the_category_column() {
    let mut books = book(vec![
        col("A", Designation::X, vec![0.0]),
        col("B", Designation::Y, vec![1.0, 2.0]),
    ]);
    let a = &mut books[0].sheets[0].columns[0];
    a.data = exodus_model::ColumnData::Text(vec!["25".into(), "27".into()]);
    a.long_name = "Slit".into();
    let mut p = plot(PlotKind::Column, "A", "B", (0, 0, 0), Symbol::None);
    p.x = None;
    let mut x = axis(0.5, 2.5, "%(?X)");
    x.categories = Some(exodus_model::Categories::Column(cref("A")));
    let l = layer((40.0, 20.0, 200.0, 150.0), x, axis(0.0, 5.0, ""), vec![p]);
    let out = lay(&graph(l), &books);
    assert!(
        out.scene
            .items
            .iter()
            .any(|i| matches!(i, Item::Text { runs, .. } if runs[0].text == "Slit")),
        "{:?}",
        out.warnings
    );
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

/// Empty rows between groups take no category where the stored axis ends at the count of the
/// other rows; where it ends after the last row they stay as gaps.
#[test]
fn empty_category_rows_follow_the_stored_axis() {
    let m = exodus_model::MISSING;
    let mut books = book(vec![
        col("A", Designation::X, vec![0.0]),
        col("B", Designation::Y, vec![1.0, m, 2.0]),
    ]);
    books[0].sheets[0].columns[0].data =
        exodus_model::ColumnData::Text(vec!["one".into(), String::new(), "three".into()]);
    for (end, third) in [(2.5, 2.0), (3.5, 3.0)] {
        let mut p = plot(PlotKind::Column, "A", "B", (0, 0, 0), Symbol::None);
        p.x = None;
        let mut x = axis(0.5, end, "");
        x.categories = Some(exodus_model::Categories::Column(cref("A")));
        let l = layer((0.0, 0.0, 300.0, 150.0), x, axis(0.0, 5.0, ""), vec![p]);
        let texts = texts(&lay(&graph(l), &books).scene);
        let at = |name: &str| texts.iter().any(|t| t == name);
        assert!(at("one") && at("three"), "{end} {third}: {texts:?}");
    }
}

#[test]
fn unresolvable_substitution_stays_literal_and_warns() {
    let books = book(vec![col("B", Designation::Y, vec![1.0])]);
    let mut p = plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::Square);
    p.x = None;
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, "%(?X)"),
        axis(0.0, 5.0, ""),
        vec![p],
    );
    l.texts.push(TextLabel {
        text: "%(?Y) %(?Z)".into(),
        x: 0.2,
        y: 0.8,
        size: 10.0,
        ..TextLabel::default()
    });
    let out = lay(&graph(l), &books);
    assert!(
        out.scene
            .items
            .iter()
            .any(|i| matches!(i, Item::Text { runs, .. } if runs[0].text == "%(?X)"))
    );
    assert!(
        out.scene
            .items
            .iter()
            .any(|i| matches!(i, Item::Text { runs, .. } if runs[0].text == "B %(?Z)"))
    );
    assert_eq!(out.warnings.len(), 1);
    assert_eq!(out.warnings[0].context, "layer 0 x axis title");
}

#[test]
fn plots_are_clipped_to_the_frame() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![1.0, 2.0]),
    ]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, ""),
        axis(0.0, 5.0, ""),
        vec![plot(PlotKind::Line, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let clips: Vec<_> = out
        .scene
        .items
        .iter()
        .filter_map(|i| {
            if let Item::PushClip(r) = i {
                Some(*r)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(clips.len(), 1);
    assert_eq!(
        (clips[0].x, clips[0].y, clips[0].width, clips[0].height),
        (40.0, 20.0, 200.0, 150.0)
    );
    let pops = out
        .scene
        .items
        .iter()
        .filter(|i| matches!(i, Item::PopClip))
        .count();
    assert_eq!(pops, 1);
}

#[test]
fn axis_title_escapes_become_runs_and_unknown_ones_warn() {
    let books = book(vec![]);
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, "\\g(m)m\\+(2) \\k(x)"),
        axis(0.0, 5.0, "y"),
        vec![],
    );
    l.legend = None;
    let out = lay(&graph(l), &books);
    let title = out
        .scene
        .items
        .iter()
        .find_map(|i| match i {
            Item::Text { runs, .. } if runs.iter().any(|r| r.text.starts_with('μ')) => Some(runs),
            _ => None,
        })
        .unwrap();
    assert!(
        title
            .iter()
            .any(|r| r.shift == Shift::Super && r.text == "2")
    );
    assert_eq!(out.warnings.len(), 1);
    assert_eq!(out.warnings[0].context, "layer 0 x axis title");
}

#[test]
fn y_title_is_rotated_and_left_of_the_tick_labels() {
    let books = book(vec![]);
    let l = layer(
        (60.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, ""),
        axis(0.0, 1000.0, "Signal"),
        vec![],
    );
    let out = lay(&graph(l), &books);
    let mut title_x = None;
    let mut min_label_left = f64::INFINITY;
    for i in &out.scene.items {
        if let Item::Text {
            at, runs, rotation, ..
        } = i
        {
            if *rotation == 90.0 {
                assert_eq!(runs[0].text, "Signal");
                title_x = Some(at.x);
            } else if at.x < 60.0 {
                let w: f64 = runs
                    .iter()
                    .map(|r| exodus_scene::TextMetrics::width(&ApproxMetrics, r))
                    .sum();
                min_label_left = min_label_left.min(at.x - w);
            }
        }
    }
    assert!(
        title_x.unwrap() < min_label_left,
        "title overlaps tick labels"
    );
}

#[test]
fn layout_is_deterministic() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0]),
        col("B", Designation::Y, vec![1.0, 4.0, 9.0]),
    ]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, "x"),
        axis(0.0, 10.0, "y"),
        vec![plot(
            PlotKind::LineSymbol,
            "A",
            "B",
            (200, 0, 0),
            Symbol::Circle,
        )],
    );
    let g = graph(l);
    let a = to_svg(&lay(&g, &books).scene);
    let b = to_svg(&lay(&g, &books).scene);
    assert_eq!(a, b);
    check_xml(&a).unwrap();
}

#[test]
fn every_symbol_and_kind_renders_well_formed_svg() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0]),
        col("B", Designation::Y, vec![1.0, 4.0, 2.0, 3.0]),
        col("E", Designation::YError, vec![0.3, 0.3, MISSING, 0.5]),
    ]);
    let symbols = [
        Symbol::Square,
        Symbol::Circle,
        Symbol::TriangleUp,
        Symbol::TriangleDown,
        Symbol::Diamond,
        Symbol::Plus,
        Symbol::Cross,
        Symbol::Star,
    ];
    let kinds = [
        PlotKind::Line,
        PlotKind::Scatter,
        PlotKind::LineSymbol,
        PlotKind::Column,
        PlotKind::Bar,
        PlotKind::Area,
    ];
    let mut plots = Vec::new();
    for (i, k) in kinds.iter().enumerate() {
        for s in symbols {
            let mut p = plot(*k, "A", "B", (i as u8 * 40, 80, 160), s);
            p.y_error = Some(cref("E"));
            p.x_error = Some(cref("E"));
            p.style.dash = vec![4.0, 2.0];
            plots.push(p);
        }
    }
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 5.0, "x\\+(2) & <y>"),
        axis(0.0, 5.0, "y"),
        plots,
    );
    l.legend = Some(TextLabel {
        text: String::new(),
        x: 0.1,
        y: 0.1,
        size: 9.0,
        ..TextLabel::default()
    });
    l.texts.push(TextLabel {
        text: "n=4 \\b(bold)".into(),
        x: 0.4,
        y: 0.2,
        size: 10.0,
        ..TextLabel::default()
    });
    let svg = to_svg(&lay(&graph(l), &books).scene);
    check_xml(&svg).unwrap();
}

#[test]
fn horizontal_bars_swap_axes() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![10.0, 20.0]),
    ]);
    let l = layer(
        (0.0, 0.0, 100.0, 100.0),
        axis(0.0, 20.0, ""),
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Bar, "A", "B", (0, 0, 0), Symbol::Square)],
    );
    let out = lay(&graph(l), &books);
    let paths = plot_paths(&out.scene);
    // the longer bar reaches the right edge of the frame
    let max_x = paths[0]
        .iter()
        .filter_map(|c| {
            if let PathCommand::LineTo(p) = c {
                Some(p.x)
            } else {
                None
            }
        })
        .fold(0.0_f64, f64::max);
    assert!((max_x - 100.0).abs() < 1e-9);
}

#[test]
fn project_data_resolves_columns_and_rejects_text() {
    let mut books = book(vec![col("A", Designation::X, vec![1.0])]);
    books[0].sheets[0].columns.push(Column {
        name: "T".into(),
        data: ColumnData::Text(vec!["a".into()]),
        ..Column::default()
    });
    let d = data(&books);
    assert!(d.values(&cref("A")).is_some());
    assert!(d.values(&cref("T")).is_none());
    assert!(d.values(&cref("Z")).is_none());
}

fn fills(s: &Scene) -> Vec<(u8, u8, u8)> {
    s.items
        .iter()
        .filter_map(|it| match it {
            Item::Path { fill: Some(c), .. } => Some((c.r, c.g, c.b)),
            _ => None,
        })
        .collect()
}

/// A plot range draws only its rows; a point with its own fill or symbol colour is drawn in it,
/// the others in the plot's.
#[test]
fn plot_ranges_and_point_colours() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0]),
        col("B", Designation::Y, vec![1.0, 2.0, 3.0, 4.0]),
    ]);
    let mut p = plot(PlotKind::Column, "A", "B", (10, 10, 10), Symbol::None);
    p.rows = Some((1, 3));
    p.style.points = vec![PointStyle {
        row: 2,
        color: None,
        fill: Some(Rgba(200, 0, 0, 255)),
        hollow: None,
        size: None,
    }];
    let l = layer(
        (40.0, 20.0, 220.0, 160.0),
        axis(0.0, 5.0, ""),
        axis(0.0, 5.0, ""),
        vec![p],
    );
    let s = lay(&graph(l), &books).scene;
    // Rows 1 and 2 only: one column in the plot's colour, one in its own.
    let f = fills(&s);
    assert!(
        f.contains(&(10, 10, 10)) && f.contains(&(200, 0, 0)),
        "{f:?}"
    );
    let columns: usize = plot_paths(&s)
        .iter()
        .map(|c| count(c, |x| matches!(x, PathCommand::Close)))
        .sum();
    assert_eq!(columns, 2);

    let mut p = plot(PlotKind::Scatter, "A", "B", (10, 10, 10), Symbol::Square);
    p.style.points = vec![PointStyle {
        row: 0,
        color: Some(Rgba(0, 0, 200, 255)),
        fill: None,
        hollow: None,
        size: None,
    }];
    let l = layer(
        (40.0, 20.0, 220.0, 160.0),
        axis(0.0, 5.0, ""),
        axis(0.0, 5.0, ""),
        vec![p],
    );
    let f = fills(&lay(&graph(l), &books).scene);
    assert_eq!(f.iter().filter(|c| **c == (0, 0, 200)).count(), 1, "{f:?}");
}

/// A heatmap of worksheet cells: each cell reaches halfway to its neighbours, wherever the
/// sheet says it stands, a text cell stays empty, and a filled shape lies on the map.
#[test]
fn heatmaps_of_worksheet_cells() {
    let column = |name: &str, label: &str, v: ColumnData| Column {
        name: name.into(),
        long_name: label.into(),
        data: v,
        ..Column::default()
    };
    let num = |v: &[f64]| ColumnData::Numeric(v.to_vec());
    let books = |labels: [&str; 2]| {
        vec![Workbook {
            name: "Book1".into(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    column("A", "", num(&[30.0, 10.0])),
                    column("B", labels[0], num(&[0.1, 0.9])),
                    column("C", labels[1], num(&[0.9, 0.1])),
                ],
            }],
            ..Workbook::default()
        }]
    };
    let map = |rows_on_x: bool| {
        let p = Plot {
            kind: PlotKind::ColorMap,
            y: ColumnRef {
                column: String::new(),
                ..cref("A")
            },
            cells: Some(CellGrid {
                columns: vec![cref("B"), cref("C")],
                // Past the data: the missing rows are left out.
                rows: (0, 1_000_000),
                across: Across::LongName,
                down: Some(cref("A")),
                rows_on_x,
                titles: ("Across".into(), "Down".into()),
            }),
            style: PlotStyle {
                color_map: Some(ColorMap {
                    levels: vec![0.0, 0.5, 1.0],
                    fills: vec![Some(Rgba(0, 0, 255, 255)), Some(Rgba(255, 0, 0, 255))],
                    below: None,
                    above: None,
                    lines: None,
                }),
                ..PlotStyle::default()
            },
            ..Plot::default()
        };
        let mut l = layer(
            (0.0, 0.0, 100.0, 100.0),
            axis(0.0, 100.0, "%(?X)"),
            axis(0.0, 100.0, "%(?Y)"),
            vec![p],
        );
        l.shapes = vec![Shape {
            kind: ShapeKind::Rectangle,
            anchor: Anchor::Frame,
            from: (0.0, 0.0),
            to: (0.1, 0.1),
            fill: Some(Rgba(0, 255, 0, 128)),
            ..Shape::default()
        }];
        l
    };
    // The bounds of the red path, the one painted last: 20 and 60 are 40 apart, 10 and 30 20.
    let red = |l: Layer, labels: [&str; 2]| {
        let out = lay(&graph(l), &books(labels));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let titles = texts(&out.scene);
        assert!(titles.contains(&"Across".into()) && titles.contains(&"Down".into()));
        let f = fills(&out.scene);
        let at = |c| f.iter().rposition(|x| *x == c).expect("a fill");
        assert!(at((0, 255, 0)) > at((255, 0, 0)), "{f:?}");
        let mut b = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        let reds = out.scene.items.iter().filter_map(|i| match i {
            Item::Path {
                commands,
                fill: Some(c),
                ..
            } if (c.r, c.g, c.b) == (255, 0, 0) => Some(commands),
            _ => None,
        });
        for c in reds.flatten() {
            if let PathCommand::MoveTo(p) | PathCommand::LineTo(p) = c {
                b = (b.0.min(p.x), b.1.max(p.x), b.2.min(p.y), b.3.max(p.y));
            }
        }
        [b.0, b.1, b.2, b.3].map(f64::round)
    };
    assert_eq!(red(map(false), ["20", "60"]), [0.0, 80.0, 60.0, 100.0]);
    assert_eq!(red(map(true), ["20", "60"]), [0.0, 40.0, 20.0, 100.0]);
    // Labels that are not numbers: 1, 2.
    assert_eq!(red(map(false), ["a", "b"])[1], 3.0);
    // And they name the axis when it asks for that.
    let mut l = map(false);
    l.x.categories = Some(Categories::Cells);
    (l.x.from, l.x.to) = (0.5, 2.5);
    let out = lay(&graph(l), &books(["Dust", "Dew"]));
    let t = texts(&out.scene);
    assert!(
        t.contains(&"Dust".into()) && t.contains(&"Dew".into()),
        "{t:?}"
    );
}

/// A colour scale's labels, side and title as the file gives them.
#[test]
fn colour_scales_are_laid_out_as_stored() {
    let place = |set: &dyn Fn(&mut ColorScale)| {
        let mut l = layer(
            (100.0, 20.0, 100.0, 100.0),
            axis(0.0, 1.0, ""),
            axis(0.0, 1.0, ""),
            vec![Plot {
                kind: PlotKind::ColorMap,
                style: PlotStyle {
                    color_map: Some(ColorMap {
                        levels: vec![0.0, 1.0, 2.0],
                        fills: vec![Some(Rgba(0, 0, 255, 255)); 2],
                        below: None,
                        above: None,
                        lines: None,
                    }),
                    ..PlotStyle::default()
                },
                ..Plot::default()
            }],
        );
        let mut s = ColorScale {
            x: -0.4,
            width: 0.4,
            height: 1.0,
            title: "T".into(),
            labels: vec![(0, "low".into()), (2, "high".into()), (9, "past".into())],
            ..ColorScale::default()
        };
        set(&mut s);
        l.color_scale = Some(s);
        let out = lay(&graph(l), &[]);
        let find = |name: &str| {
            out.scene.items.iter().find_map(|i| match i {
                Item::Text {
                    at, runs, rotation, ..
                } if runs[0].text == name => Some((at.x, at.y, *rotation)),
                _ => None,
            })
        };
        assert_eq!(find("past"), None);
        (
            find("low").expect("low"),
            find("high").expect("high"),
            find("T").expect("a title"),
        )
    };
    // Right of the bar (60 to 74), title above.
    let (low, high, t) = place(&|_| ());
    assert!(low.0 > 74.0 && low.1 == 120.0 && high.1 == 20.0);
    assert!(t.1 < 20.0 && t.2 == 0.0);
    // Left of the bar (86 to 100), title along it outside the labels.
    let (low, _, t) = place(&|s| (s.labels_left, s.title_beside) = (true, true));
    assert!(low.0 < 86.0 && t.0 < low.0 && t.2 == 90.0, "{low:?} {t:?}");
    // Lying: low left, high right, below the bar.
    let (low, high, _) = place(&|s| s.horizontal = true);
    assert!(low.0 == 60.0 && high.0 == 100.0 && low.1 == high.1 && low.1 > 55.0);
}

/// Tick labels from a formula, with as many digits as Origin gives them.
#[test]
fn tick_labels_from_a_formula() {
    let labels = |from: f64, to: f64, step: f64, f: &str| {
        let mut x = axis(from, to, "");
        (x.major_step, x.label_formula) = (Some(step), Some(f.into()));
        let l = layer((0.0, 0.0, 290.0, 100.0), x, axis(0.0, 1.0, ""), vec![]);
        texts(&lay(&graph(l), &[]).scene)
    };
    let t = labels(5.0, 9.0, 1.0, "(10^4)/x");
    assert!(
        t.starts_with(&["2000", "1667", "1429", "1250", "1111"].map(String::from)),
        "{t:?}"
    );
    let t = labels(80.0, 100.0, 10.0, "x-116.45");
    assert!(t.iter().any(|t| t.ends_with("36.45")), "{t:?}");
}

/// A colour-mapped matrix fills its cells by level, one path per colour, and its colour scale
/// draws one band per colour.
#[test]
fn colour_maps_fill_cells_by_level() {
    let m = MatrixBook {
        id: Default::default(),
        name: "MBook1".into(),
        label: String::new(),
        sheets: vec![MatrixSheet {
            name: "MSheet1".into(),
            rows: 2,
            columns: 2,
            values: vec![0.1, 0.9, 0.9, -5.0],
            x: (0.0, 1.0),
            y: (0.0, 1.0),
        }],
    };
    let p = Plot {
        kind: PlotKind::ColorMap,
        y: ColumnRef {
            book_id: Default::default(),
            book: "MBook1".into(),
            sheet: "MSheet1".into(),
            column: String::new(),
        },
        style: PlotStyle {
            color_map: Some(ColorMap {
                levels: vec![0.0, 0.5, 1.0],
                fills: vec![Some(Rgba(0, 0, 255, 255)), Some(Rgba(255, 0, 0, 255))],
                below: None,
                above: None,
                lines: None,
            }),
            ..PlotStyle::default()
        },
        ..Plot::default()
    };
    let mut l = layer(
        (40.0, 20.0, 150.0, 150.0),
        axis(-0.5, 1.5, ""),
        axis(-0.5, 1.5, ""),
        vec![p],
    );
    l.color_scale = Some(ColorScale {
        plot: 0,
        x: 1.1,
        y: 0.0,
        width: 0.3,
        height: 1.0,
        title: "Intensity (a.u.)".into(),
        ..ColorScale::default()
    });
    let project = Project {
        root: Folder {
            windows: vec![Window::Matrix(m)],
            ..Folder::default()
        },
        ..Project::default()
    };
    let out = layout_with_warnings(
        &graph(l),
        &ProjectData::from_project(&project),
        &ApproxMetrics,
    )
    .unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let f = fills(&out.scene);
    // Cells: one blue path, one red path (two cells); the value below the levels stays empty.
    // Scale: a blue and a red band.
    assert_eq!(f.iter().filter(|c| **c == (0, 0, 255)).count(), 2, "{f:?}");
    assert_eq!(f.iter().filter(|c| **c == (255, 0, 0)).count(), 2, "{f:?}");
    let red = plot_paths(&out.scene)
        .into_iter()
        .find(|c| c.len() >= 10)
        .expect("a path with two cells");
    assert_eq!(count(red, |x| matches!(x, PathCommand::Close)), 2);
    // The scale's title is drawn above the bar (22643708 figure4c1, "Intensity (a.u.)").
    let title = out.scene.items.iter().find_map(|it| match it {
        Item::Text { at, runs, .. }
            if runs.iter().map(|r| r.text.as_str()).collect::<String>() == "Intensity (a.u.)" =>
        {
            Some(*at)
        }
        _ => None,
    });
    let frame_top = 20.0;
    assert!(title.is_some_and(|p| p.y <= frame_top + 1e-9), "{title:?}");
}

fn texts(s: &Scene) -> Vec<String> {
    s.items
        .iter()
        .filter_map(|i| match i {
            Item::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect()
}

/// A box chart's legend names its parts with Origin's words (`%(1,@V"Box_R")`).
#[test]
fn box_legend_names_its_parts() {
    let books = book(vec![col("B", Designation::Y, vec![1.0, 2.0, 3.0, 4.0])]);
    let mut p = plot(PlotKind::Box, "A", "B", (90, 150, 150), Symbol::None);
    p.x = None;
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 2.0, ""),
        axis(0.0, 5.0, ""),
        vec![p],
    );
    l.legend = Some(TextLabel {
        text: "\\l(1,B) %(1,@V\"Box_R\")\r\n\\l(1,W) %(1,@V\"Box_W\")\r\n\\l(1,M) %(1,@V\"Box_M\")"
            .into(),
        x: 0.1,
        y: 0.1,
        size: 9.0,
        ..TextLabel::default()
    });
    let out = lay(&graph(l), &books);
    let t = texts(&out.scene);
    for want in ["25%~75%", "Range within 1.5IQR", "Mean"] {
        assert!(t.iter().any(|s| s.contains(want)), "{want} in {t:?}");
    }
    assert!(out.warnings.iter().all(|w| !w.message.contains("@V")));
}

/// A function plot draws the points it carries; its y names no column.
#[test]
fn function_plots_draw_their_points() {
    let books = book(vec![col("A", Designation::X, vec![0.0])]);
    let p = Plot {
        name: "F1".into(),
        kind: PlotKind::Line,
        y: ColumnRef {
            column: "F1".into(),
            ..ColumnRef::default()
        },
        function: Some(FunctionCurve {
            formula: "x/2".into(),
            x: vec![0.0, 10.0],
            y: vec![0.0, 5.0],
        }),
        ..plot(PlotKind::Line, "A", "A", (0, 0, 255), Symbol::None)
    };
    let l = layer(
        (0.0, 0.0, 100.0, 100.0),
        axis(0.0, 10.0, ""),
        axis(0.0, 10.0, ""),
        vec![p],
    );
    let out = lay(&graph(l), &books);
    let paths = plot_paths(&out.scene);
    let ends: Vec<(f64, f64)> = paths[0]
        .iter()
        .filter_map(|c| match c {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some((p.x, p.y)),
            _ => None,
        })
        .collect();
    assert_eq!(ends, [(0.0, 100.0), (100.0, 50.0)]);
}

/// An open symbol's edge is drawn with its own width, an open point in a filled plot open.
#[test]
fn open_symbol_edges_and_points() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![1.0, 2.0]),
    ]);
    let mut p = plot(PlotKind::Scatter, "A", "B", (255, 0, 0), Symbol::Square);
    p.style.symbol_hollow = true;
    p.style.symbol_edge = Some(4.0);
    p.style.points = vec![PointStyle {
        row: 1,
        color: None,
        fill: None,
        hollow: Some(false),
        size: None,
    }];
    let l = layer(
        (0.0, 0.0, 100.0, 100.0),
        axis(0.0, 3.0, ""),
        axis(0.0, 3.0, ""),
        vec![p],
    );
    let out = lay(&graph(l), &books);
    let symbols: Vec<(Option<f64>, bool)> = out
        .scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Path { stroke, fill, .. } => {
                Some((stroke.as_ref().map(|s| s.width), fill.is_some()))
            }
            _ => None,
        })
        .collect();
    assert!(symbols.contains(&(Some(4.0), false)), "{symbols:?}");
    assert!(symbols.contains(&(None, true)), "{symbols:?}");
}

/// `\l(O ...)` describes its own sample: a line in an indexed or RGB colour, or a symbol.
#[test]
fn legend_samples_described_in_place() {
    let books = book(vec![col("A", Designation::X, vec![1.0])]);
    let mut l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 2.0, ""),
        axis(0.0, 2.0, ""),
        vec![],
    );
    l.legend = Some(TextLabel {
        text: "\\l(O LineStyle:Dash, Style:L, LineColor:#FDC1C1) Carbon\r\n\\l(O Shape:Circle, Interior:Solid, Style:S, EdgeColor:2, Size:12.0) SJ\r\n\\l(O Style:Q) bad".into(),
        x: 0.1,
        y: 0.1,
        size: 9.0,
        ..TextLabel::default()
    });
    let out = lay(&graph(l), &books);
    let strokes: Vec<(u8, u8, u8, bool)> = out
        .scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Path {
                stroke: Some(s), ..
            } => Some((s.color.r, s.color.g, s.color.b, !s.dash.is_empty())),
            _ => None,
        })
        .collect();
    assert!(strokes.contains(&(0xFD, 0xC1, 0xC1, true)), "{strokes:?}");
    let fills: Vec<(u8, u8, u8)> = out
        .scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Path { fill: Some(c), .. } => Some((c.r, c.g, c.b)),
            _ => None,
        })
        .collect();
    assert!(fills.contains(&(255, 0, 0)), "{fills:?}");
    assert_eq!(
        out.warnings
            .iter()
            .filter(|w| w.message.contains("names no plot"))
            .count(),
        1
    );
}

/// A polar layer: x is the angle, y the radius, the circle inscribed in the frame. A point at
/// 90 degrees on the outer ring sits at the top of the circle; turning clockwise from the top,
/// 90 degrees is the right; with the radius taken from x the columns swap.
#[test]
fn polar_points_go_round_the_circle() {
    let books = book(vec![
        col("A", Designation::X, vec![90.0]),
        col("B", Designation::Y, vec![10.0]),
    ]);
    let centre = |polar: Polar, x: &str, y: &str| {
        let mut l = layer(
            (50.0, 20.0, 200.0, 180.0),
            axis(0.0, 360.0, ""),
            axis(0.0, 10.0, ""),
            vec![plot(PlotKind::Scatter, x, y, (255, 0, 0), Symbol::Square)],
        );
        l.polar = Some(polar);
        let s = lay(&graph(l), &books).scene;
        let red: Vec<exodus_scene::Point> = s
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Path {
                    commands,
                    fill: Some(c),
                    ..
                } if c.r == 255 && c.g == 0 => Some(commands),
                _ => None,
            })
            .flat_map(|c| {
                c.iter().filter_map(|p| match p {
                    PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(*p),
                    _ => None,
                })
            })
            .collect();
        assert!(!red.is_empty());
        let n = red.len() as f64;
        (
            red.iter().map(|p| p.x).sum::<f64>() / n,
            red.iter().map(|p| p.y).sum::<f64>() / n,
        )
    };
    // Frame centre (150, 110), radius 90.
    let (x, y) = centre(Polar::default(), "A", "B");
    assert!((x - 150.0).abs() < 1.0 && (y - 20.0).abs() < 1.0, "{x} {y}");
    let cw = Polar {
        clockwise_from_top: true,
        ..Polar::default()
    };
    let (x, y) = centre(cw, "A", "B");
    assert!(
        (x - 240.0).abs() < 1.0 && (y - 110.0).abs() < 1.0,
        "{x} {y}"
    );
    let swapped = Polar {
        radius_from_x: true,
        ..Polar::default()
    };
    // x 10 is the radius and y 90 the angle: the top again.
    let (x, y) = centre(swapped, "B", "A");
    assert!((x - 150.0).abs() < 1.0 && (y - 20.0).abs() < 1.0, "{x} {y}");
}

/// A patterned column: its lines are drawn clipped to the column, rising ones only for a plain
/// hatch, both diagonals for a cross.
#[test]
fn hatched_columns_draw_lines_inside_the_column() {
    let books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0]),
        col("B", Designation::Y, vec![3.0, 5.0]),
    ]);
    let lines_for = |cross: bool| {
        let mut p = plot(PlotKind::Column, "A", "B", (0, 0, 255), Symbol::None);
        p.style.hatch = Some(Hatch {
            cross,
            color: Some(Rgba(1, 2, 3, 255)),
        });
        let l = layer(
            (50.0, 20.0, 200.0, 180.0),
            axis(0.0, 3.0, ""),
            axis(0.0, 6.0, ""),
            vec![p],
        );
        let s = lay(&graph(l), &books).scene;
        let mut clips = 0;
        let mut segments = 0;
        for (i, it) in s.items.iter().enumerate() {
            if let Item::Path {
                commands,
                stroke: Some(st),
                ..
            } = it
                && (st.color.r, st.color.g, st.color.b) == (1, 2, 3)
            {
                assert!(matches!(s.items[i - 1], Item::PushClip(_)));
                assert!(matches!(s.items[i + 1], Item::PopClip));
                clips += 1;
                segments += count(commands, |c| matches!(c, PathCommand::MoveTo(_)));
            }
        }
        (clips, segments)
    };
    let (clips, plain) = lines_for(false);
    assert_eq!(clips, 2);
    let (_, cross) = lines_for(true);
    assert!(plain > 4 && cross == 2 * plain, "{plain} {cross}");
}

/// Symbol paths drawn in Origin's masked red (filled or stroked).
fn red_paths(s: &Scene) -> usize {
    s.items
        .iter()
        .filter(|it| match it {
            Item::Path { stroke, fill, .. } => {
                let red = |c: &exodus_scene::Color| (c.r, c.g, c.b) == (255, 0, 0);
                fill.as_ref().is_some_and(red) || stroke.as_ref().is_some_and(|s| red(&s.color))
            }
            _ => false,
        })
        .count()
}

#[test]
fn masked_points_are_drawn_red_and_left_out_of_the_line() {
    let mut books = book(vec![
        col("A", Designation::X, vec![1.0, 2.0, 3.0, 4.0, 5.0]),
        col("B", Designation::Y, vec![1.0, 2.0, 30.0, 4.0, 5.0]),
    ]);
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 6.0, "x"),
        axis(0.0, 40.0, "y"),
        vec![plot(
            PlotKind::LineSymbol,
            "A",
            "B",
            (0, 0, 255),
            Symbol::Square,
        )],
    );
    let unmasked = lay(&graph(l.clone()), &books);
    assert_eq!(red_paths(&unmasked.scene), 0);
    // Row 3 (index 2) is masked in the y column.
    books[0].sheets[0].columns[1].mask = Mask::new(vec![2]);
    let out = lay(&graph(l), &books);
    // One red symbol, four blue ones, and the line has a gap where the point was.
    assert_eq!(red_paths(&out.scene), 1);
    // The first path inside the clip is the line.
    let line = |s: &Scene| count(plot_paths(s)[0], |c| matches!(c, PathCommand::LineTo(_)));
    assert_eq!(line(&unmasked.scene), 4);
    assert_eq!(line(&out.scene), 2, "(1,2) and (4,5) are the two runs left");
}

#[test]
fn a_wholly_scaled_down_line_stands_on_the_baseline_of_its_font_size() {
    let books = book(vec![]);
    let mut l = layer(
        (0.0, 0.0, 200.0, 200.0),
        axis(0.0, 1.0, ""),
        axis(0.0, 1.0, ""),
        Vec::new(),
    );
    for text in ["full", "\\p32(small)"] {
        l.texts.push(TextLabel {
            text: text.into(),
            x: 0.5,
            y: 0.5,
            size: 20.0,
            ..TextLabel::default()
        });
    }
    let out = lay(&graph(l), &books);
    let top = |wanted: &str| {
        out.scene.items.iter().find_map(|i| match i {
            Item::Text { at, runs, .. } if runs[0].text == wanted => Some(at.y),
            _ => None,
        })
    };
    let (full, small) = (top("full").unwrap(), top("small").unwrap());
    assert!(small > full + 5.0, "{full} {small}");
}

/// Box charts and their names count the same positions: a hidden box before one keeps its
/// place and its name (`22106814` Graph9, `17948755__ALD_Growth_rate` Graph3).
#[test]
fn boxes_stand_over_their_names_also_after_a_hidden_box() {
    let books = book(vec![
        col("B", Designation::Y, vec![1.0, 2.0]),
        col("H", Designation::Y, vec![9.0]),
        col("C", Designation::Y, vec![3.0, 4.0]),
    ]);
    let boxed = |y| {
        let mut p = plot(PlotKind::Box, "A", y, (0, 0, 0), Symbol::None);
        p.x = None;
        p
    };
    let mut second = boxed("C");
    second.skipped = vec![cref("H")];
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        axis(0.0, 4.0, ""),
        axis(0.0, 5.0, ""),
        vec![boxed("B"), second],
    );
    let scene = lay(&graph(l), &books).scene;
    let name = |name: &str| {
        scene.items.iter().find_map(|i| match i {
            Item::Text { at, runs, .. } if runs.iter().map(|r| r.text.as_str()).eq([name]) => {
                Some(at.x)
            }
            _ => None,
        })
    };
    let centres: Vec<f64> = plot_paths(&scene)
        .iter()
        .map(|cmds| {
            let xs = cmds.iter().filter_map(|c| match c {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(p.x),
                _ => None,
            });
            let (lo, hi) = xs.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
            (lo + hi) / 2.0
        })
        .collect();
    // The axis runs 0..4 over 200 points from 40: B at 1, C at 3, the hidden H at 2.
    for (column, x) in [("B", 90.0), ("C", 190.0)] {
        let at = name(column).expect("a name under the axis");
        assert!((at - x).abs() < 1.0, "{column}: name at {at}");
        assert!(
            centres.iter().any(|c| (c - x).abs() < 1.0),
            "{column}: {centres:?}"
        );
    }
    assert!(name("H").is_some_and(|at| (at - 140.0).abs() < 1.0));
}
