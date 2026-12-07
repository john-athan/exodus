//! Graph edits written into the file (`ProjectEdit` graph operations), proved without Origin:
//! see `docs/saving.md`, "Graphs".
//!
//! Over the corpus, every graph of every file gets each edit of a battery (each axis range,
//! scale, step and minor ticks, each axis title same length and longer, each plot's colour,
//! line width and style, symbol, size and symbol colour, each text and legend, a plot hidden).
//! Each written file is read back by a fresh reader and checked here, independently of the
//! writer's own verification: the edited fields hold what was set, the whole project equals
//! the writer's edited project, and every record outside the edited graphs' layer headers,
//! curve headers and text records is byte for byte the original. Counts: written and read back,
//! refused with a reason, wrong (must be 0).
//!
//! Corpus tests skip when the corpus is absent; `ORDINATE_REQUIRE_CORPUS=1` makes them fail.
//! Run them under `tools/re/memcap.sh 4096`.

use ordinate_model::{Folder, Graph, Project, Rgba, Scale, Symbol, Window, WindowId};
use ordinate_opj::records::{AnnotationRec, Block2, RecordFile, WindowRec};
use ordinate_opj::{GraphAxis, ProjectEdit, read_project, read_records};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

fn corpus_files() -> Option<Vec<PathBuf>> {
    let dir = std::env::var_os("ORDINATE_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        if std::env::var("ORDINATE_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("ORDINATE_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set ORDINATE_CORPUS)");
        return None;
    };
    let mut v = Vec::new();
    for d in [dir.clone(), dir.join("reader-tests")] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                }) {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    Some(v)
}

fn graphs(f: &Folder, out: &mut Vec<Graph>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            out.push(g.clone());
        }
    }
    for s in &f.folders {
        graphs(s, out);
    }
}

fn graph_of(p: &Project, id: WindowId) -> Option<&Graph> {
    match p.root.window(id) {
        Some(Window::Graph(g)) => Some(g),
        _ => None,
    }
}

/// A graph as compared: function points are computed on reading from the x range, not stored.
fn comparable(g: &Graph) -> String {
    let mut g = g.clone();
    for p in g.layers.iter_mut().flat_map(|l| l.plots.iter_mut()) {
        if let Some(f) = &mut p.function {
            f.x.clear();
            f.y.clear();
        }
    }
    // Pixels as a hash: printed they are a line per byte.
    let mut pixels = Vec::new();
    for pic in g.layers.iter_mut().flat_map(|l| l.pictures.iter_mut()) {
        let bytes = std::mem::take(&mut pic.rgba);
        let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
        });
        pixels.push((bytes.len(), h));
    }
    format!("{g:#?}{pixels:?}")
}

/// What one edit should read back as.
#[derive(Debug)]
enum Want {
    Range(usize, GraphAxis, f64, f64),
    Scale(usize, GraphAxis, Scale),
    Ticks(usize, GraphAxis, f64, u32),
    Title(usize, GraphAxis, String),
    Color(usize, usize, Rgba),
    Width(usize, usize, f64),
    Dashed(usize, usize),
    Symbol(usize, usize, Symbol, f64),
    SymbolColor(usize, usize, Rgba),
    Text(usize, usize, String),
    Legend(usize, String),
    Plots(usize, usize),
}

fn axis(g: &Graph, l: usize, a: GraphAxis) -> &ordinate_model::Axis {
    match a {
        GraphAxis::X => &g.layers[l].x,
        GraphAxis::Y => &g.layers[l].y,
    }
}

