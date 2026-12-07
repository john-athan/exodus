//! Structural graph edits written into the file (`ProjectEdit`): texts and legends added,
//! moved, resized and deleted, plots deleted, added, hidden and shown, symbols hollowed and
//! lines switched off (`docs/saving.md`, "Structural edits"; `docs/format/graph-objects.md`).
//!
//! Over a bounded sample of the corpus (every n-th file, at most [`FILES`]), the first graphs of
//! each file get each edit on a fresh edit session. A written file is read back by a fresh
//! reader and checked here, independently of the writer's own verification:
//!
//! * the edit reads back as meant (the new text is the last text with its text and place, the
//!   deleted one is gone and the others are unchanged, the plot count and the plots left);
//! * every record outside the edited layer's object lists is the original's, byte for byte;
//! * inside them, the originals that stay are the originals, in order, and a record that was
//!   only changed differs in the bytes the edit sets.
//!
//! Counts: written and read back, refused with a reason (grouped), wrong (must be 0). Corpus
//! tests skip when the corpus is absent; `ORDINATE_REQUIRE_CORPUS=1` makes them fail. Run them
//! under `tools/re/memcap.sh 8000`.

use ordinate_model::{ColumnRef, Folder, Graph, Plot, Project, Rgba, TextLabel, Window, WindowId};
use ordinate_opj::records::{AnnotationRec, Block2, RecordFile};
use ordinate_opj::{ProjectEdit, read_project, read_records};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Files of the sample.
const FILES: usize = 40;
/// Graphs of a file edited.
const GRAPHS: usize = 3;
/// Files larger than this are left out of the sample (the corpus holds a few of 100 MB).
const MAX_BYTES: u64 = 12_000_000;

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
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ok = p
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"));
            if ok && e.metadata().is_ok_and(|m| m.len() <= MAX_BYTES) {
                v.push(p);
            }
        }
    }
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

/// A graph as compared: function points are computed on reading, not stored.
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

fn flat<'r>(list: &'r [AnnotationRec], out: &mut Vec<&'r AnnotationRec>) {
    for a in list {
        out.push(a);
        if let Block2::Group { members, .. } = &a.block2 {
            flat(members, out);
        }
    }
}

fn text_of(a: &AnnotationRec) -> Vec<u8> {
    match &a.block2 {
        Block2::Data(r) => r.payload.clone(),
        Block2::Group { .. } => Vec::new(),
    }
}

/// Window index of a graph by its id (the reader numbers windows from 1 in file order).
fn win(id: WindowId) -> usize {
    id.0 as usize - 1
}

/// What the records of the edited layer must look like after an edit.
#[derive(Clone, Copy, Debug)]
enum Rule {
    /// One annotation added at the end; the others unchanged.
    AnnAdded,
    /// One annotation less; the others unchanged and in order.
    AnnRemoved,
    /// Same annotations; exactly one differs, only within the given header bytes (or block 1).
    AnnChanged,
    /// One curve less.
    CurveRemoved,
    /// Same annotations, same curves, everything equal.
    Same,
}

