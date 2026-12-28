//! What the window holds that the file's bytes do not: graphs made here, this session's fits
//! and column formulas the file cannot take. A structural step (`treeedit.rs`) applies to the
//! file without them, and they are put back on what is read from the changed file, their
//! references following the new names and window ids.

use crate::fitting::{FitBook, LayerState, State, Target};
use exodus_model::{
    ColumnRef, Folder, Graph, MatrixBook, Project, SetFormula, Window, WindowId, Workbook,
    Worksheet,
};
use exodus_opj::TreeEdit;
use std::collections::{BTreeMap, BTreeSet};

/// A graph the file does not hold, and where it is: folder names from the root and its place.
#[derive(Clone, Debug, PartialEq)]
pub struct MadeGraph {
    pub folder: Vec<String>,
    pub index: usize,
    pub graph: Graph,
}

/// A matrix made here, and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct MadeMatrix {
    pub folder: Vec<String>,
    pub index: usize,
    pub book: MatrixBook,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fits {
    pub book: FitBook,
    /// The fit folder, the last of the root's.
    pub folder: Folder,
    /// The plots and legends of the layers that hold a fit curve.
    pub layers: Vec<LayerState>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub graphs: Vec<MadeGraph>,
    pub matrices: Vec<MadeMatrix>,
    pub fits: Option<Fits>,
    pub formulas: Vec<(ColumnRef, SetFormula)>,
}

fn walk<'a>(
    f: &'a Folder,
    path: &mut Vec<String>,
    out: &mut Vec<(&'a Window, Vec<String>, usize)>,
) {
    for (i, w) in f.windows.iter().enumerate() {
        out.push((w, path.clone(), i));
    }
    for s in &f.folders {
        path.push(s.name.clone());
        walk(s, path, out);
        path.pop();
    }
}

fn windows(p: &Project) -> Vec<(&Window, Vec<String>, usize)> {
    let mut out = Vec::new();
    walk(&p.root, &mut Vec::new(), &mut out);
    out
}

fn folder_named<'a>(f: &'a mut Folder, path: &[String]) -> Option<&'a mut Folder> {
    let Some((first, rest)) = path.split_first() else {
        return Some(f);
    };
    let s = f.folders.iter_mut().find(|s| s.name == *first)?;
    folder_named(s, rest)
}

fn remove_window(f: &mut Folder, id: WindowId) {
    f.windows.retain(|w| w.id() != id);
    for s in &mut f.folders {
        remove_window(s, id);
    }
}

fn set_id(w: &mut Window, id: WindowId) {
    match w {
        Window::Workbook(b) => b.id = id,
        Window::Matrix(m) => m.id = id,
        Window::Graph(g) => g.id = id,
        Window::Note(n) => n.id = id,
    }
}

pub fn books_mut(f: &mut Folder, each: &mut dyn FnMut(&mut Workbook)) {
    for w in &mut f.windows {
        if let Window::Workbook(b) = w {
            each(b);
        }
    }
    for s in &mut f.folders {
        books_mut(s, each);
    }
}

/// The records of `fits` whose workbook the file does not hold yet.
pub fn unsaved_fits(fits: &FitBook, file: &Project) -> Vec<Target> {
    let held = crate::fitting::workbooks(&file.root);
    fits.records
        .iter()
        .filter(|r| !held.iter().any(|b| b.name == r.curve_book))
        .map(|r| r.target.clone())
        .collect()
}

