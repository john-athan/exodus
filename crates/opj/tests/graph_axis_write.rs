//! Axis formatting written into the file (`ProjectEdit::set_axis_*`, `add_axis_break`), proved
//! without Origin: see `docs/saving.md`, "Axis formatting".
//!
//! About 40 files of the corpus (an even spread over its sorted list) get each setter on every
//! axis of every graph, one written file per file and setter. Each file is read back by a fresh
//! reader and checked here, independently of the writer's own verification: the field holds
//! what was set, the whole project equals the writer's edited project, and every record that
//! no axis edit writes is the original. Counts: written and read back, refused with a reason,
//! wrong (must be 0).
//!
//! Corpus tests skip when the corpus is absent; `EXODUS_REQUIRE_CORPUS=1` makes them fail.
//! Run under `tools/re/memcap.sh 8000`.

use exodus_model::{
    Axis, AxisLine, Folder, Graph, GridLine, Notation, Project, Rgba, Window, WindowId,
    indexed_color,
};
use exodus_opj::records::{RecordFile, WindowRec};
use exodus_opj::{GraphAxis, ProjectEdit, read_project, read_records};
use std::collections::BTreeMap;
use std::path::PathBuf;

const FILES: usize = 40;

/// Files of the corpus with axis breaks (`docs/format/opju.md`, "Axis breaks") and with
/// divide-by factor objects, small enough to run quickly.
const KNOWN: [&str; 5] = [
    "24349047__SCBO_Figs_and_data.opju",
    "23487298__SI.opju",
    "17948755__ALD_Growth_rate.opju",
    "17948755__Data_and_Graphs.opju",
    "22304099__20260901_SULTs_amyloid-tracers_dataset.opju",
];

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
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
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
    // Files up to 3 MB keep the run short; the spread over the sorted names is even.
    v.retain(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= 3_000_000));
    v.sort();
    let step = (v.len() / (FILES - KNOWN.len())).max(1);
    let mut picked: Vec<PathBuf> = v.iter().step_by(step).cloned().collect();
    // The spread holds few axis breaks and factor objects: add files documented to have them.
    if let Some(dir) = v.first().and_then(|p| p.parent()) {
        for name in KNOWN {
            if let Ok(rd) = std::fs::read_dir(dir) {
                picked.extend(
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == *name)),
                );
            }
        }
    }
    picked.dedup();
    Some(picked)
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

fn axis(g: &Graph, l: usize, a: GraphAxis) -> &Axis {
    match a {
        GraphAxis::X => &g.layers[l].x,
        GraphAxis::Y => &g.layers[l].y,
    }
}

const AXES: [GraphAxis; 2] = [GraphAxis::X, GraphAxis::Y];

/// What one edit should read back as: the layer, the axis and a check of the read axis.
type Want = (usize, GraphAxis, Box<dyn Fn(&Axis) -> bool>);

type Battery = fn(&mut ProjectEdit, &Graph, &mut Vec<(Want, exodus_opj::Result<()>)>);