/// The records outside `(win, layer)`'s object lists are the original's; inside, `rule` holds.
fn check_records(
    old: &RecordFile,
    new: &RecordFile,
    w: usize,
    l: usize,
    rule: Rule,
) -> Result<(), String> {
    if old.datasets != new.datasets {
        return Err("datasets changed".into());
    }
    if old.windows.len() != new.windows.len() {
        return Err("window count changed".into());
    }
    for (i, (a, b)) in old.windows.iter().zip(&new.windows).enumerate() {
        if i != w && a != b {
            return Err(format!("window {i} changed"));
        }
    }
    let (a, b) = (&old.windows[w], &new.windows[w]);
    if a.header != b.header || a.layers.len() != b.layers.len() {
        return Err("the window header or layer count changed".into());
    }
    for (i, (x, y)) in a.layers.iter().zip(&b.layers).enumerate() {
        if i != l && x != y {
            return Err(format!("layer {i} changed"));
        }
    }
    let (x, y) = (&a.layers[l], &b.layers[l]);
    if x.axis_breaks != y.axis_breaks || x.axis_params != y.axis_params {
        return Err("axis records changed".into());
    }
    let (mut xa, mut ya) = (Vec::new(), Vec::new());
    flat(&x.annotations, &mut xa);
    flat(&y.annotations, &mut ya);
    let sub = |small: &[&AnnotationRec], big: &[&AnnotationRec]| {
        let mut it = big.iter();
        small.iter().all(|s| it.any(|b| *b == *s))
    };
    match rule {
        Rule::AnnAdded => {
            if ya.len() != xa.len() + 1 || ya[..xa.len()] != xa[..] || x.curves != y.curves {
                return Err("annotations are not the original ones and one more".into());
            }
        }
        Rule::AnnRemoved => {
            if ya.len() + 1 != xa.len() || !sub(&ya, &xa) || x.curves != y.curves {
                return Err("annotations are not the original ones less one".into());
            }
        }
        Rule::AnnChanged => {
            let diff: Vec<usize> = (0..xa.len()).filter(|&i| xa[i] != ya[i]).collect();
            if ya.len() != xa.len() || diff.len() != 1 || x.curves != y.curves {
                return Err(format!("{} annotations changed, one was meant", diff.len()));
            }
            let (p, q) = (xa[diff[0]], ya[diff[0]]);
            let hd: Vec<usize> = (0..p.header.payload.len())
                .filter(|&i| p.header.payload.get(i) != q.header.payload.get(i))
                .collect();
            let moved = hd
                .iter()
                .all(|&i| (0x03..0x0B).contains(&i) || (0x13..0x23).contains(&i));
            let b1: Vec<usize> = (0..p.block1.payload.len())
                .filter(|&i| p.block1.payload.get(i) != q.block1.payload.get(i))
                .collect();
            if p.header.payload.len() != q.header.payload.len()
                || !moved
                || (b1 != [4] && !b1.is_empty())
                || (!b1.is_empty() && !hd.is_empty())
                || text_of(p) != text_of(q)
            {
                return Err(format!(
                    "the changed bytes are header {hd:x?} block 1 {b1:x?}"
                ));
            }
        }
        Rule::CurveRemoved => {
            if y.curves.len() + 1 != x.curves.len() {
                return Err("curves are not the original ones less one".into());
            }
            let mut it = x.curves.iter();
            if !y.curves.iter().all(|c| it.any(|o| o == c)) {
                return Err("curves left are not the original ones in order".into());
            }
        }
        Rule::Same => {
            if x != y {
                return Err("the layer changed".into());
            }
        }
    }
    Ok(())
}

/// What an edit made: the layer it touched, the rule it falls under, and the writer's answer.
type Made = (usize, Rule, ordinate_opj::Result<()>);

/// One edit and what it must read back as: a checker over the graph before and after.
struct Case {
    name: &'static str,
    /// Makes the edit on `g` (the graph as read); `None` when it does not apply to it.
    run: fn(&mut ProjectEdit, &Graph) -> Option<Made>,
    /// Checks the graph read back against the graph before.
    holds: fn(&Graph, &Graph, usize) -> Result<(), String>,
}

fn first_layer_with(
    g: &Graph,
    f: impl Fn(&ordinate_model::Layer) -> bool,
) -> Option<(usize, &ordinate_model::Layer)> {
    g.layers.iter().enumerate().find(|(_, l)| f(l))
}