/// Whether the graph read back holds what the edit set.
fn holds(g: &Graph, w: &Want) -> bool {
    match w {
        Want::Range(l, a, f, t) => axis(g, *l, *a).from == *f && axis(g, *l, *a).to == *t,
        Want::Scale(l, a, s) => axis(g, *l, *a).scale == *s,
        Want::Ticks(l, a, s, m) => {
            axis(g, *l, *a).major_step == Some(*s) && axis(g, *l, *a).minor_count == *m
        }
        Want::Title(l, a, t) => axis(g, *l, *a).title == *t,
        Want::Color(l, p, c) => g.layers[*l].plots[*p].style.color == *c,
        // Stored in 1/500 pt times the layer's element factor (at most 10).
        Want::Width(l, p, w) => (g.layers[*l].plots[*p].style.line_width - w).abs() <= 0.0101,
        Want::Dashed(l, p) => !g.layers[*l].plots[*p].style.dash.is_empty(),
        Want::Symbol(l, p, s, size) => {
            let st = &g.layers[*l].plots[*p].style;
            st.symbol == *s && (st.symbol_size - size).abs() <= 0.0101
        }
        Want::SymbolColor(l, p, c) => {
            let st = &g.layers[*l].plots[*p].style;
            st.symbol_color.unwrap_or(st.color) == *c
        }
        Want::Text(l, i, t) => g.layers[*l].texts.get(*i).is_some_and(|x| x.text == *t),
        Want::Legend(l, t) => g.layers[*l].legend.as_ref().is_some_and(|x| x.text == *t),
        Want::Plots(l, n) => g.layers[*l].plots.len() == *n,
    }
}

type Battery = fn(&mut ProjectEdit, &Graph, &mut Vec<(Want, ordinate_opj::Result<()>)>);

const AXES: [GraphAxis; 2] = [GraphAxis::X, GraphAxis::Y];

/// A title or text of the same length: each letter or digit turned into the next one.
fn same_length(t: &str) -> String {
    t.chars()
        .map(|c| match c {
            'a'..='y' | 'A'..='Y' | '0'..='8' => char::from(c as u8 + 1),
            'z' => 'a',
            'Z' => 'A',
            '9' => '0',
            c => c,
        })
        .collect()
}

