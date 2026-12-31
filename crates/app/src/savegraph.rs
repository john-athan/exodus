//! Graphs made here on their way into the file (`docs/saving.md`, "New graphs").
//!
//! The window numbers a window it makes one past the largest id it has; the file numbers its
//! windows by their place, then its notes, then the books of datasets with no window. After a
//! graph or a workbook is written the two differ, so everything that compares the window with
//! the file first renames the window's ids into the file's ([`align`]).

use crate::save::{Refused, SheetKey, Step};
use exodus_model::{Folder, Graph, Notation, Project, Scale, Window, WindowId};
use std::collections::{BTreeMap, BTreeSet};

fn walk<'a>(f: &'a Folder, path: &mut Vec<String>, out: &mut Vec<(&'a Window, Vec<String>)>) {
    for w in &f.windows {
        out.push((w, path.clone()));
    }
    for s in &f.folders {
        path.push(s.name.clone());
        walk(s, path, out);
        path.pop();
    }
}

fn windows(p: &Project) -> Vec<(&Window, Vec<String>)> {
    let mut out = Vec::new();
    walk(&p.root, &mut Vec::new(), &mut out);
    out
}

fn same_window(a: &Window, b: &Window) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b) && a.name() == b.name()
}

/// The id each window of `from` has in `into`, for those that differ: the window of the same
/// id, kind and name, else the next one of its kind and name not yet taken. A window `into`
/// lacks keeps its id, or gets one neither uses when `into` gave it to another window.
fn id_map(from: &Project, into: &Project) -> BTreeMap<WindowId, WindowId> {
    let (a, b) = (windows(from), windows(into));
    let by_id: BTreeMap<WindowId, &Window> = b.iter().map(|(w, _)| (w.id(), *w)).collect();
    let mut taken = BTreeSet::new();
    let mut map = BTreeMap::new();
    let mut rest = Vec::new();
    for (w, _) in &a {
        match by_id.get(&w.id()) {
            Some(x) if !w.id().is_none() && same_window(w, x) => {
                taken.insert(w.id());
            }
            _ => rest.push(*w),
        }
    }
    let mut free = from.root.max_window_id().0.max(into.root.max_window_id().0);
    for w in rest {
        if w.id().is_none() {
            continue;
        }
        let found = b
            .iter()
            .find(|(x, _)| same_window(w, x) && !taken.contains(&x.id()));
        let to = match found {
            Some((x, _)) => x.id(),
            None if by_id.contains_key(&w.id()) => {
                free += 1;
                WindowId(free)
            }
            None => continue,
        };
        taken.insert(to);
        map.insert(w.id(), to);
    }
    map
}

/// The ids for windows of `from` that have none yet, by their names.
fn unnamed(from: &Project, into: &Project) -> BTreeMap<String, WindowId> {
    let into = windows(into);
    windows(from)
        .iter()
        .filter(|(w, _)| w.id().is_none())
        .filter_map(|(w, _)| {
            let (x, _) = into.iter().find(|(x, _)| same_window(w, x))?;
            Some((w.name().to_string(), x.id()))
        })
        .collect()
}

fn renumber(
    f: &mut Folder,
    map: &BTreeMap<WindowId, WindowId>,
    unnamed: &BTreeMap<String, WindowId>,
) {
    for w in &mut f.windows {
        let id = if w.id().is_none() {
            unnamed.get(w.name()).copied()
        } else {
            map.get(&w.id()).copied()
        };
        match w {
            Window::Workbook(b) => b.id = id.unwrap_or(b.id),
            Window::Matrix(m) => m.id = id.unwrap_or(m.id),
            Window::Note(n) => n.id = id.unwrap_or(n.id),
            Window::Graph(g) => {
                g.id = id.unwrap_or(g.id);
                g.refs_mut(&mut |r| {
                    if let Some(&to) = map.get(&r.book_id) {
                        r.book_id = to;
                    }
                });
            }
        }
    }
    for s in &mut f.folders {
        renumber(s, map, unnamed);
    }
}

/// `p` with its window ids renamed into those of `into`; `None` when none differs.
pub fn align(p: &Project, into: &Project) -> Option<Project> {
    let (map, unnamed) = (id_map(p, into), unnamed(p, into));
    (!map.is_empty() || !unnamed.is_empty()).then(|| {
        let mut p = p.clone();
        renumber(&mut p.root, &map, &unnamed);
        p
    })
}

/// The id the window `id` of `now` has in `file`.
pub fn file_id(file: &Project, now: &Project, id: WindowId) -> WindowId {
    id_map(now, file).get(&id).copied().unwrap_or(id)
}