fn only_layer_changed(old: &Graph, new: &Graph, l: usize) -> Result<(), String> {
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

const LABEL: &str = "Panel \\g(a) \\b(bold) x\\+(2)";

fn label(x: f64, y: f64, size: f64, text: &str) -> TextLabel {
    TextLabel {
        text: text.into(),
        x,
        y,
        size,
        color: Rgba(10, 20, 200, 255),
        ..TextLabel::default()
    }
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "delete a plot",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |l| l.plots.len() >= 2)?;
                Some((l, Rule::CurveRemoved, e.delete_plot(g.id, l, 0)))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                if b.plots.len() + 1 != a.plots.len() || b.texts.len() != a.texts.len() {
                    return Err("the plot count or the texts changed otherwise".into());
                }
                for (x, y) in a.plots[1..].iter().zip(&b.plots) {
                    if x.y != y.y || x.x != y.x {
                        return Err("the plots left are not the others".into());
                    }
                }
                Ok(())
            },
        },
        Case {
            name: "add a text",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |_| true)?;
                Some((
                    l,
                    Rule::AnnAdded,
                    e.add_text(g.id, l, &label(0.3, 0.2, 12.0, LABEL))
                        .map(|_| ()),
                ))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                if b.texts.len() != a.texts.len() + 1 || b.texts[..a.texts.len()] != a.texts[..] {
                    return Err("the other texts changed".into());
                }
                let t = b.texts.last().expect("a text");
                if t.text != LABEL
                    || (t.x - 0.3).abs() > 0.01
                    || (t.y - 0.2).abs() > 0.01
                    || t.color != Rgba(10, 20, 200, 255)
                    || t.rotation != 0.0
                {
                    return Err(format!("the new text reads back as {t:?}"));
                }
                // Size: stored in whole units of the layer's factor.
                if (t.size - 12.0).abs() > 12.0 * 0.5 + 0.5 {
                    return Err(format!("size {}", t.size));
                }
                if a.legend != b.legend || a.plots != b.plots || a.x != b.x || a.y != b.y {
                    return Err("legend, plots or axes changed".into());
                }
                Ok(())
            },
        },
        Case {
            name: "delete a text",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |l| !l.texts.is_empty())?;
                Some((l, Rule::AnnRemoved, e.delete_text(g.id, l, 0)))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                if b.texts != a.texts[1..] {
                    return Err("the texts left are not the others".into());
                }
                if a.legend != b.legend || a.plots != b.plots {
                    return Err("legend or plots changed".into());
                }
                Ok(())
            },
        },
        Case {
            name: "move a text",
            run: |e, g| {
                let (l, lay) =
                    first_layer_with(g, |l| l.texts.first().is_some_and(|t| t.rotation == 0.0))?;
                let _ = lay;
                Some((
                    l,
                    Rule::AnnChanged,
                    e.set_text_position(g.id, l, 0, 0.55, 0.35),
                ))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                let (p, q) = (&a.texts[0], &b.texts[0]);
                if (q.x - 0.55).abs() > 0.02 || (q.y - 0.35).abs() > 0.02 {
                    return Err(format!("moved to {} {}", q.x, q.y));
                }
                let mut r = q.clone();
                (r.x, r.y) = (p.x, p.y);
                if &r != p || b.texts[1..] != a.texts[1..] || a.legend != b.legend {
                    return Err("something besides the place changed".into());
                }
                Ok(())
            },
        },
        Case {
            name: "resize a text",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |l| !l.texts.is_empty())?;
                Some((l, Rule::AnnChanged, e.set_text_size(g.id, l, 0, 14.0)))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                let (p, q) = (&a.texts[0], &b.texts[0]);
                let mut r = q.clone();
                r.size = p.size;
                if &r != p || b.texts[1..] != a.texts[1..] {
                    return Err("something besides the size changed".into());
                }
                if q.size < 13.0 - 7.0 || q.size > 15.0 + 7.0 {
                    return Err(format!("size {}", q.size));
                }
                Ok(())
            },
        },
        Case {
            name: "move the legend",
            run: |e, g| {
                let (l, _) =
                    first_layer_with(g, |l| l.legend.as_ref().is_some_and(|t| t.rotation == 0.0))?;
                Some((
                    l,
                    Rule::AnnChanged,
                    e.set_legend_position(g.id, l, 0.6, 0.1),
                ))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                let (p, q) = (
                    a.legend.as_ref().expect("legend"),
                    b.legend.as_ref().expect("legend"),
                );
                if (q.x - 0.6).abs() > 0.02 || (q.y - 0.1).abs() > 0.02 {
                    return Err(format!("moved to {} {}", q.x, q.y));
                }
                let mut r = q.clone();
                (r.x, r.y) = (p.x, p.y);
                if &r != p || a.texts != b.texts || a.plots != b.plots {
                    return Err("something besides the place changed".into());
                }
                Ok(())
            },
        },
        Case {
            name: "resize the legend",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |l| l.legend.is_some())?;
                Some((l, Rule::AnnChanged, e.set_legend_size(g.id, l, 14.0)))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                let (p, q) = (
                    a.legend.as_ref().expect("legend"),
                    b.legend.as_ref().expect("legend"),
                );
                let mut r = q.clone();
                r.size = p.size;
                if &r != p || a.texts != b.texts {
                    return Err("something besides the size changed".into());
                }
                Ok(())
            },
        },
        Case {
            name: "delete the legend",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |l| l.legend.is_some())?;
                Some((l, Rule::AnnRemoved, e.delete_legend(g.id, l)))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                if b.legend.is_some() || a.texts != b.texts || a.plots != b.plots {
                    return Err("the legend is still there, or texts or plots changed".into());
                }
                Ok(())
            },
        },
        Case {
            name: "add a legend",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |l| l.legend.is_none() && !l.plots.is_empty())?;
                let n = g.layers[l].plots.len();
                let text = (1..=n)
                    .map(|i| format!("\\l({i}) %({i})"))
                    .collect::<Vec<_>>()
                    .join("\r\n");
                Some((
                    l,
                    Rule::AnnAdded,
                    e.add_legend(g.id, l, &label(0.6, 0.1, 0.0, &text)),
                ))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                let t = b.legend.as_ref().ok_or("no legend")?;
                let n = a.plots.len();
                let text = (1..=n)
                    .map(|i| format!("\\l({i}) %({i})"))
                    .collect::<Vec<_>>()
                    .join("\r\n");
                if t.text != text || a.texts != b.texts || a.plots != b.plots {
                    return Err(format!("the legend reads back as {:?}", t.text));
                }
                Ok(())
            },
        },
        Case {
            name: "edit a text after adding it",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |_| true)?;
                let n = g.layers[l].texts.len();
                let r = e
                    .add_text(g.id, l, &label(0.2, 0.2, 10.0, "first"))
                    .and_then(|_| e.set_text(g.id, l, n, "second \\i(it)"))
                    .and_then(|()| e.set_text_position(g.id, l, n, 0.4, 0.4));
                Some((l, Rule::AnnAdded, r))
            },
            holds: |old, new, l| {
                only_layer_changed(old, new, l)?;
                let (a, b) = (&old.layers[l], &new.layers[l]);
                let t = b.texts.last().ok_or("no text")?;
                if b.texts.len() != a.texts.len() + 1
                    || t.text != "second \\i(it)"
                    || (t.x - 0.4).abs() > 0.02
                {
                    return Err(format!("{t:?}"));
                }
                Ok(())
            },
        },
        Case {
            name: "add a text and delete it again",
            run: |e, g| {
                let (l, _) = first_layer_with(g, |_| true)?;
                let n = g.layers[l].texts.len();
                let r = e
                    .add_text(g.id, l, &label(0.2, 0.2, 10.0, "gone"))
                    .and_then(|_| e.delete_text(g.id, l, n));
                Some((l, Rule::Same, r))
            },
            holds: |old, new, _| {
                if format!("{old:?}") == format!("{new:?}") {
                    Ok(())
                } else {
                    Err("the graph is not as it was".into())
                }
            },
        },
    ]
}

