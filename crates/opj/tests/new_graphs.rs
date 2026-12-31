//! New graph windows (`docs/format/new-graphs.md`), proved without Origin: add a line, scatter,
//! line and symbol and column graph made from worksheet columns to a sample of corpus files,
//! write, read back, compare the graph field by field and everything else window by window.
//!
//! Run in release under `tools/re/memcap.sh 8000`. Skips when the corpus is absent
//! (`EXODUS_REQUIRE_CORPUS=1` makes that a failure).

use exodus_model::{
    Anchor, ArrowHead, Axis, AxisLine, AxisSide, ColumnData, ColumnRef, Folder, Font, Graph, Layer,
    Plot, PlotKind, PlotStyle, Rect, Rgba, Shape, ShapeKind, Symbol, TextLabel, TickDir, Window,
    WindowId, is_missing,
};
use exodus_opj::{ProjectEdit, graph_differs, read_project};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn corpus() -> Option<Vec<PathBuf>> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("EXODUS_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        return None;
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        })
        .collect();
    v.sort();
    Some(v)
}

/// The first worksheet with two columns of numbers: its x, y and a third one for error bars.
fn columns(f: &Folder, loose: &str) -> Option<(ColumnRef, ColumnRef, Option<ColumnRef>)> {
    for w in &f.windows {
        let Window::Workbook(b) = w else { continue };
        // A book without a window cannot be plotted from (the writer refuses it).
        if loose
            .split(['(', ')'])
            .nth(3)
            .is_some_and(|n| n.split(", ").any(|n| n == b.name))
        {
            continue;
        }
        for s in &b.sheets {
            let numbers: Vec<_> = s
                .columns
                .iter()
                .filter(|c| {
                    matches!(&c.data, ColumnData::Numeric(v)
                        if v.iter().filter(|x| !is_missing(**x) && x.is_finite()).count() > 2)
                        && s.columns.iter().filter(|d| d.name == c.name).count() == 1
                })
                .collect();
            if numbers.len() >= 2 && b.sheets.iter().filter(|t| t.name == s.name).count() == 1 {
                let r = |c: &exodus_model::Column| ColumnRef {
                    book: b.name.clone(),
                    book_id: b.id,
                    sheet: s.name.clone(),
                    column: c.name.clone(),
                };
                return Some((r(numbers[0]), r(numbers[1]), numbers.get(2).map(|c| r(c))));
            }
        }
    }
    f.folders.iter().find_map(|f| columns(f, loose))
}

fn axis(to: f64, title: &str) -> Axis {
    Axis {
        from: 0.0,
        to,
        minor_count: 1,
        title: title.into(),
        title_size: 22.0,
        label_size: 18.0,
        line: AxisLine {
            shown: true,
            major: TickDir::Out,
            minor: TickDir::Out,
        },
        opposite: AxisLine {
            shown: false,
            major: TickDir::In,
            minor: TickDir::In,
        },
        ..Axis::default()
    }
}

fn graph(kind: PlotKind, x: &ColumnRef, y: &ColumnRef, err: Option<&ColumnRef>) -> Graph {
    let symbols = matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol);
    let mut ya = axis(100.0, "Signal (mV)");
    ya.side = AxisSide::Left;
    let mut g = Graph {
        id: WindowId::NONE,
        name: "ExodusNew1".into(),
        label: "A new graph".into(),
        width: 771.84,
        height: 590.76,
        layers: vec![Layer {
            frame: Rect {
                x: 138.12,
                y: 68.52,
                width: 526.32,
                height: 424.08,
            },
            x: axis(10.0, "Time (s)"),
            y: ya,
            plots: vec![Plot {
                skipped: Vec::new(),
                heat: None,
                name: format!("{}_{}", y.book, y.column),
                kind,
                x: Some(x.clone()),
                y: y.clone(),
                y_error: err.cloned(),
                x_error: None,
                y_offset: 0.0,
                x_offset: 0.0,
                y_factor: None,
                x_sampling: None,
                style: PlotStyle {
                    by_column: None,
                    right_y: false,
                    labels: None,
                    color: Rgba(0x51, 0x51, 0x51, 255),
                    line_width: 0.5,
                    symbol: if symbols {
                        Symbol::Square
                    } else {
                        Symbol::None
                    },
                    symbol_size: 9.0,
                    symbol_hollow: false,
                    dash: Vec::new(),
                    connect: exodus_model::Connect::Straight,
                    fill: None,
                    symbol_color: None,
                    symbol_fill: None,
                    symbol_edge: None,
                    error_bar: None,
                    box_form: Default::default(),
                    box_quartiles: Default::default(),
                    box_mean: false,
                    box_join: false,
                    points: Vec::new(),
                    color_map: None,
                    hatch: None,
                    gradient: None,
                    area: None,
                    percent: false,
                    drop_lines: None,
                    column_width: None,
                },
                rows: None,
                function: None,
                cells: None,
            }],
            legend: Some(TextLabel {
                text: "\\l(1) %(1)".into(),
                x: 0.8,
                y: 0.03,
                size: 16.0,
                rotation: 0.0,
                color: Rgba(0, 0, 0, 255),
                font: Some(Font::Arial),
                frame: None,
                sample_length: 0.0,
                sample_width: 0.0,
            }),
            ..Layer::default()
        }],
        layout: None,
    };
    // One axis in a named font and one in the default, whatever the copied graph is set in.
    g.layers[0].x.title_font = Some(Font::TimesNewRoman);
    g.layers[0].x.label_font = Some(Font::TimesNewRoman);
    g
}

