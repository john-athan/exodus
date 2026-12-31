//! Finishing a figure, written into the file and read back (`graph_edit/figure.rs`,
//! `graph_edit/layerframe.rs`): text colour, box and angle, drawn objects changed, added and
//! deleted, a layer moved and the page resized.
//!
//! Over a bounded sample of the corpus each case runs on a fresh session on the first graph that
//! has what it needs. A written file is read back by a fresh reader. Counts: written and read
//! back, refused with a reason, wrong (must be 0). Skips when the corpus is absent. Run under
//! `tools/re/memcap.sh 8000`.

use exodus_model::{
    Anchor, ArrowHead, Folder, Graph, Rect, Rgba, Shape, ShapeKind, TextFrame, Window, WindowId,
};
use exodus_opj::{GraphAxis, ProjectEdit, read_project};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Files of the sample.
const FILES: usize = 90;
/// Files larger than this are left out of the sample.
const MAX_BYTES: u64 = 8_000_000;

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
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.len() <= MAX_BYTES))
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        })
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

const RED: Rgba = Rgba(200, 30, 30, 255);

/// What a case does to the first graph and layer it applies to. `None`: not this layer. The
/// `Ok` check looks at the graph the written file reads back as.
type Check = Box<dyn Fn(&Graph) -> bool>;
type Edit = fn(&mut ProjectEdit, &Graph, usize) -> Option<exodus_opj::Result<Check>>;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
    Shape {
        kind: ShapeKind::Line,
        anchor: Anchor::Frame,
        from: a,
        to: b,
        color: Some(RED),
        width: 2.0,
        ..Shape::default()
    }
}

fn first_shape(g: &Graph, l: usize, line: bool) -> Option<(usize, Shape)> {
    g.layers[l]
        .shapes
        .iter()
        .enumerate()
        .find(|(_, s)| {
            if line {
                s.kind == ShapeKind::Line
            } else {
                matches!(s.kind, ShapeKind::Rectangle | ShapeKind::Ellipse)
            }
        })
        .map(|(i, s)| (i, s.clone()))
}

fn set_shape(
    pe: &mut ProjectEdit,
    g: &Graph,
    l: usize,
    i: usize,
    new: Shape,
    ok: fn(&Shape, &Shape) -> bool,
) -> exodus_opj::Result<Check> {
    pe.set_shape(g.id, l, i, &new)?;
    Ok(Box::new(move |g| {
        g.layers[l].shapes.get(i).is_some_and(|s| ok(s, &new))
    }))
}

fn add(pe: &mut ProjectEdit, g: &Graph, l: usize, s: Shape) -> exodus_opj::Result<Check> {
    let i = pe.add_shape(g.id, l, &s)?;
    let n = g.layers[l].shapes.len() + 1;
    Ok(Box::new(move |g| {
        let got = &g.layers[l].shapes;
        got.len() == n
            && got.get(i).is_some_and(|x| {
                x.kind == s.kind
                    && x.anchor == s.anchor
                    && close(x.from.0, s.from.0)
                    && close(x.to.1, s.to.1)
                    && x.color == s.color
                    && close(x.width, s.width)
                    && x.fill == s.fill
                    && std::mem::discriminant(&x.end) == std::mem::discriminant(&s.end)
            })
    }))
}