/// What a run over the sample found.
#[derive(Default)]
struct Tally {
    written: usize,
    wrong: Vec<String>,
    refused: BTreeMap<String, usize>,
}

fn run_cases(only: Option<&str>) -> Option<BTreeMap<&'static str, Tally>> {
    let files = corpus_files()?;
    let cases = cases();
    let mut out: BTreeMap<&'static str, Tally> = BTreeMap::new();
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
                if only.is_some_and(|o| o != c.name) {
                    continue;
                }
                let mut e = ProjectEdit::open(bytes.clone()).expect("opens");
                let t = out.entry(c.name).or_default();
                let Some((layer, rule, r)) = (c.run)(&mut e, g) else {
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
                        // The writer's own read back refused it: not written, not wrong.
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
                    // Every other window of the project reads back as it did.
                    let (mut oa, mut ob) = (Vec::new(), Vec::new());
                    graphs(&before.root, &mut oa);
                    graphs(&after.project.root, &mut ob);
                    for (x, y) in oa.iter().zip(&ob) {
                        if x.id != g.id && comparable(x) != comparable(y) {
                            return Err(format!("graph {} changed", x.name));
                        }
                    }
                    (c.holds)(ga, gb, layer)?;
                    let new_rf = read_records(&new_bytes).map_err(|e| format!("records: {e}"))?;
                    check_records(&old_rf, &new_rf, win(g.id), layer, rule)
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
    Some(out)
}

fn report(tally: &BTreeMap<&'static str, Tally>) {
    for (name, t) in tally {
        let refused: usize = t.refused.values().sum();
        eprintln!(
            "{name}: written {} refused {refused} wrong {}",
            t.written,
            t.wrong.len()
        );
        let mut why: Vec<_> = t.refused.iter().collect();
        why.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (w, n) in why.iter().take(4) {
            eprintln!("    {n} x {}", w.chars().take(150).collect::<String>());
        }
        for w in t.wrong.iter().take(5) {
            eprintln!("    WRONG {w}");
        }
    }
}

#[test]
fn texts_and_legends_are_written_and_read_back() {
    let only = std::env::var("ORDINATE_CASE").ok();
    let Some(tally) = run_cases(only.as_deref()) else {
        return;
    };
    report(&tally);
    for (name, t) in &tally {
        assert!(t.wrong.is_empty(), "{name}: {:?}", t.wrong);
    }
    let written: usize = tally.values().map(|t| t.written).sum();
    assert!(
        only.is_some() || written > 100,
        "only {written} edits were written"
    );
}

#[allow(dead_code)]
fn unused(_: &Plot, _: &ColumnRef) {}