fn battery() -> Vec<(&'static str, Battery)> {
    vec![
        ("axis range", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for a in AXES {
                    let ax = if a == GraphAxis::X {
                        &layer.x
                    } else {
                        &layer.y
                    };
                    let (f, t) = (ax.from, ax.to);
                    let (f2, t2) = if ax.scale == Scale::Linear {
                        (f + (t - f) * 0.125, t - (t - f) * 0.25)
                    } else {
                        (f, t * 2.0)
                    };
                    let r = e.set_axis_range(g.id, l, a, f2, t2);
                    out.push((Want::Range(l, a, f2, t2), r));
                }
            }
        }),
        ("axis scale", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for a in AXES {
                    let ax = if a == GraphAxis::X {
                        &layer.x
                    } else {
                        &layer.y
                    };
                    let s = if ax.scale == Scale::Log10 {
                        Scale::Linear
                    } else {
                        Scale::Log10
                    };
                    out.push((Want::Scale(l, a, s), e.set_axis_scale(g.id, l, a, s)));
                }
            }
        }),
        ("major step and minor ticks", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for a in AXES {
                    let ax = if a == GraphAxis::X {
                        &layer.x
                    } else {
                        &layer.y
                    };
                    let step = ((ax.to - ax.from).abs() / 4.0).max(1e-9);
                    let r = e
                        .set_axis_step(g.id, l, a, Some(step))
                        .and_then(|()| e.set_axis_minor(g.id, l, a, 3));
                    out.push((Want::Ticks(l, a, step, 3), r));
                }
            }
        }),
        ("axis title, same length", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for a in AXES {
                    let ax = if a == GraphAxis::X {
                        &layer.x
                    } else {
                        &layer.y
                    };
                    let t = same_length(&ax.title);
                    out.push((
                        Want::Title(l, a, t.clone()),
                        e.set_axis_title(g.id, l, a, &t),
                    ));
                }
            }
        }),
        ("axis title, longer", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for a in AXES {
                    let ax = if a == GraphAxis::X {
                        &layer.x
                    } else {
                        &layer.y
                    };
                    let t = format!(
                        "{} \u{b5}m, a longer title of {} bytes and more",
                        ax.title,
                        ax.title.len() + 200
                    ) + &"x".repeat(150);
                    out.push((
                        Want::Title(l, a, t.clone()),
                        e.set_axis_title(g.id, l, a, &t),
                    ));
                }
            }
        }),
        ("plot colour", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (p, _) in layer.plots.iter().enumerate() {
                    let c = Rgba(12, 120 + p as u8 % 100, 200, 255);
                    out.push((Want::Color(l, p, c), e.set_plot_color(g.id, l, p, c)));
                }
            }
        }),
        ("line width", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (p, _) in layer.plots.iter().enumerate() {
                    let w = 2.5;
                    out.push((Want::Width(l, p, w), e.set_plot_line_width(g.id, l, p, w)));
                }
            }
        }),
        ("line style", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (p, _) in layer.plots.iter().enumerate() {
                    out.push((Want::Dashed(l, p), e.set_plot_line_style(g.id, l, p, 1)));
                }
            }
        }),
        ("symbol shape and size", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (p, plot) in layer.plots.iter().enumerate() {
                    let s = if plot.style.symbol == Symbol::Diamond {
                        Symbol::Circle
                    } else {
                        Symbol::Diamond
                    };
                    let r = e
                        .set_plot_symbol(g.id, l, p, s)
                        .and_then(|()| e.set_plot_symbol_size(g.id, l, p, 7.0));
                    out.push((Want::Symbol(l, p, s, 7.0), r));
                }
            }
        }),
        ("symbol colour", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (p, _) in layer.plots.iter().enumerate() {
                    let c = Rgba(200, 30, 90, 255);
                    out.push((
                        Want::SymbolColor(l, p, c),
                        e.set_plot_symbol_color(g.id, l, p, c),
                    ));
                }
            }
        }),
        ("text, same length", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (i, t) in layer.texts.iter().enumerate() {
                    let s = same_length(&t.text);
                    out.push((Want::Text(l, i, s.clone()), e.set_text(g.id, l, i, &s)));
                }
            }
        }),
        ("text, longer", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                for (i, t) in layer.texts.iter().enumerate() {
                    let s = format!("{} (edited in ordinate, 25 \u{b0}C)", t.text);
                    out.push((Want::Text(l, i, s.clone()), e.set_text(g.id, l, i, &s)));
                }
            }
        }),
        ("legend text", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                if let Some(t) = &layer.legend {
                    let s = format!("{}\nedited", t.text);
                    out.push((Want::Legend(l, s.clone()), e.set_legend_text(g.id, l, &s)));
                }
            }
        }),
        ("hide the last plot", |e, g, out| {
            for (l, layer) in g.layers.iter().enumerate() {
                let n = layer.plots.len();
                if n >= 2 {
                    out.push((Want::Plots(l, n - 1), e.hide_plot(g.id, l, n - 1)));
                }
            }
        }),
    ]
}

/// The annotations of a layer depth first.
fn flat<'r>(list: &'r [AnnotationRec], out: &mut Vec<&'r AnnotationRec>) {
    for a in list {
        out.push(a);
        if let Block2::Group { members, .. } = &a.block2 {
            flat(members, out);
        }
    }
}

/// Records by name (those a graph edit may change), and every other record.
type Split = (Vec<(String, Vec<u8>)>, Vec<Vec<u8>>);

/// Every record of a window that may differ after a graph edit, by name, and every other one.
fn window_records(w: &WindowRec) -> Split {
    let mut editable = Vec::new();
    let mut fixed = vec![w.header.payload.clone()];
    for (li, l) in w.layers.iter().enumerate() {
        editable.push((format!("layer {li} header"), l.header.payload.clone()));
        for (ci, c) in l.curves.iter().enumerate() {
            editable.push((format!("layer {li} curve {ci}"), c.header.payload.clone()));
            fixed.push(c.data.payload.clone());
        }
        let mut all = Vec::new();
        flat(&l.annotations, &mut all);
        for (k, a) in all.iter().enumerate() {
            editable.push((
                format!("layer {li} text {k} header"),
                a.header.payload.clone(),
            ));
            match &a.block2 {
                Block2::Data(r) => {
                    editable.push((format!("layer {li} text {k}"), r.payload.clone()))
                }
                Block2::Group { announced, .. } => fixed.push(announced.to_le_bytes().to_vec()),
            }
            fixed.push(a.block1.payload.clone());
            fixed.push(a.block3.payload.clone());
        }
        for r in l.axis_breaks.iter().chain(l.axis_params.iter().flatten()) {
            fixed.push(r.payload.clone());
        }
    }
    (editable, fixed)
}

