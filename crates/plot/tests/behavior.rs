mod common;
use common::*;
use ordinate_model::*;
use ordinate_plot::*;
use ordinate_scene::{ApproxMetrics, Item, PathCommand, Scene, Shift};

fn graph(l: Layer) -> Graph {
    Graph {
        name: "G".into(),
        label: String::new(),
        width: 300.0,
        height: 220.0,
        layers: vec![l],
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
    // a square symbol is MoveTo + 3 LineTo + Close; two symbols expected
    assert_eq!(count(paths[0], |c| matches!(c, PathCommand::Close)), 2);
    // the y of every symbol corner is above the x axis (a value of 0 would sit on it)
    let base = 20.0 + 150.0;
    for c in paths[0] {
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
    // one error bar (two caps plus the bar), then three symbols (x has a fourth value without
    // a y); symbols are drawn after the plots so the frame does not cut them
    assert_eq!(count(paths[0], |c| matches!(c, PathCommand::MoveTo(_))), 3);
    assert_eq!(count(paths[1], |c| matches!(c, PathCommand::Close)), 3);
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
        axis(0.0, 5.0, "\\g(m)m\\+(2) \\q(x)"),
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
                    .map(|r| ordinate_scene::TextMetrics::width(&ApproxMetrics, r))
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