/// `g` with a line, an arrow, a rectangle and an ellipse placed by the layer frame.
fn with_shapes(mut g: Graph) -> Graph {
    let shape = |kind, from, to| Shape {
        kind,
        anchor: Anchor::Frame,
        from,
        to,
        color: Some(Rgba(200, 30, 30, 255)),
        width: 1.0,
        dash: Vec::new(),
        fill: None,
        begin: ArrowHead::None,
        end: ArrowHead::None,
        points: Vec::new(),
    };
    let mut arrow = shape(ShapeKind::Line, (0.2, 0.8), (0.6, 0.4));
    arrow.end = ArrowHead::Filled {
        width: 8.0,
        length: 10.0,
    };
    let mut ellipse = shape(ShapeKind::Ellipse, (0.5, 0.5), (0.75, 0.75));
    ellipse.fill = Some(Rgba(0, 90, 200, 255).seen_through(60));
    g.layers[0].shapes = vec![
        shape(ShapeKind::Line, (0.1, 0.1), (0.5, 0.3)),
        arrow,
        shape(ShapeKind::Rectangle, (0.25, 0.25), (0.5, 0.5)),
        ellipse,
    ];
    g
}

/// `g` with a text turned a quarter and tick labels at 45 degrees.
fn turned(mut g: Graph) -> Graph {
    g.layers[0].x.label_rotation = 45.0;
    let mut t = g.layers[0].legend.clone().expect("a legend");
    (t.text, t.x, t.y, t.rotation) = ("turned".into(), 0.2, 0.6, 90.0);
    g.layers[0].texts.push(t);
    g
}

/// `g` with ticks at the values of one column, named by the cells of another.
fn named(mut g: Graph, at: &ColumnRef, labels: &ColumnRef) -> Graph {
    g.layers[0].x.categories = Some(exodus_model::Categories::AtValues {
        at: at.clone(),
        labels: labels.clone(),
    });
    g
}

/// Every window but the new graph, as text, notes without their ids (they follow the windows).
fn others(f: &Folder, skip: &str, out: &mut Vec<String>) {
    for w in &f.windows {
        if w.name() == skip {
            continue;
        }
        let mut w = w.clone();
        // Books with no window are numbered after the windows too.
        match &mut w {
            Window::Note(n) => n.id = WindowId::NONE,
            Window::Workbook(b) => b.id = WindowId::NONE,
            Window::Graph(g) => g.refs_mut(&mut |r| r.book_id = WindowId::NONE),
            _ => {}
        }
        // Function plots' points are computed; they compare by their formula.
        out.push(format!("{w:?}"));
    }
    for s in &f.folders {
        out.push(s.name.clone());
        others(s, skip, out);
    }
}

#[derive(Default)]
struct Tally {
    written: usize,
    refused: usize,
    wrong: usize,
    reasons: BTreeMap<String, usize>,
}

