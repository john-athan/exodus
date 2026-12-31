//! A second layer and more (`docs/format/new-graphs.md`, "Linked layers"), proved without
//! Origin: new double Y graphs and panels written into corpus files, and a layer added to and
//! removed from the graphs they hold.
//!
//! Run in release under `tools/re/memcap.sh 8000`. Skips when the corpus is absent.

use exodus_model::{
    Axis, AxisLine, AxisSide, Cell, ColumnData, ColumnRef, Folder, Graph, Layer, Link, Plot,
    PlotKind, PlotStyle, Rect, Rgba, Symbol, TextLabel, TickDir, Window, WindowId, is_missing,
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
                    // .opj columns are read as text and numbers, cell by cell.
                    let n = |x: f64| !is_missing(x) && x.is_finite();
                    let count = match &c.data {
                        ColumnData::Numeric(v) => v.iter().filter(|x| n(**x)).count(),
                        ColumnData::Mixed(v) => v
                            .iter()
                            .filter(|c| matches!(c, Cell::Number(x) if n(*x)))
                            .count(),
                        ColumnData::Text(_) => 0,
                    };
                    count > 2 && s.columns.iter().filter(|d| d.name == c.name).count() == 1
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
    Graph {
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
                    box_form: Default::default(),
                    box_quartiles: Default::default(),
                    box_mean: false,
                    box_join: false,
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
                heat: None,
            }],
            legend: Some(TextLabel {
                text: "\\l(1) %(1)".into(),
                x: 0.8,
                y: 0.03,
                size: 16.0,
                font: None,
                rotation: 0.0,
                color: Rgba(0, 0, 0, 255),
                frame: None,
                sample_length: 0.0,
                sample_width: 0.0,
            }),
            ..Layer::default()
        }],
        layout: None,
    }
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

/// A second layer on the frame of `under`: X linked, its Y axis at the right in red.
fn second_y(under: &Layer, x: &ColumnRef, y: &ColumnRef) -> Layer {
    let red = Rgba(0xF1, 0x40, 0x40, 255);
    let mut xa = under.x.clone();
    xa.title = String::new();
    xa.title_size = 0.0;
    xa.title_offset = None;
    xa.tick_labels_hidden = true;
    xa.line.shown = false;
    xa.opposite.shown = false;
    xa.grid_major.shown = false;
    xa.grid_minor.shown = false;
    xa.breaks = Vec::new();
    xa.categories = None;
    xa.opposite_labels = None;
    xa.label_formula = None;
    let mut ya = axis(7.0, "Current (mA)");
    ya.side = AxisSide::Right;
    (ya.color, ya.label_color, ya.title_color) = (red, red, red);
    let mut plot = graph(PlotKind::Line, x, y, None)
        .layers
        .remove(0)
        .plots
        .remove(0);
    plot.style.color = red;
    Layer {
        frame: under.frame,
        x: xa,
        y: ya,
        plots: vec![plot],
        link: Some(Link { layer: 0, x: true }),
        ..Layer::default()
    }
}

fn double_y(x: &ColumnRef, y: &ColumnRef) -> Graph {
    let mut g = graph(PlotKind::Line, x, y, None);
    let l = second_y(&g.layers[0], x, y);
    g.layers.push(l);
    g.layers[0].legend.as_mut().expect("legend").text = "\\l(1) %(1)\r\n\\l(2.1) %(2.1)".into();
    g
}

/// Four panels in a column that share the lowest one's X axis, lettered.
fn panels(x: &ColumnRef, y: &ColumnRef) -> Graph {
    let mut g = graph(PlotKind::Line, x, y, None);
    let base = g.layers.remove(0);
    for i in 0..4 {
        let mut l = base.clone();
        l.frame = Rect {
            x: 120.0,
            y: 30.0 + 130.0 * i as f64,
            width: 560.0,
            height: 120.0,
        };
        l.legend = None;
        if i < 3 {
            l.x.title = String::new();
            l.x.title_size = 0.0;
            l.x.tick_labels_hidden = true;
        }
        l.link = (i > 0).then_some(Link { layer: 0, x: true });
        l.texts.push(TextLabel {
            text: format!("({})", char::from(b'a' + i as u8)),
            x: 0.02,
            y: 0.04,
            size: 16.0,
            color: Rgba(0, 0, 0, 255),
            ..TextLabel::default()
        });
        g.layers.push(l);
    }
    g
}

#[derive(Default)]
struct Tally {
    written: usize,
    refused: usize,
    wrong: usize,
    reasons: BTreeMap<String, usize>,
}

impl Tally {
    fn refuse(&mut self, file: &str, what: &str, e: exodus_opj::Error) {
        self.refused += 1;
        let why = e.to_string();
        let why = why.split(": record ").next().unwrap_or(&why).to_string();
        if !self.reasons.contains_key(&why) {
            println!("first refused: {file} {what}: {why}");
        }
        *self.reasons.entry(why).or_insert(0) += 1;
    }
}

fn rest(f: &Folder, skip: &str) -> Vec<String> {
    let mut v = Vec::new();
    others(f, skip, &mut v);
    v
}