fn cases() -> Vec<(&'static str, Edit)> {
    vec![
        ("text colour", |pe, g, l| {
            (!g.layers[l].texts.is_empty()).then(|| {
                pe.set_text_color(g.id, l, Some(0), RED)?;
                Ok(Box::new(move |g: &Graph| g.layers[l].texts[0].color == RED) as Check)
            })
        }),
        ("legend colour", |pe, g, l| {
            g.layers[l].legend.is_some().then(|| {
                pe.set_text_color(g.id, l, None, RED)?;
                Ok(Box::new(move |g: &Graph| {
                    g.layers[l].legend.as_ref().is_some_and(|t| t.color == RED)
                }) as Check)
            })
        }),
        ("text box", |pe, g, l| {
            (!g.layers[l].texts.is_empty()).then(|| {
                let f = TextFrame {
                    border: Some(RED),
                    width: 1.0,
                    fill: Some(Rgba(255, 255, 255, 255)),
                };
                pe.set_text_box(g.id, l, Some(0), f)?;
                Ok(Box::new(move |g: &Graph| g.layers[l].texts[0].frame == Some(f)) as Check)
            })
        }),
        ("text angle", |pe, g, l| {
            (!g.layers[l].texts.is_empty()).then(|| {
                let t = g.layers[l].texts[0].clone();
                let to = if t.rotation == 90.0 { 0.0 } else { 90.0 };
                pe.set_text_place(g.id, l, Some(0), t.x, t.y, to)?;
                Ok(Box::new(move |g: &Graph| {
                    let n = &g.layers[l].texts[0];
                    n.rotation == to && close(n.x, t.x) && close(n.y, t.y)
                }) as Check)
            })
        }),
        ("line style", |pe, g, l| {
            let (i, mut s) = first_shape(g, l, true)?;
            s.color = Some(RED);
            s.width = 3.0;
            s.dash = vec![4.0 * 3.0, 2.0 * 3.0];
            s.end = ArrowHead::Filled {
                width: 8.0,
                length: 12.0,
            };
            Some(set_shape(pe, g, l, i, s, |a, b| {
                a.color == b.color
                    && close(a.width, b.width)
                    && !a.dash.is_empty()
                    && a.end == b.end
            }))
        }),
        ("line moved", |pe, g, l| {
            let (i, mut s) = first_shape(g, l, true)?;
            let (dx, dy) = match s.anchor {
                Anchor::Data => (
                    (g.layers[l].x.to - g.layers[l].x.from) * 0.05,
                    (g.layers[l].y.to - g.layers[l].y.from) * 0.05,
                ),
                _ => (0.05, 0.05),
            };
            s.from = (s.from.0 + dx, s.from.1 + dy);
            s.to = (s.to.0 + dx, s.to.1 + dy);
            Some(set_shape(pe, g, l, i, s, |a, b| {
                a.from == b.from && a.to == b.to
            }))
        }),
        ("box style", |pe, g, l| {
            let (i, mut s) = first_shape(g, l, false)?;
            s.color = Some(RED);
            s.fill = Some(Rgba(1, 2, 250, 255));
            s.width = 2.0;
            Some(set_shape(pe, g, l, i, s, |a, b| {
                // Only the colour is asked for here; transparency has its own cases.
                let rgb = |c: Option<Rgba>| c.map(|c| (c.0, c.1, c.2));
                a.color == b.color && rgb(a.fill) == rgb(b.fill) && close(a.width, b.width)
            }))
        }),
        ("line see-through", |pe, g, l| {
            let (i, mut s) = first_shape(g, l, true)?;
            s.color = Some(s.color.unwrap_or(RED).seen_through(40));
            Some(set_shape(pe, g, l, i, s, |a, b| a.color == b.color))
        }),
        ("box see-through", |pe, g, l| {
            let (i, mut s) = first_shape(g, l, false)?;
            s.fill = Some(s.fill.unwrap_or(RED).seen_through(65));
            Some(set_shape(pe, g, l, i, s, |a, b| a.fill == b.fill))
        }),
        ("see-through box added", |pe, g, l| {
            let mut s = line((0.2, 0.2), (0.5, 0.5));
            s.kind = ShapeKind::Rectangle;
            s.fill = Some(Rgba(240, 240, 0, 255).seen_through(30));
            Some(add(pe, g, l, s))
        }),
        ("see-through text box", |pe, g, l| {
            (!g.layers[l].texts.is_empty()).then(|| {
                let f = TextFrame {
                    border: Some(RED),
                    width: 1.0,
                    fill: Some(Rgba(255, 255, 0, 255).seen_through(80)),
                };
                pe.set_text_box(g.id, l, Some(0), f)?;
                Ok(Box::new(move |g: &Graph| g.layers[l].texts[0].frame == Some(f)) as Check)
            })
        }),
        ("box moved", |pe, g, l| {
            let (i, mut s) = first_shape(g, l, false)?;
            s.from = (s.from.0 + 0.05, s.from.1 + 0.05);
            s.to = (s.to.0 + 0.05, s.to.1 + 0.05);
            Some(set_shape(pe, g, l, i, s, |a, b| {
                close(a.from.0, b.from.0) && close(a.to.1, b.to.1)
            }))
        }),
        ("shape deleted", |pe, g, l| {
            let n = g.layers[l].shapes.len();
            (n > 0).then(|| {
                pe.delete_shape(g.id, l, 0)?;
                Ok(Box::new(move |g: &Graph| g.layers[l].shapes.len() == n - 1) as Check)
            })
        }),
        ("line added", |pe, g, l| {
            Some(add(pe, g, l, line((0.2, 0.3), (0.6, 0.7))))
        }),
        ("line by values added", |pe, g, l| {
            let (x, y) = (&g.layers[l].x, &g.layers[l].y);
            let at = |a: &exodus_model::Axis, k: f64| match a.scale {
                exodus_model::Scale::Linear => a.from + k * (a.to - a.from),
                _ => a.from * (a.to / a.from).powf(k),
            };
            let mut s = line((at(x, 0.2), at(y, 0.3)), (at(x, 0.6), at(y, 0.3)));
            s.anchor = exodus_model::Anchor::Data;
            Some(add(pe, g, l, s))
        }),
        ("arrow added", |pe, g, l| {
            let mut s = line((0.7, 0.2), (0.3, 0.5));
            s.end = ArrowHead::Filled {
                width: 8.0,
                length: 10.0,
            };
            Some(add(pe, g, l, s))
        }),
        ("rectangle added", |pe, g, l| {
            let mut s = line((0.2, 0.2), (0.5, 0.5));
            s.kind = ShapeKind::Rectangle;
            s.fill = Some(Rgba(240, 240, 0, 255));
            Some(add(pe, g, l, s))
        }),
        ("ellipse added", |pe, g, l| {
            let mut s = line((0.4, 0.4), (0.8, 0.6));
            s.kind = ShapeKind::Ellipse;
            Some(add(pe, g, l, s))
        }),
        ("layer frame", |pe, g, l| {
            let f = g.layers[l].frame;
            let want = Rect {
                x: f.x + 10.0,
                y: f.y + 6.0,
                width: f.width * 0.8,
                height: f.height * 0.9,
            };
            Some(pe.set_layer_frame(g.id, l, want).map(|()| {
                Box::new(move |g: &Graph| {
                    let got = g.layers[l].frame;
                    (got.x - want.x).abs() < 0.5
                        && (got.width - want.width).abs() < 0.5
                        && (got.height - want.height).abs() < 0.5
                }) as Check
            }))
        }),
        ("tick label angle", |pe, g, l| {
            Some(
                pe.set_axis_label_rotation(g.id, l, GraphAxis::X, 45.0)
                    .map(|()| {
                        Box::new(move |g: &Graph| g.layers[l].x.label_rotation == 45.0) as Check
                    }),
            )
        }),
        ("fill colour", |pe, g, l| {
            let k = g.layers[l]
                .plots
                .iter()
                .position(|p| exodus_opj::has_fill_field(p.kind))?;
            let c = exodus_model::Rgba(12, 200, 34, 255);
            Some(pe.set_plot_fill(g.id, l, k, c).map(|()| {
                Box::new(move |g: &Graph| g.layers[l].plots[k].style.fill == Some(c)) as Check
            }))
        }),
        ("symbol edge", |pe, g, l| {
            let k = g.layers[l]
                .plots
                .iter()
                .position(|p| p.style.symbol_hollow && p.style.symbol_size > 0.0)?;
            let size = g.layers[l].plots[k].style.symbol_size;
            Some(pe.set_plot_symbol_edge(g.id, l, k, 1.0).map(|()| {
                Box::new(move |g: &Graph| {
                    // Whole percents of half the symbol size.
                    g.layers[l].plots[k]
                        .style
                        .symbol_edge
                        .is_some_and(|e| (e - 1.0f64.min(size / 2.0)).abs() <= size / 100.0 + 1e-6)
                }) as Check
            }))
        }),
        ("error bar style", |pe, g, l| {
            let k = g.layers[l]
                .plots
                .iter()
                .position(|p| p.style.error_bar.is_some())?;
            let to = exodus_model::ErrorBar {
                band: None,
                width: 1.5,
                cap: 6.0,
                color: Some(exodus_model::Rgba(200, 30, 30, 255)),
            };
            Some(pe.set_plot_error_bars(g.id, l, k, to).map(|()| {
                Box::new(move |g: &Graph| {
                    g.layers[l].plots[k].style.error_bar.is_some_and(|e| {
                        (e.width - 1.5).abs() < 0.05
                            && (e.cap - 6.0).abs() < 0.05
                            && e.color == to.color
                    })
                }) as Check
            }))
        }),
        ("plot moved", |pe, g, l| {
            if g.layers[l].plots.len() < 2 {
                return None;
            }
            let ys: Vec<_> = g.layers[l].plots.iter().map(|p| p.y.clone()).collect();
            Some(pe.move_plot(g.id, l, 0, 1).map(|()| {
                Box::new(move |g: &Graph| {
                    g.layers[l].plots[0].y == ys[1] && g.layers[l].plots[1].y == ys[0]
                }) as Check
            }))
        }),
        ("plot data", |pe, g, l| {
            // The first plot takes the last plot's columns.
            let a = g.layers[l].plots.first()?.clone();
            let b = g.layers[l].plots.last()?.clone();
            if a.y == b.y || a.y_error.is_some() != b.y_error.is_some() {
                return None;
            }
            let r = pe.set_plot_data(g.id, l, 0, b.x.as_ref(), &b.y, b.y_error.as_ref());
            Some(r.map(|()| {
                Box::new(move |g: &Graph| {
                    let p = &g.layers[l].plots[0];
                    p.x == b.x && p.y == b.y && p.y_error == b.y_error
                }) as Check
            }))
        }),
        ("page size", |pe, g, _| {
            let (w, h) = (85.0 / 25.4 * 72.0, 70.0 / 25.4 * 72.0);
            Some(pe.set_page_size(g.id, w, h).map(|()| {
                Box::new(move |g: &Graph| (g.width - w).abs() < 0.5 && (g.height - h).abs() < 0.5)
                    as Check
            }))
        }),
    ]
}