/// Runs `edit` on every axis of every layer; `holds` is what the read back axis must satisfy.
fn each(
    e: &mut ProjectEdit,
    g: &Graph,
    out: &mut Vec<(Want, exodus_opj::Result<()>)>,
    mut edit: impl FnMut(&mut ProjectEdit, usize, GraphAxis, &Axis) -> exodus_opj::Result<()>,
    holds: impl Fn(&Axis, &Axis) -> bool + Copy + 'static,
) {
    for (l, layer) in g.layers.iter().enumerate() {
        for a in AXES {
            let before = if a == GraphAxis::X {
                layer.x.clone()
            } else {
                layer.y.clone()
            };
            let r = edit(e, l, a, &before);
            out.push(((l, a, Box::new(move |read: &Axis| holds(read, &before))), r));
        }
    }
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn battery() -> Vec<(&'static str, Battery)> {
    vec![
        ("tick label size", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_label_size(g.id, l, a, 14.0),
                // Stored as a whole number of points before the layer's element factor.
                |r, _| r.label_size > 0.0 && (r.label_size - 14.0).abs() <= 7.0,
            )
        }),
        ("title size", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_title_size(g.id, l, a, 13.0),
                |r, _| r.title_size > 0.0 && (r.title_size - 13.0).abs() <= 7.0,
            )
        }),
        ("number notation", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_notation(g.id, l, a, Notation::Engineering),
                |r, _| r.format.notation == Notation::Engineering,
            )
        }),
        ("decimal places", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_decimals(g.id, l, a, Some(3)),
                |r, _| r.format.decimals == Some(3),
            )
        }),
        ("decimal places automatic", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_decimals(g.id, l, a, None),
                |r, _| r.format.decimals.is_none(),
            )
        }),
        ("divide by factor", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_factor(g.id, l, a, Some(1e-3)),
                |r, _| r.factor == Some(1e-3),
            )
        }),
        ("no factor", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_factor(g.id, l, a, None),
                |r, _| r.factor.is_none(),
            )
        }),
        ("tick directions", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, before| {
                    let line = AxisLine {
                        shown: before.line.shown,
                        major: exodus_model::TickDir::In,
                        minor: exodus_model::TickDir::Both,
                    };
                    e.set_axis_line(g.id, l, a, false, line)
                },
                |r, before| {
                    r.line
                        == AxisLine {
                            shown: before.line.shown,
                            major: exodus_model::TickDir::In,
                            minor: exodus_model::TickDir::Both,
                        }
                },
            )
        }),
        ("opposite axis shown", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, before| {
                    let line = AxisLine {
                        shown: !before.opposite.shown,
                        major: exodus_model::TickDir::Both,
                        minor: exodus_model::TickDir::In,
                    };
                    e.set_axis_line(g.id, l, a, true, line)
                },
                |r, before| {
                    r.opposite
                        == AxisLine {
                            shown: !before.opposite.shown,
                            major: exodus_model::TickDir::Both,
                            minor: exodus_model::TickDir::In,
                        }
                },
            )
        }),
        ("tick length", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_tick_length(g.id, l, a, 12.0),
                |r, _| r.tick_length > 0.0 && close(r.tick_length, 12.0, 8.0),
            )
        }),
        ("line width", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_line_width(g.id, l, a, 3.0),
                |r, _| r.line_width > 0.0 && close(r.line_width, 3.0, 1.0),
            )
        }),
        ("line colour", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_line_color(g.id, l, a, Rgba(255, 0, 0, 255)),
                |r, _| r.color == Rgba(255, 0, 0, 255),
            )
        }),
        ("number colour", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_label_color(g.id, l, a, Rgba(0, 0, 255, 255)),
                |r, _| r.label_color == Rgba(0, 0, 255, 255),
            )
        }),
        ("title colour", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_title_color(g.id, l, a, Rgba(0, 128, 0, 255)),
                |r, _| r.title_color == Rgba(0, 128, 0, 255),
            )
        }),
        ("major grid", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.set_axis_grid(g.id, l, a, true, grid()),
                |r, _| {
                    r.grid_major.shown
                        && r.grid_major.color == indexed_color(3).unwrap_or_default()
                        && r.grid_major.style == 1
                        && close(r.grid_major.width, 0.75, 0.4)
                },
            )
        }),
        ("minor grid off", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, before| {
                    e.set_axis_grid(
                        g.id,
                        l,
                        a,
                        false,
                        GridLine {
                            shown: false,
                            ..before.grid_minor
                        },
                    )
                },
                |r, _| !r.grid_minor.shown,
            )
        }),
        ("reverse", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, before| e.set_axis_range(g.id, l, a, before.to, before.from),
                |r, before| r.from == before.to && r.to == before.from,
            )
        }),
        ("break added", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, before| {
                    let (lo, hi) = (before.from.min(before.to), before.from.max(before.to));
                    let r = hi - lo;
                    e.add_axis_break(g.id, l, a, lo + r * 0.4, lo + r * 0.6)
                },
                |r, before| {
                    let (lo, hi) = (before.from.min(before.to), before.from.max(before.to));
                    let rg = hi - lo;
                    r.breaks.len() == before.breaks.len() + 1
                        && r.breaks
                            .iter()
                            .any(|b| b.from == lo + rg * 0.4 && b.to == lo + rg * 0.6)
                },
            )
        }),
        ("break removed", |e, g, out| {
            each(
                e,
                g,
                out,
                |e, l, a, _| e.remove_axis_break(g.id, l, a, 0),
                |r, before| r.breaks.len() + 1 == before.breaks.len(),
            )
        }),
    ]
}

fn grid() -> GridLine {
    GridLine {
        shown: true,
        color: indexed_color(3).unwrap_or(Rgba(0, 0, 255, 255)),
        style: 1,
        width: 0.75,
    }
}