/// Whether every record outside the edited graphs is the original, and inside them only
/// layer headers, curve headers and text records changed. `Err` names the first other change.
fn only_graph_records(a: &RecordFile, b: &RecordFile, edited: &[usize]) -> Result<usize, String> {
    if a.global != b.global
        || a.datasets != b.datasets
        || a.parameters != b.parameters
        || a.notes != b.notes
        || a.tree != b.tree
        || a.windows.len() != b.windows.len()
    {
        return Err("a record outside the windows changed".into());
    }
    let mut changed = 0;
    for (wi, (x, y)) in a.windows.iter().zip(&b.windows).enumerate() {
        if !edited.contains(&wi) {
            if x != y {
                return Err(format!("window {wi}, which no edit touched, changed"));
            }
            continue;
        }
        let ((ex, fx), (ey, fy)) = (window_records(x), window_records(y));
        if fx != fy || ex.len() != ey.len() {
            return Err(format!(
                "window {wi}: a record no graph edit writes changed"
            ));
        }
        changed += ex.iter().zip(&ey).filter(|(p, q)| p.1 != q.1).count();
    }
    Ok(changed)
}

/// The writer's reason without the error's offset, cut at its first aside or number.
fn reason(m: &str) -> String {
    let m = m.split_once("edit refused: ").map_or(m, |x| x.1);
    let cut = m
        .find([' ', ';'])
        .and_then(|_| m.find(|c: char| c.is_ascii_digit() || c == '(' || c == ';'))
        .unwrap_or(m.len())
        .min(120);
    m[..cut].trim().to_string()
}