/// The graph as it is handed to the writer: what the file has no "automatic" for is set to
/// what the window draws.
fn prepared(g: &Graph) -> Graph {
    let mut g = g.clone();
    for l in &mut g.layers {
        let (w, h) = (l.frame.width, l.frame.height);
        for (a, len) in [(&mut l.x, w), (&mut l.y, h)] {
            if a.scale != Scale::Linear || a.categories.is_some() {
                continue;
            }
            if a.major_step.is_none() {
                let target = ((len / 60.0).round() as usize).clamp(2, 10);
                let ticks = exodus_plot::ticks(a.scale, a.from, a.to, None, a.minor_count, target);
                if let Ok(t) = ticks
                    && let [ref first, ref second, ..] = t.majors[..]
                {
                    a.major_step = Some((second.value - first.value).abs());
                }
            }
            // Automatic labels turn scientific for very large and very small numbers; the
            // file's decimal labels would not.
            let big = a.from.abs().max(a.to.abs());
            if a.format.notation == Notation::Auto && big != 0.0 && !(1e-3..1e6).contains(&big) {
                a.format.notation = Notation::Scientific;
            }
        }
    }
    g
}

/// A graph made here that the file holds by now, as it can be written again: Undo and Redo bring
/// back what was automatic when it was made, and the file has no automatic.
pub fn settled(g: &Graph) -> Graph {
    let mut g = prepared(g);
    for a in g.layers.iter_mut().flat_map(|l| [&mut l.x, &mut l.y]) {
        if a.format.notation == Notation::Auto {
            a.format.notation = Notation::Decimal;
        }
        if a.line_width == 0.0 {
            // As an automatic axis line is drawn.
            a.line_width = exodus_plot::AXIS_WIDTH;
        }
    }
    g
}

fn is_fit_book(b: &exodus_model::Workbook) -> bool {
    b.sheets
        .iter()
        .flat_map(|s| &s.columns)
        .any(|c| c.comments.starts_with(crate::fitsave::MARK))
}

/// The graphs and then the workbooks of the file that the window no longer has: what Undo
/// took out after a save wrote it.
pub fn gone(base: &Project, now: &Project) -> Vec<WindowId> {
    let here: BTreeSet<WindowId> = windows(now).iter().map(|(w, _)| w.id()).collect();
    let base = windows(base);
    let graphs = base.iter().filter(|(w, _)| matches!(w, Window::Graph(_)));
    // Fit workbooks go after their curves have left the graphs ([`fit_gone`]).
    let books = base.iter().filter(|(w, _)| match w {
        Window::Workbook(b) => !b.name.starts_with("FitBatch") && !is_fit_book(b),
        _ => false,
    });
    // A matrix taken back by Undo, or remapped since: it goes, and is written anew if the
    // window still has it.
    let matrices = base.iter().filter(|(w, _)| match w {
        Window::Matrix(m) => {
            !here.contains(&w.id())
                || windows(now).iter().any(|(x, _)| {
                    matches!(x, Window::Matrix(n) if n.id == m.id) && remapped_to(m, x)
                })
        }
        _ => false,
    });
    let again: BTreeSet<WindowId> = matrices.clone().map(|(w, _)| w.id()).collect();
    graphs
        .chain(books)
        .chain(matrices)
        .map(|(w, _)| w.id())
        .filter(|id| !id.is_none() && (!here.contains(id) || again.contains(id)))
        .collect()
}

/// The workbooks of the file that fits of the window have left: removed with their fit, or
/// taken back by Undo after a save wrote them. By name, which no two windows share.
pub fn fit_gone(base: &Project, now: &Project) -> Vec<WindowId> {
    let here: BTreeSet<&str> = windows(now).iter().map(|(w, _)| w.name()).collect();
    windows(base)
        .iter()
        .filter_map(|(w, _)| match w {
            Window::Workbook(b) if is_fit_book(b) && !here.contains(b.name.as_str()) => Some(b.id),
            _ => None,
        })
        .filter(|id| !id.is_none())
        .collect()
}

/// A step for each graph the file does not hold, and what cannot be written: a graph of the
/// file that the window no longer has.
pub fn steps(base: &Project, now: &Project) -> (Vec<Step>, Vec<(SheetKey, Refused)>) {
    let held: BTreeSet<WindowId> = windows(base)
        .iter()
        .filter(|(w, _)| matches!(w, Window::Graph(_)))
        .map(|(w, _)| w.id())
        .collect();
    let mut out = Vec::new();
    let mut here = BTreeSet::new();
    for (w, folder) in windows(now) {
        let Window::Graph(g) = w else { continue };
        here.insert(g.id);
        // A residual graph is drawn anew from its fit on opening, so it is not written.
        if !held.contains(&g.id) && !crate::fitting::is_residual_graph(g) {
            out.push(Step::NewGraph {
                graph: Box::new(prepared(g)),
                folder,
            });
        }
    }
    let filed: BTreeSet<&str> = windows(base)
        .iter()
        .filter(|(w, _)| matches!(w, Window::Matrix(_)))
        .map(|(w, _)| w.name())
        .collect();
    let mut stale = Vec::new();
    for (w, folder) in windows(now) {
        let Window::Matrix(m) = w else { continue };
        if !filed.contains(m.name.as_str()) {
            out.push(Step::NewMatrix {
                book: Box::new(m.clone()),
                folder,
            });
        } else if remapped(base, m) {
            // Written by an earlier save and undone, but the file would not let it go.
            stale.push((
                (w.id(), m.name.clone(), String::new()),
                Refused {
                    subject: m.name.clone(),
                    change: "pixel size".into(),
                    why: "this file does not let the matrix be written again; redo or undo it"
                        .into(),
                },
            ));
        }
    }
    let mut gone: Vec<(SheetKey, Refused)> = windows(base)
        .into_iter()
        .filter(|(w, _)| matches!(w, Window::Graph(_)) && !here.contains(&w.id()))
        .map(|(w, _)| {
            (
                (w.id(), w.name().to_string(), String::new()),
                Refused {
                    subject: w.name().to_string(),
                    change: "graph removed".into(),
                    why: "this file does not let the graph be deleted; redo brings it back".into(),
                },
            )
        })
        .collect();
    gone.extend(stale);
    (out, gone)
}