#[test]
fn graphs_made_from_columns_are_written_into_corpus_files() {
    let Some(files) = corpus() else { return };
    let limit: usize = std::env::var("EXODUS_GRAPH_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(90);
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    let (mut taken, mut bars) = (BTreeMap::new(), Tally::default());
    let (mut drawn, mut turns) = (Tally::default(), Tally::default());
    let mut ticks = Tally::default();
    // Every third file first, so both formats and many authors are met.
    let order = (0..3).flat_map(|k| files.iter().skip(k).step_by(3));
    for path in order {
        let format = if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("opj"))
        {
            "opj"
        } else {
            "opju"
        };
        if *taken.get(format).unwrap_or(&0) >= limit / 2 {
            continue;
        }
        if std::fs::metadata(path).is_ok_and(|m| m.len() > 8_000_000) {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(edit) = ProjectEdit::open(bytes.clone()) else {
            continue;
        };
        let before = edit.original().project.clone();
        let loose = edit
            .original()
            .warnings
            .iter()
            .find(|w| w.subject == "loose datasets")
            .map_or(String::new(), |w| w.message.clone());
        let Some((x, y, err)) = columns(&before.root, &loose) else {
            continue;
        };
        *taken.entry(format).or_insert(0) += 1;
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut wanted = vec![
            ("line", graph(PlotKind::Line, &x, &y, None)),
            ("scatter", graph(PlotKind::Scatter, &x, &y, None)),
            ("line+symbol", graph(PlotKind::LineSymbol, &x, &y, None)),
            ("column", graph(PlotKind::Column, &x, &y, None)),
        ];
        let mut stacked = graph(PlotKind::StackedColumn, &x, &y, None);
        stacked.layers[0].plots[0].style.percent = true;
        wanted.push(("stacked column", stacked));
        if let Some(e) = &err {
            wanted.push(("error bars", graph(PlotKind::Scatter, &x, &y, Some(e))));
        }
        wanted.push((
            "drawn objects",
            with_shapes(graph(PlotKind::Line, &x, &y, None)),
        ));
        wanted.push(("turned text", turned(graph(PlotKind::Line, &x, &y, None))));
        wanted.push((
            "tick-indexed names",
            named(graph(PlotKind::Scatter, &x, &y, None), &x, &y),
        ));
        for (kind, g) in wanted {
            let t = match kind {
                "error bars" => &mut bars,
                "drawn objects" => &mut drawn,
                "turned text" => &mut turns,
                "tick-indexed names" => &mut ticks,
                _ => tallies.entry(format).or_default(),
            };
            let mut edit = ProjectEdit::open(bytes.clone()).expect("opened before");
            let id = match edit.add_graph(&g, &[]) {
                Ok(id) => id,
                Err(e) => {
                    t.refused += 1;
                    let why = e.to_string();
                    let why = why.split(": record ").next().unwrap_or(&why).to_string();
                    if !t.reasons.contains_key(&why) {
                        println!("first refused: {file} {kind}: {why}");
                    }
                    *t.reasons.entry(why).or_insert(0) += 1;
                    continue;
                }
            };
            let out = match edit.to_bytes() {
                Ok(o) => o,
                Err(e) => {
                    t.wrong += 1;
                    println!("WRONG {file} {kind}: accepted, then {e}");
                    continue;
                }
            };
            if let Ok(dir) = std::env::var("EXODUS_GRAPH_OUT")
                && kind == "line"
            {
                std::fs::write(PathBuf::from(dir).join(&file), &out).expect("write");
            }
            let back = read_project(&out).expect("reads back").project;
            let got = match back.root.window(id) {
                Some(Window::Graph(got)) => got,
                _ => {
                    t.wrong += 1;
                    println!("WRONG {file} {kind}: no graph {id:?}");
                    continue;
                }
            };
            let dpi_unit = 72.0 / 300.0;
            let (mut a, mut b) = (Vec::new(), Vec::new());
            others(&before.root, &g.name, &mut a);
            others(&back.root, &g.name, &mut b);
            if let Some(what) = graph_differs(&g, got, dpi_unit) {
                t.wrong += 1;
                println!("WRONG {file} {kind}: {what}");
            } else if a != b {
                t.wrong += 1;
                println!("WRONG {file} {kind}: another window changed");
            } else {
                t.written += 1;
            }
        }
    }
    let mut wrong = bars.wrong;
    for (name, t) in tallies.iter().map(|(n, t)| (*n, t)).chain([
        ("error bars", &bars),
        ("drawn objects", &drawn),
        ("turned text", &turns),
        ("tick-indexed names", &ticks),
    ]) {
        println!(
            "{name}: files {}, written {}, refused {}, wrong {}",
            taken.get(name).copied().unwrap_or(0),
            t.written,
            t.refused,
            t.wrong
        );
        let mut r: Vec<_> = t.reasons.iter().collect();
        r.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (why, n) in r.iter().take(15) {
            println!("  {n:4} {why}");
        }
        wrong += t.wrong;
    }
    assert_eq!(wrong, 0, "wrong graphs");
    assert!(ticks.written > 0, "no tick-indexed axis written");
    let written: usize = tallies.values().map(|t| t.written).sum();
    assert!(written > 100, "only {written} graphs written");
}