#[test]
fn further_layers_are_written_into_corpus_files() {
    let Some(files) = corpus() else { return };
    let limit: usize = std::env::var("EXODUS_GRAPH_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    let mut t: BTreeMap<(&str, &str), Tally> = BTreeMap::new();
    let mut skipped: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    // Every corpus file with EXODUS_GRAPH_FILES above the default, the large ones too.
    let largest: u64 = if limit > 40 { 40_000_000 } else { 8_000_000 };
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
        if std::fs::metadata(path).is_ok_and(|m| m.len() > largest) {
            *skipped.entry(("too large", format)).or_default() += 1;
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(edit) = ProjectEdit::open(bytes.clone()) else {
            *skipped
                .entry(("not opened for writing", format))
                .or_default() += 1;
            continue;
        };
        let before = edit.original().project.clone();
        let loose = edit
            .original()
            .warnings
            .iter()
            .find(|w| w.subject == "loose datasets")
            .map_or(String::new(), |w| w.message.clone());
        let Some((x, y, _)) = columns(&before.root, &loose) else {
            *skipped
                .entry(("no two number columns", format))
                .or_default() += 1;
            continue;
        };
        *taken.entry(format).or_insert(0) += 1;
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        for (what, g) in [
            ("new double Y", double_y(&x, &y)),
            ("new panels", panels(&x, &y)),
        ] {
            let t = t.entry((what, format)).or_default();
            let mut edit = ProjectEdit::open(bytes.clone()).expect("opened before");
            let id = match edit.add_graph(&g, &[]) {
                Ok(id) => id,
                Err(e) => {
                    t.refuse(&file, what, e);
                    continue;
                }
            };
            let out = match edit.to_bytes() {
                Ok(o) => o,
                Err(e) => {
                    t.wrong += 1;
                    println!("WRONG {file} {what}: accepted, then {e}");
                    continue;
                }
            };
            let back = read_project(&out).expect("reads back").project;
            let Some(Window::Graph(got)) = back.root.window(id) else {
                panic!("WRONG {file} {what}: no graph");
            };
            if let Some(why) = graph_differs(&g, got, 72.0 / 300.0) {
                t.wrong += 1;
                println!("WRONG {file} {what}: {why}");
            } else if rest(&before.root, &g.name) != rest(&back.root, &g.name) {
                t.wrong += 1;
                println!("WRONG {file} {what}: another window changed");
            } else {
                t.written += 1;
            }
        }
        // Into the graphs the file holds, and out again.
        let graphs: Vec<Graph> = before
            .root
            .all_windows()
            .into_iter()
            .filter_map(|w| match w {
                Window::Graph(g) if g.layout.is_none() && !g.layers.is_empty() => Some(g.clone()),
                _ => None,
            })
            .take(4)
            .collect();
        for g in graphs {
            let layer = second_y(&g.layers[0], &x, &y);
            let t_add = t.entry(("layer added", format)).or_default();
            let mut edit = ProjectEdit::open(bytes.clone()).expect("opened before");
            if let Err(e) = edit.add_layer(g.id, &layer, None) {
                t_add.refuse(&file, &g.name, e);
                continue;
            }
            let out = match edit.to_bytes() {
                Ok(o) => o,
                Err(e) => {
                    t_add.wrong += 1;
                    println!("WRONG {file} {}: accepted, then {e}", g.name);
                    continue;
                }
            };
            let back = read_project(&out).expect("reads back").project;
            let Some(Window::Graph(got)) = back.root.window(g.id) else {
                panic!("WRONG {file} {}: no graph", g.name);
            };
            if got.layers.len() != g.layers.len() + 1
                || got.layers[..g.layers.len()] != g.layers[..]
                || got.layers.last().map(|l| l.link) != Some(layer.link)
                || rest(&before.root, &g.name) != rest(&back.root, &g.name)
            {
                t_add.wrong += 1;
                println!("WRONG {file} {}: layers or windows changed", g.name);
                continue;
            }
            t_add.written += 1;
            let t_del = t.entry(("layer removed", format)).or_default();
            let mut edit = ProjectEdit::open(out).expect("opens again");
            if let Err(e) = edit.delete_layer(g.id, g.layers.len()) {
                t_del.refuse(&file, &g.name, e);
                continue;
            }
            match edit.to_bytes() {
                Ok(o) if o == bytes => t_del.written += 1,
                Ok(o) => {
                    let back = read_project(&o).expect("reads back").project;
                    if format!("{:?}", back.root) == format!("{:?}", before.root) {
                        t_del.written += 1;
                    } else {
                        t_del.wrong += 1;
                        println!("WRONG {file} {}: not as before", g.name);
                    }
                }
                Err(e) => {
                    t_del.wrong += 1;
                    println!("WRONG {file} {}: accepted, then {e}", g.name);
                }
            }
        }
    }
    let mut wrong = 0;
    for ((what, format), t) in &t {
        println!(
            "{what} {format}: written {}, refused {}, wrong {}",
            t.written, t.refused, t.wrong
        );
        let mut r: Vec<_> = t.reasons.iter().collect();
        r.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (why, n) in r.iter().take(8) {
            println!("  {n:4} {why}");
        }
        wrong += t.wrong;
    }
    println!("skipped: {skipped:?}");
    println!("files: {taken:?}");
    assert_eq!(wrong, 0, "wrong layers");
    let written: usize = t.values().map(|t| t.written).sum();
    assert!(written > 40, "only {written} written");
}
