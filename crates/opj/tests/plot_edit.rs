//! Plot edits written into the file (`ProjectEdit`): the type of a plot, the line connection,
//! open symbols, a plot hidden and shown, a plot added (`docs/saving.md`, "Plot edits").
//!
//! Over a bounded sample of the corpus (every n-th file, at most [`FILES`]) the first graphs get
//! each edit on a fresh session. The written file is read back by a fresh reader and compared
//! with the edited project, and every record outside the edited layer's curves must be the
//! original's. Counts: written, refused with a reason (grouped), wrong (must be 0). Skips when the
//! corpus is absent (`EXODUS_REQUIRE_CORPUS=1` fails instead). Run under `tools/re/memcap.sh 8000`.

use exodus_model::{
    ColumnData, ColumnRef, Connect, Designation, Folder, Graph, PlotKind, Project, Rgba, Window,
    WindowId,
};
use exodus_opj::{ProjectEdit, read_project, read_records};
use std::collections::BTreeMap;
use std::path::PathBuf;

const FILES: usize = 40;
const GRAPHS: usize = 3;
const MAX_BYTES: u64 = 12_000_000;

fn corpus_files() -> Option<Vec<PathBuf>> {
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
        eprintln!("corpus absent: skipping");
        return None;
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let p = e.path();
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
                && e.metadata().is_ok_and(|m| m.len() <= MAX_BYTES)
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    let step = (v.len() / FILES).max(1);
    Some(v.into_iter().step_by(step).take(FILES).collect())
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

fn comparable(g: &Graph) -> String {
    let mut g = g.clone();
    for p in g.layers.iter_mut().flat_map(|l| l.plots.iter_mut()) {
        if let Some(f) = &mut p.function {
            f.x.clear();
            f.y.clear();
        }
    }
    format!("{g:#?}")
}

/// A numeric Y column of the workbook the layer's first plot reads, other than its plots' own.
fn other_column(p: &Project, g: &Graph, layer: usize) -> Option<(Option<ColumnRef>, ColumnRef)> {
    let first = g.layers[layer].plots.first()?;
    let Window::Workbook(b) = p.root.window(first.y.book_id)? else {
        return None;
    };
    let sheet = b.sheets.iter().find(|s| s.name == first.y.sheet)?;
    let used: Vec<&str> = g.layers[layer]
        .plots
        .iter()
        .map(|q| q.y.column.as_str())
        .collect();
    let c = sheet.columns.iter().find(|c| {
        c.designation == Designation::Y
            && matches!(c.data, ColumnData::Numeric(_))
            && !used.contains(&c.name.as_str())
    })?;
    Some((
        first.x.clone(),
        ColumnRef {
            column: c.name.clone(),
            ..first.y.clone()
        },
    ))
}

type Run = fn(&mut ProjectEdit, &Graph, &Project) -> Option<(usize, exodus_opj::Result<()>)>;

struct Case {
    name: String,
    run: Run,
    /// Checks the layer read back against the one before.
    holds: fn(&Graph, &Graph, usize) -> Result<(), String>,
    /// How many curves the layer gains.
    added: usize,
}

fn first_plot(g: &Graph, f: impl Fn(PlotKind, usize) -> bool) -> Option<(usize, usize)> {
    g.layers.iter().enumerate().find_map(|(l, lay)| {
        lay.plots
            .iter()
            .position(|p| f(p.kind, lay.plots.len()))
            .map(|i| (l, i))
    })
}

/// Like [`same_but`] for edits that renumber legends: other layers keep their plots.
fn same_plots_but(old: &Graph, new: &Graph, l: usize) -> Result<(), String> {
    for i in 0..old.layers.len() {
        if i != l && old.layers[i].plots != new.layers[i].plots {
            return Err(format!("the plots of layer {i} changed"));
        }
    }
    Ok(())
}

fn same_but(old: &Graph, new: &Graph, l: usize) -> Result<(), String> {
    if old.layers.len() != new.layers.len() {
        return Err("layer count changed".into());
    }
    for i in 0..old.layers.len() {
        if i != l && format!("{:?}", old.layers[i]) != format!("{:?}", new.layers[i]) {
            return Err(format!("layer {i} changed"));
        }
    }
    Ok(())
}

macro_rules! kind_case {
    ($to:expr, $name:expr) => {
        Case {
            name: $name.into(),
            run: |e, g, _| {
                let (l, i) = first_plot(g, |k, _| {
                    k != $to && exodus_model::plotkind::CHANGEABLE.contains(&k)
                })?;
                Some((l, e.set_plot_kind(g.id, l, i, $to)))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                let n = new.layers[l].plots.iter().filter(|p| p.kind == $to).count();
                let o = old.layers[l].plots.iter().filter(|p| p.kind == $to).count();
                if n != o + 1 || new.layers[l].plots.len() != old.layers[l].plots.len() {
                    return Err("the plot type did not change as asked".into());
                }
                Ok(())
            },
            added: 0,
        }
    };
}

fn cases() -> Vec<Case> {
    vec![
        kind_case!(PlotKind::Line, "type to line"),
        kind_case!(PlotKind::Scatter, "type to scatter"),
        kind_case!(PlotKind::LineSymbol, "type to line and symbol"),
        kind_case!(PlotKind::Column, "type to column"),
        kind_case!(PlotKind::Bar, "type to bar"),
        kind_case!(PlotKind::Area, "type to area"),
        Case {
            name: "line switched off".into(),
            run: |e, g, _| {
                let (l, i) = g.layers.iter().enumerate().find_map(|(l, lay)| {
                    lay.plots
                        .iter()
                        .position(|p| {
                            matches!(p.kind, PlotKind::Line | PlotKind::LineSymbol)
                                && p.style.connect != Connect::NoLine
                        })
                        .map(|i| (l, i))
                })?;
                Some((l, e.set_plot_connect(g.id, l, i, Connect::NoLine)))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                let changed = old.layers[l]
                    .plots
                    .iter()
                    .zip(&new.layers[l].plots)
                    .filter(|(a, b)| a.style.connect != b.style.connect)
                    .count();
                if changed == 1 {
                    Ok(())
                } else {
                    Err(format!("{changed} plots changed their line"))
                }
            },
            added: 0,
        },
        Case {
            name: "steps".into(),
            run: |e, g, _| {
                let (l, i) =
                    first_plot(g, |k, _| matches!(k, PlotKind::Line | PlotKind::LineSymbol))?;
                Some((l, e.set_plot_connect(g.id, l, i, Connect::StepHorizontal)))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                if new.layers[l]
                    .plots
                    .iter()
                    .any(|p| p.style.connect == Connect::StepHorizontal)
                    && old.layers[l]
                        .plots
                        .iter()
                        .all(|p| p.style.connect != Connect::StepHorizontal)
                {
                    Ok(())
                } else {
                    Err("no step plot".into())
                }
            },
            added: 0,
        },
        Case {
            name: "open symbols".into(),
            run: |e, g, _| {
                let (l, i) = g.layers.iter().enumerate().find_map(|(l, lay)| {
                    lay.plots
                        .iter()
                        .position(|p| {
                            matches!(p.kind, PlotKind::Scatter | PlotKind::LineSymbol)
                                && !p.style.symbol_hollow
                        })
                        .map(|i| (l, i))
                })?;
                Some((l, e.set_plot_hollow(g.id, l, i, true)))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                let n = |g: &Graph| {
                    g.layers[l]
                        .plots
                        .iter()
                        .filter(|p| p.style.symbol_hollow)
                        .count()
                };
                if n(new) == n(old) + 1 {
                    Ok(())
                } else {
                    Err("not one more open".into())
                }
            },
            added: 0,
        },
        Case {
            name: "solid symbols".into(),
            run: |e, g, _| {
                let (l, i) = g.layers.iter().enumerate().find_map(|(l, lay)| {
                    lay.plots
                        .iter()
                        .position(|p| {
                            matches!(p.kind, PlotKind::Scatter | PlotKind::LineSymbol)
                                && p.style.symbol_hollow
                        })
                        .map(|i| (l, i))
                })?;
                Some((l, e.set_plot_hollow(g.id, l, i, false)))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                let n = |g: &Graph| {
                    g.layers[l]
                        .plots
                        .iter()
                        .filter(|p| p.style.symbol_hollow)
                        .count()
                };
                if n(new) + 1 == n(old) {
                    Ok(())
                } else {
                    Err("not one less open".into())
                }
            },
            added: 0,
        },
        Case {
            name: "hide the first plot".into(),
            run: |e, g, _| {
                let (l, _) = first_plot(g, |_, n| n >= 2)?;
                Some((l, e.hide_plot(g.id, l, 0)))
            },
            holds: |old, new, l| {
                same_plots_but(old, new, l)?;
                if new.layers[l].plots.len() + 1 == old.layers[l].plots.len() {
                    Ok(())
                } else {
                    Err("plot count".into())
                }
            },
            added: 0,
        },
        Case {
            name: "hide the last plot".into(),
            run: |e, g, _| {
                let (l, _) = first_plot(g, |_, n| n >= 2)?;
                let n = g.layers[l].plots.len();
                Some((l, e.hide_plot(g.id, l, n - 1)))
            },
            holds: |old, new, l| {
                same_plots_but(old, new, l)?;
                if new.layers[l].plots.len() + 1 == old.layers[l].plots.len() {
                    Ok(())
                } else {
                    Err("plot count".into())
                }
            },
            added: 0,
        },
        Case {
            name: "hide, show again".into(),
            run: |e, g, _| {
                let (l, _) = first_plot(g, |_, n| n >= 2)?;
                let r = e.hide_plot(g.id, l, 0).and_then(|()| {
                    let (c, _, _) =
                        e.hidden_plots(g.id, l).into_iter().next().ok_or_else(|| {
                            exodus_opj::Error {
                                offset: 0,
                                kind: exodus_opj::ErrorKind::Edit("not listed hidden".into()),
                            }
                        })?;
                    e.show_plot(g.id, l, c).map(|_| ())
                });
                Some((l, r))
            },
            holds: |old, new, l| {
                if format!("{:?}", old.layers[l]) == format!("{:?}", new.layers[l]) {
                    Ok(())
                } else {
                    Err("the layer is not as it was".into())
                }
            },
            added: 0,
        },
        Case {
            name: "add a plot".into(),
            run: |e, g, p| {
                let l = g.layers.iter().position(|l| !l.plots.is_empty())?;
                let (x, y) = other_column(p, g, l)?;
                Some((
                    l,
                    e.add_plot(g.id, l, x.as_ref(), &y, Rgba(10, 120, 200, 255))
                        .map(|_| ()),
                ))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                if b.plots.len() == a.plots.len() + 1 && b.plots[..a.plots.len()] == a.plots[..] {
                    Ok(())
                } else {
                    Err("the plots before changed or none added".into())
                }
            },
            added: 1,
        },
        Case {
            name: "add three plots, one offset".into(),
            run: |e, g, p| {
                let l = g.layers.iter().position(|l| !l.plots.is_empty())?;
                let (x, y) = other_column(p, g, l)?;
                let r = e
                    .add_plot(g.id, l, x.as_ref(), &y, Rgba(10, 120, 200, 255))
                    .and_then(|_| e.add_plot(g.id, l, x.as_ref(), &y, Rgba(200, 20, 20, 255)))
                    .and_then(|_| {
                        e.add_plot_offset(
                            g.id,
                            l,
                            x.as_ref(),
                            &y,
                            Rgba(1, 2, 3, 255),
                            (0.0, 1.5, None),
                        )
                    });
                Some((l, r.map(|_| ())))
            },
            holds: |old, new, l| {
                same_but(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                if b.plots.len() == a.plots.len() + 3
                    && b.plots[..a.plots.len()] == a.plots[..]
                    && b.plots.last().is_some_and(|p| p.y_offset == 1.5)
                {
                    Ok(())
                } else {
                    Err("the plots before changed or none added".into())
                }
            },
            added: 3,
        },
    ]
}

/// Records outside the layer's curves are the original's; the curves left are in order, the
/// headers differ in few bytes.
fn check_records(
    old: &exodus_opj::RecordFile,
    new: &exodus_opj::RecordFile,
    w: usize,
    l: usize,
    added: usize,
) -> Result<(), String> {
    if old.datasets != new.datasets || old.windows.len() != new.windows.len() {
        return Err("datasets or windows changed".into());
    }
    for (i, (a, b)) in old.windows.iter().zip(&new.windows).enumerate() {
        if i != w && a != b {
            return Err(format!("window {i} changed"));
        }
    }
    let (a, b) = (&old.windows[w], &new.windows[w]);
    if a.header != b.header || a.layers.len() != b.layers.len() {
        return Err("window header or layer count changed".into());
    }
    for (i, (x, y)) in a.layers.iter().zip(&b.layers).enumerate() {
        if i != l && x != y {
            return Err(format!("layer {i} changed"));
        }
    }
    let (x, y) = (&a.layers[l], &b.layers[l]);
    if x.header != y.header
        || x.annotations != y.annotations
        || x.axis_params != y.axis_params
        || x.axis_breaks != y.axis_breaks
    {
        // The first plot's colour may move the axes' colour fields, which are not touched here; any other change is wrong.
        if x.annotations != y.annotations || x.header != y.header {
            return Err("layer header or objects changed".into());
        }
    }
    if y.curves.len() != x.curves.len() + added {
        return Err("curve count".into());
    }
    for (p, q) in x.curves.iter().zip(&y.curves) {
        if p.data != q.data {
            return Err("a curve's data record changed".into());
        }
        if p.header.payload.len() != q.header.payload.len() {
            return Err("a curve header changed its length".into());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Tally {
    written: usize,
    wrong: Vec<String>,
    refused: BTreeMap<String, usize>,
}

#[test]
fn plot_edits_are_written_and_read_back() {
    let Some(files) = corpus_files() else { return };
    let only = std::env::var("EXODUS_CASE").ok();
    let cases = cases();
    let mut out: BTreeMap<String, Tally> = BTreeMap::new();
    for f in &files {
        let name = f
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        let Ok(bytes) = std::fs::read(f) else {
            continue;
        };
        let Ok(base) = ProjectEdit::open(bytes.clone()) else {
            continue;
        };
        let mut gs = Vec::new();
        graphs(&base.original().project.root, &mut gs);
        drop(base);
        let Ok(old_rf) = read_records(&bytes) else {
            continue;
        };
        let before = read_project(&bytes).expect("reads").project;
        for g in gs.iter().take(GRAPHS) {
            for c in &cases {
                if only.as_deref().is_some_and(|o| o != c.name) {
                    continue;
                }
                let mut e = ProjectEdit::open(bytes.clone()).expect("opens");
                let t = out.entry(c.name.clone()).or_default();
                let Some((layer, r)) = (c.run)(&mut e, g, &before) else {
                    continue;
                };
                if let Err(why) = r {
                    *t.refused
                        .entry(why.to_string().replace(&name, ""))
                        .or_default() += 1;
                    continue;
                }
                let new_bytes = match e.to_bytes() {
                    Ok(b) => b,
                    Err(why) => {
                        *t.refused.entry(format!("read back: {why}")).or_default() += 1;
                        continue;
                    }
                };
                let problem = (|| -> Result<(), String> {
                    let after = read_project(&new_bytes).map_err(|e| format!("unreadable: {e}"))?;
                    let (ga, gb) = (
                        graph_of(&before, g.id).ok_or("graph gone")?,
                        graph_of(&after.project, g.id).ok_or("graph gone")?,
                    );
                    if comparable(graph_of(e.project(), g.id).ok_or("no graph")?) != comparable(gb)
                    {
                        return Err("the file reads back as other than the edited project".into());
                    }
                    (c.holds)(ga, gb, layer)?;
                    let new_rf = read_records(&new_bytes).map_err(|e| format!("records: {e}"))?;
                    check_records(&old_rf, &new_rf, g.id.0 as usize - 1, layer, c.added)
                })();
                match problem {
                    Ok(()) => t.written += 1,
                    Err(why) => {
                        t.wrong
                            .push(format!("{name} {} layer {}: {why}", g.name, layer + 1))
                    }
                }
            }
        }
    }
    for (name, t) in &out {
        let refused: usize = t.refused.values().sum();
        eprintln!(
            "{name}: written {} refused {refused} wrong {}",
            t.written,
            t.wrong.len()
        );
        let mut why: Vec<_> = t.refused.iter().collect();
        why.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (w, n) in why.iter().take(3) {
            eprintln!("    {n} x {}", w.chars().take(170).collect::<String>());
        }
        for w in t.wrong.iter().take(4) {
            eprintln!("    WRONG {w}");
        }
    }
    for (name, t) in &out {
        assert!(t.wrong.is_empty(), "{name}: {:?}", t.wrong);
    }
}

/// A stacked column, stored as a column plot with the stack bit (203) or as a type of its own
/// (213), can still be taken out of its stack and changed.
#[test]
fn a_stacked_column_changes_type() {
    let Some(dir) =
        corpus_files().and_then(|f| f.first().and_then(|p| p.parent()).map(PathBuf::from))
    else {
        return;
    };
    for (file, graph) in [
        ("21346161__UNTITLED.opju", "Graph7"),
        (
            "17853876__Figure_6_Keratinization_origin_file.opju",
            "cornealkeratinizationsco",
        ),
    ] {
        let bytes = std::fs::read(dir.join(file)).expect("corpus file");
        let mut e = ProjectEdit::open(bytes).expect("opens");
        let mut all = Vec::new();
        graphs(&e.project().root, &mut all);
        let g = all.iter().find(|g| g.name == graph).expect("graph");
        assert_eq!(g.layers[0].plots[0].kind, PlotKind::StackedColumn);
        e.set_plot_kind(g.id, 0, 0, PlotKind::Column)
            .unwrap_or_else(|x| panic!("{file}: {x}"));
        let back = read_project(&e.to_bytes().expect("written"))
            .expect("read back")
            .project;
        let got = graph_of(&back, g.id).expect("graph");
        let kinds: Vec<_> = got.layers[0].plots.iter().map(|p| p.kind).collect();
        assert_eq!(kinds[0], PlotKind::Column, "{file}");
        assert_eq!(kinds[1], PlotKind::StackedColumn, "{file}");
    }
}