/// `project` without what the file does not hold, and that. `file` is the project the file's
/// bytes read as. With `keep_fits` the fits stay, for Save to write them, and so do the graphs
/// that hold one.
pub fn detach(
    project: &Project,
    fits: &FitBook,
    file: &Project,
    keep_fits: bool,
) -> (Project, Session) {
    let mut clean = project.clone();
    let mut session = Session::default();
    books_mut(&mut clean.root, &mut |b| {
        for s in &mut b.sheets {
            for c in &mut s.columns {
                if c.formula.as_ref().is_some_and(|f| f.unsaved)
                    && let Some(f) = c.formula.take()
                {
                    let r = ColumnRef {
                        book_id: b.id,
                        book: b.name.clone(),
                        sheet: s.name.clone(),
                        column: c.name.clone(),
                    };
                    session.formulas.push((r, *f));
                }
            }
        }
    });
    if !keep_fits && !fits.records.is_empty() {
        let layers: Vec<(WindowId, String, usize)> = fits
            .records
            .iter()
            .map(|r| (r.target.graph_id, r.target.graph.clone(), r.target.layer))
            .collect::<Vec<_>>();
        let state = State::capture(project, fits, &layers);
        let mut left = fits.clone();
        for r in &fits.records {
            crate::fitting::remove(&mut clean, &mut left, &r.target);
        }
        if let Some(i) = left.folder
            && i < clean.root.folders.len()
        {
            clean.root.folders.remove(i);
        }
        if let Some(folder) = state.folder {
            session.fits = Some(Fits {
                book: state.book,
                folder,
                layers: state.layers,
            });
        }
    }
    // A graph is the file's when the file has one of its kind and name.
    let aligned = crate::savegraph::align(&clean, file);
    let in_file: BTreeSet<WindowId> = windows(file)
        .iter()
        .filter(|(w, ..)| matches!(w, Window::Graph(_)))
        .map(|(w, ..)| w.id())
        .collect();
    let seen = aligned.as_ref().unwrap_or(&clean);
    let made: Vec<WindowId> = windows(seen)
        .iter()
        .zip(windows(&clean))
        .filter(|((w, ..), _)| matches!(w, Window::Graph(_)) && !in_file.contains(&w.id()))
        .map(|(_, (w, ..))| w.id())
        // A residual graph is never written; one with a fit is written along with it.
        .filter(|&id| {
            !keep_fits
                || !fits.records.iter().any(|r| r.target.graph_id == id)
                    && !matches!(clean.root.window(id), Some(Window::Graph(g))
                        if crate::fitting::is_residual_graph(g))
        })
        .collect();
    for (w, folder, index) in windows(&clean) {
        if let Window::Graph(g) = w
            && made.contains(&g.id)
        {
            session.graphs.push(MadeGraph {
                folder,
                index,
                graph: g.clone(),
            });
        }
    }
    for id in made {
        remove_window(&mut clean.root, id);
    }
    // A matrix is the file's when the file has one of its name.
    let filed: BTreeSet<&str> = windows(file)
        .iter()
        .filter(|(w, ..)| matches!(w, Window::Matrix(_)))
        .map(|(w, ..)| w.name())
        .collect();
    let mut ids = Vec::new();
    for (w, folder, index) in windows(&clean) {
        if let Window::Matrix(m) = w
            && !filed.contains(m.name.as_str())
        {
            ids.push(m.id);
            session.matrices.push(MadeMatrix {
                folder,
                index,
                book: m.clone(),
            });
        }
    }
    for id in ids {
        remove_window(&mut clean.root, id);
    }
    (clean, session)
}

/// Puts `session` back into what was read from the file.
pub fn attach(project: &mut Project, fits: &mut FitBook, session: &Session) {
    for m in &session.matrices {
        let f = match folder_named(&mut project.root, &m.folder) {
            Some(f) => f,
            None => &mut project.root,
        };
        let at = m.index.min(f.windows.len());
        f.windows.insert(at, Window::Matrix(m.book.clone()));
    }
    for m in &session.graphs {
        let root = &mut project.root;
        let f = match folder_named(root, &m.folder) {
            Some(f) => f,
            None => &mut project.root,
        };
        let at = m.index.min(f.windows.len());
        f.windows.insert(at, Window::Graph(m.graph.clone()));
    }
    if let Some(s) = &session.fits {
        project.root.folders.push(s.folder.clone());
        *fits = s.book.clone();
        fits.folder = Some(project.root.folders.len() - 1);
        State {
            book: fits.clone(),
            folder: Some(s.folder.clone()),
            layers: s.layers.clone(),
            books: Vec::new(),
            kept: Vec::new(),
            dropped: Vec::new(),
        }
        .restore(project, fits);
    }
    for (r, formula) in &session.formulas {
        books_mut(&mut project.root, &mut |b| {
            if b.id != r.book_id {
                return;
            }
            if let Some(c) = b
                .sheets
                .iter_mut()
                .find(|s| s.name == r.sheet)
                .and_then(|s| s.columns.iter_mut().find(|c| c.name == r.column))
            {
                c.formula = Some(Box::new(formula.clone()));
            }
        });
    }
}

