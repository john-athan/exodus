//! Golden SVGs, compared byte for byte. `EXODUS_UPDATE_GOLDEN=1 cargo test` rewrites them.

mod common;
use common::*;
use exodus_model::*;
use exodus_plot::*;
use exodus_scene::ApproxMetrics;
use std::path::PathBuf;

fn check(name: &str, g: &Graph, books: &[Workbook]) -> Vec<Warning> {
    let out = layout_with_warnings(g, &data(books), &ApproxMetrics).unwrap();
    let svg = to_svg(&out.scene);
    check_xml(&svg).unwrap_or_else(|e| panic!("{name}: {e}"));
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.svg"));
    if std::env::var("EXODUS_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, &svg).unwrap();
        return out.warnings;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing golden {path:?}; run with EXODUS_UPDATE_GOLDEN=1"));
    assert!(svg == want, "{name}: SVG differs from {path:?}");
    out.warnings
}

fn page(w: f64, h: f64, layers: Vec<Layer>) -> Graph {
    Graph {
        id: Default::default(),
        name: "G".into(),
        label: String::new(),
        width: w,
        height: h,
        layers,
        layout: None,
    }
}

fn decay() -> Vec<Workbook> {
    let x: Vec<f64> = (0..=20).map(|i| f64::from(i) * 0.5).collect();
    let y: Vec<f64> = x.iter().map(|v| 3.0 * (-v / 3.0_f64).exp()).collect();
    let y2: Vec<f64> = x.iter().map(|v| 2.0 * (v * 0.9).sin().abs()).collect();
    book(vec![
        col("A", Designation::X, x),
        col("B", Designation::Y, y),
        col("C", Designation::Y, y2),
    ])
}

#[test]
fn single_line_plot() {
    let books = decay();
    let mut p = plot(PlotKind::Line, "A", "B", (0, 70, 160), Symbol::Square);
    p.style.line_width = 1.5;
    let mut l = layer(
        (60.0, 20.0, 280.0, 190.0),
        axis(0.0, 10.0, "Time (s)"),
        axis(0.0, 3.0, "Signal (\\g(m)V)"),
        vec![p],
    );
    l.x.minor_count = 1;
    l.y.minor_count = 4;
    assert!(check("single_line", &page(360.0, 270.0, vec![l]), &books).is_empty());
}

#[test]
fn scatter_with_error_bars() {
    let books = book(vec![
        col("X", Designation::X, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
        col("Y", Designation::Y, vec![2.1, 3.9, MISSING, 8.2, 9.8, 12.1]),
        col("E", Designation::YError, vec![0.4, 0.5, 0.5, 0.6, 0.8, 1.0]),
        col("F", Designation::XError, vec![0.2, 0.2, 0.2, 0.3, 0.3, 0.3]),
    ]);
    let mut p = plot(PlotKind::Scatter, "X", "Y", (200, 40, 30), Symbol::Circle);
    p.y_error = Some(cref("E"));
    p.x_error = Some(cref("F"));
    let mut p2 = plot(
        PlotKind::LineSymbol,
        "X",
        "E",
        (30, 120, 60),
        Symbol::TriangleUp,
    );
    p2.style.dash = vec![5.0, 3.0];
    let mut l = layer(
        (60.0, 20.0, 280.0, 190.0),
        axis(0.0, 7.0, "Dose (mg/kg)"),
        axis(0.0, 14.0, "Response"),
        vec![p, p2],
    );
    l.legend = Some(TextLabel {
        text: String::new(),
        x: 0.4 / 7.0,
        y: 0.5 / 14.0,
        size: 10.0,
        ..TextLabel::default()
    });
    l.texts.push(TextLabel {
        text: "R\\+(2) = 0.99".into(),
        x: 4.0 / 7.0,
        y: 11.0 / 14.0,
        size: 11.0,
        ..TextLabel::default()
    });
    assert!(check("scatter_error_bars", &page(360.0, 270.0, vec![l]), &books).is_empty());
}

#[test]
fn two_layers() {
    let books = decay();
    let mut a = plot(PlotKind::Line, "A", "B", (0, 70, 160), Symbol::Square);
    a.style.line_width = 1.5;
    let l1 = layer(
        (50.0, 20.0, 180.0, 150.0),
        axis(0.0, 10.0, "t (s)"),
        axis(0.0, 3.0, "Decay"),
        vec![a],
    );
    let b = plot(PlotKind::Column, "A", "C", (230, 140, 20), Symbol::Square);
    let mut l2 = layer(
        (290.0, 20.0, 180.0, 150.0),
        axis(10.0, 0.0, "t (s)"),
        axis(0.0, 2.5, "Rectified"),
        vec![b],
    );
    l2.x.major_step = Some(2.5);
    l2.legend = Some(TextLabel {
        text: String::new(),
        x: 0.1,
        y: 0.04,
        size: 9.0,
        ..TextLabel::default()
    });
    assert!(check("two_layers", &page(500.0, 210.0, vec![l1, l2]), &books).is_empty());
}

#[test]
fn axis_break() {
    let x: Vec<f64> = vec![1.0, 2.0, 3.0, 4.0, 5.0, 60.0, 61.0, 62.0, 63.0, 64.0];
    let y: Vec<f64> = vec![1.0, 1.5, 2.0, 2.2, 2.4, 5.0, 5.2, 5.1, 5.6, 5.9];
    let books = book(vec![
        col("X", Designation::X, x),
        col("Y", Designation::Y, y),
    ]);
    let mut xa = axis(0.0, 66.0, "Step");
    xa.breaks = vec![AxisBreak {
        from: 7.0,
        to: 58.0,
        position: 0.4,
        ..AxisBreak::default()
    }];
    let l = layer(
        (60.0, 20.0, 300.0, 180.0),
        xa,
        axis(0.0, 7.0, "Level"),
        vec![plot(
            PlotKind::LineSymbol,
            "X",
            "Y",
            (110, 50, 160),
            Symbol::Diamond,
        )],
    );
    assert!(check("axis_break", &page(380.0, 260.0, vec![l]), &books).is_empty());
}

#[test]
fn log_axis() {
    let x: Vec<f64> = (0..8).map(|i| 10f64.powi(i - 1)).collect();
    let y: Vec<f64> = x.iter().map(|v| v * v * 0.5).collect();
    let mut y2 = y.clone();
    y2[3] = 0.0;
    y2[4] = MISSING;
    y2[5] = -4.0;
    let books = book(vec![
        col("X", Designation::X, x),
        col("Y", Designation::Y, y),
        col("Z", Designation::Y, y2),
    ]);
    let mut xa = axis(0.1, 1e6, "Frequency (Hz)");
    xa.scale = Scale::Log10;
    xa.minor_count = 8;
    let mut ya = axis(1e-2, 1e12, "Power");
    ya.scale = Scale::Log10;
    ya.minor_count = 8;
    let p1 = plot(PlotKind::LineSymbol, "X", "Y", (0, 90, 160), Symbol::Square);
    let p2 = plot(PlotKind::Scatter, "X", "Z", (190, 40, 40), Symbol::Cross);
    let l = layer((70.0, 20.0, 280.0, 190.0), xa, ya, vec![p1, p2]);
    let w = check("log_axis", &page(370.0, 270.0, vec![l]), &books);
    assert_eq!(w.len(), 1);
    assert!(w[0].message.starts_with("2 value(s) skipped"));
}