fn remapped_to(file: &exodus_model::MatrixBook, now: &Window) -> bool {
    matches!(now, Window::Matrix(n) if file.sheets.iter().zip(&n.sheets).any(|(a, b)| a.x != b.x || a.y != b.y))
}

/// Whether the file's matrix of this name maps its pixels to other positions than `m`: the one
/// change a matrix made here can take after a save wrote it.
fn remapped(file: &Project, m: &exodus_model::MatrixBook) -> bool {
    windows(file).iter().any(|(w, _)| {
        matches!(w, Window::Matrix(f) if f.name == m.name
            && f.sheets.iter().zip(&m.sheets).any(|(a, b)| a.x != b.x || a.y != b.y))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{ColumnRef, Layer, Note, Plot, PlotKind, PlotStyle, Workbook};

    fn book(id: u32, name: &str) -> Window {
        Window::Workbook(Workbook {
            id: WindowId(id),
            name: name.into(),
            ..Default::default()
        })
    }

    fn graph(id: u32, book_id: u32) -> Window {
        Window::Graph(Graph {
            id: WindowId(id),
            name: "Graph1".into(),
            label: String::new(),
            width: 1.0,
            height: 1.0,
            layers: vec![Layer {
                plots: vec![Plot {
                    skipped: Vec::new(),
                    heat: None,
                    name: "B".into(),
                    kind: PlotKind::Line,
                    x: None,
                    y: ColumnRef {
                        book: "Book1".into(),
                        book_id: WindowId(book_id),
                        sheet: "Sheet1".into(),
                        column: "B".into(),
                    },
                    y_error: None,
                    x_error: None,
                    y_offset: 0.0,
                    x_offset: 0.0,
                    y_factor: None,
                    x_sampling: None,
                    style: PlotStyle::default(),
                    rows: None,
                    function: None,
                    cells: None,
                }],
                ..Layer::default()
            }],
            layout: None,
        })
    }

    fn note(id: u32) -> Window {
        Window::Note(Note {
            id: WindowId(id),
            name: "Notes".into(),
            text: String::new(),
        })
    }

    fn project(windows: Vec<Window>) -> Project {
        let mut p = Project::default();
        p.root.windows = windows;
        p
    }

    /// The window made graph 3 after a note 2; the file numbers the graph 2 and the note 3.
    #[test]
    fn ids_follow_the_file_after_a_graph_is_added_before_the_notes() {
        let now = project(vec![book(1, "Book1"), note(2), graph(3, 1)]);
        let file = project(vec![book(1, "Book1"), graph(2, 1), note(3)]);
        let aligned = align(&now, &file).expect("two ids differ");
        let ids: Vec<u32> = aligned.root.windows.iter().map(|w| w.id().0).collect();
        assert_eq!(ids, [1, 3, 2]);
        assert_eq!(file_id(&file, &now, WindowId(3)), WindowId(2));
        assert!(align(&aligned, &file).is_none());
    }

    #[test]
    fn a_graph_the_file_lacks_takes_no_id_of_another_window() {
        let file = project(vec![book(1, "Book1"), note(2)]);
        let now = project(vec![book(1, "Book1"), note(3), graph(2, 1)]);
        let aligned = align(&now, &file).expect("ids differ");
        let ids: Vec<u32> = aligned.root.windows.iter().map(|w| w.id().0).collect();
        assert_eq!(ids[1], 2);
        assert!(ids[2] > 3);
        let (steps, gone) = steps(&file, &aligned);
        assert!(matches!(&steps[..], [Step::NewGraph { graph, .. }] if graph.name == "Graph1"));
        assert!(gone.is_empty());
    }

    #[test]
    fn a_graph_of_the_file_that_is_gone_is_not_written_silently() {
        let file = project(vec![book(1, "Book1"), graph(2, 1)]);
        let now = project(vec![book(1, "Book1")]);
        let (steps, gone) = steps(&file, &now);
        assert!(steps.is_empty());
        assert_eq!(gone.len(), 1);
    }
}