impl Session {
    /// Whether nothing is held beside the file.
    pub fn is_empty(&self) -> bool {
        self.graphs.is_empty()
            && self.matrices.is_empty()
            && self.fits.is_none()
            && self.formulas.is_empty()
    }

    pub fn graph(&self, id: WindowId) -> Option<&MadeGraph> {
        self.graphs.iter().find(|m| m.graph.id == id)
    }

    /// Whether `id` is a window a fit of this session made.
    pub fn of_fit(&self, id: WindowId) -> bool {
        self.fits
            .as_ref()
            .is_some_and(|f| f.folder.windows.iter().any(|w| w.id() == id))
    }

    /// The session as it is after `op`, its references following `ids` (old to new, of the
    /// file's windows) and the new names. `before` is the project `op` was chosen in, `after`
    /// the one read from the changed file.
    pub fn after(
        &self,
        op: &TreeEdit,
        ids: &BTreeMap<WindowId, Option<WindowId>>,
        before: &Project,
        after: &Project,
    ) -> (Session, BTreeMap<WindowId, Option<WindowId>>) {
        let mut out = self.clone();
        let mut all = ids.clone();
        // Session windows keep their id where the file has not taken it.
        let mut taken: BTreeSet<WindowId> =
            after.root.all_windows().iter().map(|w| w.id()).collect();
        let own: Vec<WindowId> = self
            .graphs
            .iter()
            .map(|m| m.graph.id)
            .chain(self.matrices.iter().map(|m| m.book.id))
            .chain(
                self.fits
                    .iter()
                    .flat_map(|f| f.folder.windows.iter().map(Window::id)),
            )
            .collect();
        let mut free = own.iter().chain(&taken).map(|i| i.0).max().unwrap_or(0);
        for &id in &own {
            let new = if taken.contains(&id) {
                free += 1;
                WindowId(free)
            } else {
                id
            };
            taken.insert(new);
            all.insert(id, Some(new));
        }
        let to = |id: WindowId| all.get(&id).copied().unwrap_or(Some(id));
        let folders = |path: &[usize]| -> Vec<String> {
            let mut f = &before.root;
            let mut names = Vec::new();
            for &i in path {
                let Some(s) = f.folders.get(i) else { break };
                names.push(s.name.clone());
                f = s;
            }
            names
        };
        let renamed_sheet = match op {
            TreeEdit::SheetName { book, sheet, name } => match before.root.window(*book) {
                Some(Window::Workbook(b)) => b
                    .sheets
                    .get(*sheet)
                    .map(|s: &Worksheet| (*book, s.name.clone(), name.clone())),
                _ => None,
            },
            _ => None,
        };
        // (book, sheet, old, new) of a renamed column.
        let renamed_column = match op {
            TreeEdit::ColumnName {
                book,
                sheet,
                column,
                name,
            } => match before.root.window(*book) {
                Some(Window::Workbook(b)) => b
                    .sheets
                    .get(*sheet)
                    .map(|s: &Worksheet| (*book, s.name.clone(), column.clone(), name.clone())),
                _ => None,
            },
            _ => None,
        };
        let names: BTreeMap<WindowId, String> = after
            .root
            .all_windows()
            .iter()
            .map(|w| (w.id(), w.name().to_string()))
            .collect();
        let graph_names: BTreeMap<WindowId, String> = out
            .graphs
            .iter()
            .map(|m| (m.graph.id, m.graph.name.clone()))
            .collect();
        let follow = |r: &mut ColumnRef| {
            if let Some((book, old, new)) = &renamed_sheet
                && r.book_id == *book
                && r.sheet == *old
            {
                r.sheet.clone_from(new);
            }
            if let Some((book, sheet, old, new)) = &renamed_column
                && r.book_id == *book
                && r.sheet == *sheet
                && r.column == *old
            {
                r.column.clone_from(new);
            }
            if let Some(id) = to(r.book_id) {
                r.book_id = id;
                if let Some(n) = names.get(&id) {
                    r.book.clone_from(n);
                }
            }
        };
        let moved = |folder: &mut Vec<String>| match op {
            TreeEdit::FolderName { path, name } => {
                let old = folders(path);
                if folder.starts_with(&old) && !old.is_empty() {
                    folder[old.len() - 1].clone_from(name);
                }
            }
            TreeEdit::MoveFolder { path, to } => {
                let old = folders(path);
                if folder.starts_with(&old) && !old.is_empty() {
                    let mut new = folders(to);
                    new.push(old[old.len() - 1].clone());
                    new.extend_from_slice(&folder[old.len()..]);
                    *folder = new;
                }
            }
            _ => {}
        };
        for m in &mut out.matrices {
            moved(&mut m.folder);
            if let Some(id) = to(m.book.id) {
                m.book.id = id;
            }
        }
        for m in &mut out.graphs {
            moved(&mut m.folder);
            // A curve is named after its column.
            if let Some((book, sheet, old, new)) = &renamed_column {
                for p in m.graph.layers.iter_mut().flat_map(|l| &mut l.plots) {
                    if p.y.book_id == *book && p.y.sheet == *sheet && p.y.column == *old {
                        let end = format!("_{old}");
                        if let Some(stem) = p.name.strip_suffix(&end) {
                            p.name = format!("{stem}_{new}");
                        }
                    }
                }
            }
            m.graph.refs_mut(&mut |r| follow(r));
            if let Some(id) = to(m.graph.id) {
                m.graph.id = id;
            }
        }
        if let Some(f) = &mut out.fits {
            for w in &mut f.folder.windows {
                if let Window::Graph(g) = w {
                    g.refs_mut(&mut |r| follow(r));
                }
                if let Some(id) = to(w.id()) {
                    set_id(w, id);
                }
            }
            let graph_target = |id: WindowId, name: &mut String| -> WindowId {
                let new = to(id).unwrap_or(id);
                if let Some(n) = names.get(&new).or_else(|| graph_names.get(&id)) {
                    name.clone_from(n);
                }
                new
            };
            for r in &mut f.book.records {
                r.target.graph_id = graph_target(r.target.graph_id, &mut r.target.graph);
                let mut source = ColumnRef {
                    book_id: r.source.book_id,
                    book: r.source.book.clone(),
                    sheet: r.source.sheet.clone(),
                    column: String::new(),
                };
                follow(&mut source);
                r.source.book_id = source.book_id;
                r.source.book = source.book;
                r.source.sheet = source.sheet;
            }
            for l in &mut f.layers {
                l.graph_id = graph_target(l.graph_id, &mut l.graph);
                for p in &mut l.plots {
                    let mut g = Graph {
                        id: WindowId::NONE,
                        name: String::new(),
                        label: String::new(),
                        width: 0.0,
                        height: 0.0,
                        layers: vec![exodus_model::Layer {
                            plots: vec![p.clone()],
                            ..Default::default()
                        }],
                        layout: None,
                    };
                    g.refs_mut(&mut |r| follow(r));
                    *p = g.layers.remove(0).plots.remove(0);
                }
            }
        }
        for (r, _) in &mut out.formulas {
            follow(r);
        }
        (out, all)
    }
}