#[test]
fn corpus_graph_edits_read_back_as_edited() {
    let Some(files) = corpus_files() else { return };
    let step = if cfg!(debug_assertions) { 8 } else { 1 };
    if step > 1 {
        eprintln!("debug build: every {step}th corpus file (all of them with --release)");
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut why: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    let mut n_graphs = 0;
    let mut records_changed = 0;
    for p in files.iter().step_by(step) {
        let b = std::fs::read(p).unwrap();
        let Ok(probe) = ProjectEdit::open(b.clone()) else {
            continue;
        };
        let mut gs = Vec::new();
        graphs(&probe.project().root, &mut gs);
        drop(probe);
        if gs.is_empty() {
            continue;
        }
        n_graphs += gs.len();
        let records_before = read_records(&b).unwrap();
        for (name, f) in battery() {
            let mut e = ProjectEdit::open(b.clone()).unwrap();
            let mut tried: Vec<(WindowId, Want)> = Vec::new();
            for g in &gs {
                let mut out = Vec::new();
                f(&mut e, g, &mut out);
                for (w, r) in out {
                    match r {
                        Ok(()) => tried.push((g.id, w)),
                        Err(err) => {
                            *counts.entry(format!("{name}: refused")).or_default() += 1;
                            *why.entry(format!("{name}: {}", reason(&err.to_string())))
                                .or_default() += 1;
                        }
                    }
                }
            }
            if tried.is_empty() {
                continue;
            }
            let out = match e.to_bytes() {
                Ok(o) => o,
                Err(err) => {
                    // The writer's own read back refused the file: nothing is written, but an
                    // edit it accepted did not read back as set. Counted apart; must be 0.
                    *counts
                        .entry(format!("{name}: refused by verification"))
                        .or_default() += tried.len();
                    wrong.push(format!("{}: {name}: verification: {err}", p.display()));
                    continue;
                }
            };
            let back = match read_project(&out) {
                Ok(d) => d.project,
                Err(err) => {
                    wrong.push(format!(
                        "{}: {name}: does not read back: {err}",
                        p.display()
                    ));
                    continue;
                }
            };
            let edited: BTreeSet<WindowId> = tried.iter().map(|t| t.0).collect();
            let edited_wi: Vec<usize> = edited.iter().map(|id| id.0 as usize - 1).collect();
            match read_records(&out)
                .map_err(|e| e.to_string())
                .and_then(|after| only_graph_records(&records_before, &after, &edited_wi))
            {
                Ok(n) => records_changed += n,
                Err(m) => wrong.push(format!("{}: {name}: {m}", p.display())),
            }
            for id in &edited {
                let (want, got) = (graph_of(e.project(), *id), graph_of(&back, *id));
                if want.map(comparable) != got.map(comparable) {
                    wrong.push(format!(
                        "{}: {name}: graph {id:?} reads back otherwise than the edit made it",
                        p.display()
                    ));
                }
            }
            for (id, w) in &tried {
                let ok = graph_of(&back, *id).is_some_and(|g| holds(g, w));
                let key = if ok {
                    "written and read back"
                } else {
                    wrong.push(format!("{}: {name}: {w:?} not held", p.display()));
                    "WRONG"
                };
                *counts.entry(format!("{name}: {key}")).or_default() += 1;
            }
        }
    }
    eprintln!("{n_graphs} graphs; {records_changed} graph records rewritten");
    for (k, v) in &counts {
        eprintln!("{v:7}  {k}");
    }
    eprintln!("refusals by reason:");
    for (k, v) in &why {
        eprintln!("{v:7}  {k}");
    }
    for w in wrong.iter().take(30) {
        eprintln!("WRONG {w}");
    }
    assert!(wrong.is_empty(), "{} wrong", wrong.len());
}

/// The frames a graph edit writes are Origin's own: re-encoding every graph layer header and
/// curve header (token records) and every text record (raw records) of the `.opju` corpus
/// gives the bytes Origin wrote. An edited record is written with the same encoder.
#[test]
fn graph_records_re_encode_to_origins_bytes() {
    use ordinate_opj::encode;
    use ordinate_opj::opju_tree::Frame;
    let Some(files) = corpus_files() else { return };
    let step = if cfg!(debug_assertions) { 8 } else { 1 };
    let (mut same, mut other) = (BTreeMap::<&str, usize>::new(), Vec::new());
    for p in files.iter().step_by(step) {
        if !p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("opju"))
        {
            continue;
        }
        let b = std::fs::read(p).unwrap();
        let Ok(o) = ordinate_opj::Opju::parse(&b) else {
            continue;
        };
        for w in &o.tree().windows {
            for l in w.layers.iter().filter(|l| l.name.is_empty()) {
                let mut recs = vec![("layer header", &l.header)];
                recs.extend(l.curves.iter().map(|c| ("curve header", &c.header)));
                recs.extend(
                    l.annotations
                        .iter()
                        .filter(|a| a.header.payload.get(0x02) == Some(&0))
                        .map(|a| ("text", &a.block2)),
                );
                for (what, r) in recs {
                    let bytes = match r.frame {
                        Frame::Token => encode::token_record(&r.payload),
                        Frame::Raw => encode::raw_record(&r.payload),
                        _ => continue,
                    };
                    if bytes == b[r.offset..r.end] {
                        *same.entry(what).or_default() += 1;
                    } else {
                        other.push(format!("{}: {what} at {}", p.display(), r.offset));
                    }
                }
            }
        }
    }
    eprintln!(
        "re-encoded to Origin's bytes: {same:?}; other: {}",
        other.len()
    );
    for o in other.iter().take(10) {
        eprintln!("  {o}");
    }
    assert!(other.is_empty());
}