/// Whether a window's records are the original apart from the axis records, the break lists and
/// block 1 of annotations. `Ok` counts the records that changed.
fn only_axis_records(x: &WindowRec, y: &WindowRec) -> Result<usize, String> {
    let mut changed = 0;
    if x.header != y.header || x.layers.len() != y.layers.len() {
        return Err("a window record changed".into());
    }
    for (a, b) in x.layers.iter().zip(&y.layers) {
        // The reverse axis edit is the range setter's, which writes the layer header.
        if a.curves != b.curves {
            return Err("a curve changed".into());
        }
        changed += usize::from(a.header != b.header);
        if a.annotations.len() != b.annotations.len() {
            return Err("the annotations changed".into());
        }
        for (p, q) in a.annotations.iter().zip(&b.annotations) {
            // A title's colour is in its header; nothing else there may change.
            let apart = |h: &[u8]| {
                let mut h = h.to_vec();
                if let Some(c) = h.get_mut(0x33..0x37) {
                    c.fill(0);
                }
                h
            };
            if apart(&p.header.payload) != apart(&q.header.payload)
                || p.block2 != q.block2
                || p.block3 != q.block3
            {
                return Err("an annotation other than its block 1 changed".into());
            }
            changed += usize::from(p.header != q.header);
            changed += usize::from(p.block1 != q.block1);
        }
        for k in 0..3 {
            if a.axis_params[k].len() != b.axis_params[k].len() {
                return Err("an axis list changed its length".into());
            }
            changed += a.axis_params[k]
                .iter()
                .zip(&b.axis_params[k])
                .filter(|(p, q)| p != q)
                .count();
        }
        changed += usize::from(a.axis_breaks != b.axis_breaks);
    }
    Ok(changed)
}

fn only_axis_changes(a: &RecordFile, b: &RecordFile, edited: &[usize]) -> Result<usize, String> {
    if a.global != b.global
        || a.datasets != b.datasets
        || a.parameters != b.parameters
        || a.notes != b.notes
        || a.tree != b.tree
        || a.windows.len() != b.windows.len()
    {
        return Err("a record outside the windows changed".into());
    }
    let mut n = 0;
    for (wi, (x, y)) in a.windows.iter().zip(&b.windows).enumerate() {
        if edited.contains(&wi) {
            n += only_axis_records(x, y).map_err(|m| format!("window {wi}: {m}"))?;
        } else if x != y {
            return Err(format!("window {wi}, which no edit touched, changed"));
        }
    }
    Ok(n)
}

fn reason(m: &str) -> String {
    let m = m.split_once("edit refused: ").map_or(m, |x| x.1);
    let cut = m
        .find([' ', ';'])
        .and_then(|_| m.find(|c: char| c.is_ascii_digit() || c == '(' || c == ';'))
        .unwrap_or(m.len())
        .min(110);
    m[..cut].trim().to_string()
}

#[test]
fn corpus_axis_edits_read_back_as_edited() {
    let Some(files) = corpus_files() else { return };
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut why: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    let (mut n_graphs, mut n_files, mut changed) = (0, 0, 0);
    for p in &files {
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
        n_files += 1;
        n_graphs += gs.len();
        let before = read_records(&b).unwrap();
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
            let Ok(back) = read_project(&out).map(|d| d.project) else {
                wrong.push(format!("{}: {name}: does not read back", p.display()));
                continue;
            };
            let mut ids: Vec<WindowId> = tried.iter().map(|t| t.0).collect();
            ids.dedup();
            let edited_wi: Vec<usize> = ids.iter().map(|id| id.0 as usize - 1).collect();
            match read_records(&out)
                .map_err(|e| e.to_string())
                .and_then(|after| only_axis_changes(&before, &after, &edited_wi))
            {
                Ok(n) => changed += n,
                Err(m) => wrong.push(format!("{}: {name}: {m}", p.display())),
            }
            for id in &ids {
                if graph_of(e.project(), *id).map(comparable)
                    != graph_of(&back, *id).map(comparable)
                {
                    wrong.push(format!(
                        "{}: {name}: graph {id:?} reads back otherwise than the edit made it",
                        p.display()
                    ));
                }
            }
            for (id, (l, a, holds)) in &tried {
                let ok = graph_of(&back, *id).is_some_and(|g| holds(axis(g, *l, *a)));
                let key = if ok {
                    "written and read back"
                } else {
                    wrong.push(format!(
                        "{}: {name}: {id:?} layer {l} {a:?} not held",
                        p.display()
                    ));
                    "WRONG"
                };
                *counts.entry(format!("{name}: {key}")).or_default() += 1;
            }
        }
    }
    eprintln!("{n_files} files, {n_graphs} graphs; {changed} axis records rewritten");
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
    assert!(wrong.is_empty(), "{} edits read back wrong", wrong.len());
    let written: usize = counts
        .iter()
        .filter(|(k, _)| k.ends_with("written and read back"))
        .map(|(_, v)| v)
        .sum();
    assert!(written > 0, "no axis edit was written over the sample");
}