#[derive(Default)]
struct Tally {
    ok: usize,
    refused: BTreeMap<String, usize>,
    wrong: Vec<String>,
}

fn graph_of(bytes: &[u8], id: WindowId) -> Result<Graph, String> {
    let read = read_project(bytes).map_err(|e| e.to_string())?;
    match read.project.root.window(id) {
        Some(Window::Graph(g)) => Ok(g.clone()),
        _ => Err("the graph is gone".into()),
    }
}

#[test]
fn figure_edits_are_written_and_read_back() {
    let Some(files) = corpus_files() else { return };
    let only = std::env::var("FIGURE_CASE").ok();
    let mut tally: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut used = 0;
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(base) = ProjectEdit::open(bytes) else {
            continue;
        };
        used += 1;
        let mut all = Vec::new();
        graphs(&base.project().root, &mut all);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        drop(base);
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        for (case, edit) in cases() {
            if only.as_deref().is_some_and(|o| o != case) {
                continue;
            }
            let mut pe = None;
            let mut done = None;
            'find: for g in &all {
                for l in 0..g.layers.len() {
                    if pe.is_none() {
                        pe = ProjectEdit::open(bytes.clone()).ok();
                    }
                    let Some(p) = pe.as_mut() else { break 'find };
                    if let Some(r) = edit(p, g, l) {
                        done = Some((g.id, g.name.clone(), r));
                        break 'find;
                    }
                }
            }
            let (Some((id, graph, r)), Some(p)) = (done, pe) else {
                continue;
            };
            let t = tally.entry(case).or_default();
            let written = r.and_then(|check| p.to_bytes().map(|b| (check, b)));
            match written {
                Err(e) => {
                    let why = e.to_string();
                    *t.refused
                        .entry(why.chars().take(150).collect())
                        .or_default() += 1;
                }
                Ok((check, out)) => match graph_of(&out, id) {
                    Ok(g) if check(&g) => t.ok += 1,
                    Ok(_) => t.wrong.push(format!("{name} {graph}: not as meant")),
                    Err(e) => t.wrong.push(format!("{name} {graph}: {e}")),
                },
            }
        }
    }
    eprintln!("{used} files");
    let mut wrong = 0;
    for (case, t) in &tally {
        let refused: usize = t.refused.values().sum();
        eprintln!(
            "{case}: {} written, {refused} refused, {} wrong",
            t.ok,
            t.wrong.len()
        );
        for (why, n) in &t.refused {
            eprintln!("    {n} x {why}");
        }
        for w in t.wrong.iter().take(5) {
            eprintln!("    WRONG {w}");
        }
        wrong += t.wrong.len();
    }
    assert_eq!(wrong, 0, "wrong edits");
}
