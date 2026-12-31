//! The file's part of a structural step (`treeedit.rs`): what takes time in a large file. It
//! owns copies of what it needs, so that it can run beside the window.

use crate::fitting::FitBook;
use crate::session::{self, Session};
use exodus_model::{Project, Window, WindowId};
use exodus_opj::TreeEdit;
use std::collections::BTreeMap;

/// What a step reads of the window.
pub struct Ctx {
    pub name: String,
    /// The file's bytes as the window has them.
    pub base: Vec<u8>,
    pub project: Project,
    pub fits: FitBook,
    pub computed: crate::links::Computed,
    /// The names of the graphs made here.
    pub created: Vec<String>,
    /// The window holds imports no save can take.
    pub import_unsaved: bool,
    /// The columns an import re-reads its file into.
    pub imported: Vec<(WindowId, String, String)>,
}

/// What a step did to the bytes, and the window read from the result.
pub struct Made {
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    pub ids: BTreeMap<WindowId, Option<WindowId>>,
    pub back: BTreeMap<WindowId, Option<WindowId>>,
    pub record: Result<Vec<u8>, String>,
    pub session: [Session; 2],
    pub created: [Vec<String>; 2],
    pub loaded: Loaded,
}

/// Everything the window takes from a file it reads again.
pub struct Loaded {
    pub project: Project,
    pub fits: FitBook,
    pub reader_warnings: Vec<String>,
    pub reader_notes: Vec<String>,
    pub placements: std::collections::HashMap<WindowId, crate::folders::Placement>,
    pub hidden0: Vec<exodus_opj::HiddenPlots>,
    pub file_ranges: std::collections::HashMap<crate::edit::AxisId, (f64, f64)>,
    pub origin: crate::originview::OriginState,
    pub computed: crate::links::Computed,
    pub reports: exodus_opj::report::Reports,
    pub date_cols: std::collections::HashSet<(WindowId, String, String)>,
    /// Taken from the window, not read: what is beside the file is already in it.
    pub whole: bool,
}

#[cfg(test)]
thread_local! {
    /// How often this thread read a window's state from bytes.
    pub static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Loaded {
    /// The four reads of the bytes are independent of each other and each takes about as long
    /// as the others, so they run side by side.
    pub fn read(name: &str, bytes: &[u8]) -> Result<Loaded, String> {
        #[cfg(test)]
        READS.set(READS.get() + 1);
        let (cells, dated, reports, opened) = std::thread::scope(|s| {
            let cells = spawn(s, || {
                exodus_opj::read_project_stored(bytes)
                    .map(|d| exodus_opj::cellformula::formula_cells(&d.project))
                    .unwrap_or_default()
            });
            let dated = spawn(s, || exodus_opj::write::date_columns(bytes));
            let reports = spawn(s, || exodus_opj::report::read_reports(bytes));
            let opened = crate::view::Viewer::load_bytes(name, bytes.to_vec());
            (cells(), dated(), reports(), opened)
        });
        let (v, _) = opened?;
        Ok(Loaded {
            computed: crate::links::Computed::new(cells, &v.project),
            date_cols: crate::dates::columns_of(dated, &v.project),
            reports,
            project: v.project,
            fits: v.fits,
            reader_warnings: v.reader_warnings,
            reader_notes: v.reader_notes,
            placements: v.placements,
            hidden0: v.hidden0,
            file_ranges: v.file_ranges,
            origin: v.origin,
            whole: false,
        })
    }
}

/// `work` on a thread of `s` where there are threads; the closure returned gives its result.
/// A read that panics gives its default, as when a project opens.
pub fn spawn<'s, T: Send + Default + 's>(
    s: &'s std::thread::Scope<'s, '_>,
    work: impl FnOnce() -> T + Send + 's,
) -> impl FnOnce() -> T {
    let (handle, here) = if exodus_model::host::threads() > 1 {
        (Some(s.spawn(work)), None)
    } else {
        (None, Some(work()))
    };
    move || match handle {
        Some(h) => h.join().unwrap_or_default(),
        None => here.unwrap_or_default(),
    }
}

/// Whether a save of `now` would leave the file that reads as `file` as it is.
fn unchanged(file: &Project, now: &Project, computed: &crate::links::Computed) -> bool {
    let read = computed.as_in(now, file);
    let now = read.as_ref().unwrap_or(now);
    let aligned = crate::savegraph::align(now, file);
    let now = aligned.as_ref().unwrap_or(now);
    let plan = crate::save::plan(file, now);
    plan.steps.is_empty()
        && plan.unwritable.is_empty()
        && crate::savegraph::gone(file, now).is_empty()
        && crate::savegraph::fit_gone(file, now).is_empty()
}

fn plain_error(e: &exodus_opj::Error) -> String {
    crate::treeedit::plain_error(e)
}

impl Ctx {
    /// Does `op` on the file's bytes and on what the window holds beside them.
    pub fn prepare(&self, op: TreeEdit) -> Result<Made, String> {
        let base = &self.base;
        // With nothing beside the file the step starts from the file as it is, which is what
        // nearly always holds: try the change while the file is still being read.
        let plain = self.fits.records.is_empty() && self.created.is_empty();
        let read = |b: &[u8]| {
            exodus_opj::read_project(b)
                .map(|d| d.project)
                .map_err(|e| e.to_string())
        };
        // Graphs and formulas the file does not hold stay out of it; fits are written where
        // the file takes them and put aside where it does not. Edits of cells and axes not yet
        // written go in first.
        let asked = op.clone();
        let (on_disk, mut tried) = std::thread::scope(|s| {
            let on_disk = plain.then(|| spawn(s, || Some(read(base))));
            let tried = plain.then(|| exodus_opj::apply_tree_edit(base.clone(), &op));
            (
                on_disk.and_then(|r| r()).unwrap_or_else(|| read(base)),
                tried,
            )
        });
        let on_disk = on_disk?;
        let unsaved = session::unsaved_fits(&self.fits, &on_disk);
        let attempt = |keep_fits: bool| -> Result<_, String> {
            let (clean, session) = session::detach(&self.project, &self.fits, &on_disk, keep_fits);
            // Nothing unsaved (the common case): the file is what the step starts from.
            let built = if unchanged(&on_disk, &clean, &self.computed) {
                crate::save::Built::of(base.clone())
            } else {
                crate::save::build(base.clone(), &clean, &self.computed)
                    .map_err(|e| format!("Exodus cannot write this file: {e}"))?
            };
            let lost = built.kept.iter().any(|k| {
                keep_fits
                    && self
                        .fits
                        .records
                        .iter()
                        .any(|r| r.target.graph == k.subject)
            });
            let whole = built.refused.is_empty() && !lost;
            Ok((clean, session, built, whole))
        };
        let (mut clean, mut session, mut built, mut whole) = attempt(true)?;
        if !whole && !unsaved.is_empty() {
            if unsaved.len() < self.fits.records.len() {
                return Err(
                    "a new fit cannot be written beside the saved ones of this file; \
                            remove it first"
                        .into(),
                );
            }
            (clean, session, built, whole) = attempt(false)?;
        }
        if !whole || self.import_unsaved {
            return Err("the window holds changes the file cannot take; undo them first".into());
        }
        let record = crate::recovery::tree_record(&self.project, &op);
        let before = built.bytes;
        let file = if before == *base {
            on_disk.clone()
        } else {
            read(&before)?
        };
        // A save can leave the window's ids apart from the file's.
        let in_file = |id: WindowId| crate::savegraph::file_id(&file, &clean, id);
        let shown: Vec<(WindowId, WindowId)> = clean
            .root
            .all_windows()
            .iter()
            .map(|w| (w.id(), in_file(w.id())))
            .collect();
        let view_to_before: BTreeMap<WindowId, Option<WindowId>> =
            shown.iter().map(|&(now, old)| (now, Some(old))).collect();
        let noop = TreeEdit::NewBook { folder: Vec::new() };
        let (session_before, before_ids) =
            session.after(&noop, &view_to_before, &self.project, &file);

        let window_folder = self
            .fits
            .folder
            .filter(|&i| i >= on_disk.root.folders.len());
        let (file_op, drop_graphs) = self.check_session(&op, &session, &unsaved, window_folder)?;
        let file_op = file_op.map(|op| self.in_file_terms(op, &in_file));
        let (after, file_ids) = match &file_op {
            Some(op) => {
                // The try counts when the change and its bytes turned out to be these.
                let a = tried
                    .take()
                    .filter(|_| before == *base && *op == asked)
                    .unwrap_or_else(|| exodus_opj::apply_tree_edit(before.clone(), op))
                    .map_err(|e| plain_error(&e))?;
                let after = if self.fits.records.is_empty() {
                    a.bytes
                } else {
                    follow_saved_fits(&file, a.bytes, op, &self.computed)?
                };
                (after, a.ids)
            }
            None => (before.clone(), BTreeMap::new()),
        };
        let loaded = Loaded::read(&self.name, &after)?;
        let ids: BTreeMap<_, _> = shown
            .iter()
            .map(|&(now, old)| (now, *file_ids.get(&old).unwrap_or(&Some(old))))
            .collect();
        let (mut session_after, all) = session.after(&op, &ids, &self.project, &loaded.project);
        let mut created = [self.created.clone(), self.created.clone()];
        session_change(&mut session_after, &mut created[1], &op, &drop_graphs, self)?;
        let back = all
            .iter()
            .filter_map(|(now, new)| {
                let old = before_ids.get(now).copied().flatten().unwrap_or(*now);
                Some(((*new)?, Some(old)))
            })
            .collect();
        Ok(Made {
            before,
            after,
            ids: all,
            back,
            record,
            session: [session_before, session_after],
            created,
            loaded,
        })
    }

    /// What of `op` the file takes (`None`: it is about a window the file does not hold), and
    /// the graphs made here it deletes. Refuses what a fit or a graph made here needs.
    fn check_session(
        &self,
        op: &TreeEdit,
        session: &Session,
        unsaved: &[crate::fitting::Target],
        window_folder: Option<usize>,
    ) -> Result<(Option<TreeEdit>, Vec<WindowId>), String> {
        let name = |id: WindowId| {
            self.project
                .root
                .window(id)
                .map_or_else(String::new, |w| w.name().to_string())
        };
        // A fit not yet in the file would be gone without a trace.
        let lost = |book: WindowId, sheet: Option<&str>| {
            self.fits.records.iter().find(|r| {
                unsaved.contains(&r.target)
                    && (r.target.graph_id == book
                        || (r.source.book_id == book && sheet.is_none_or(|s| r.source.sheet == s)))
            })
        };
        let needs = |book: WindowId, sheet: Option<&str>| match lost(book, sheet) {
            Some(r) => Err(format!(
                "the fit on {} needs {}; save it or remove it first",
                r.target.graph,
                sheet.map_or_else(|| name(book), |s| format!("sheet {s} of {}", name(book)))
            )),
            None => Ok(()),
        };
        let fits_window = |id: WindowId| {
            let own = self.project.root.window(id).is_some_and(|w| {
                self.fits.records.iter().any(|r| match w {
                    Window::Graph(g) => g.name == r.residual_graph,
                    Window::Note(n) => n.name == r.report,
                    _ => false,
                })
            });
            if own || session.of_fit(id) {
                Err(format!(
                    "{} is made by a fit of this session and follows that fit",
                    name(id)
                ))
            } else {
                Ok(())
            }
        };
        // The fit folder is the window's own, after the file's folders.
        let fit_folder = window_folder;
        let path = |p: &[usize]| -> Result<Vec<usize>, String> {
            let mut p = p.to_vec();
            if let (Some(fi), Some(first)) = (fit_folder, p.first_mut()) {
                if *first == fi {
                    return Err("the fit folder holds this session's fits and follows them".into());
                }
                if *first > fi {
                    *first -= 1;
                }
            }
            Ok(p)
        };
        let formula_names = |old: &str| {
            session
                .formulas
                .iter()
                .any(|(_, f)| f.formula.to_lowercase().contains(&old.to_lowercase()))
        };
        let own = |id: WindowId| session.graph(id).is_some();
        let mut op = op.clone();
        match &mut op {
            TreeEdit::LongName { id, .. } => {
                fits_window(*id)?;
                if own(*id) {
                    return Ok((None, Vec::new()));
                }
            }
            TreeEdit::ShortName { id, .. } => {
                fits_window(*id)?;
                if own(*id) {
                    return Ok((None, Vec::new()));
                }
                if formula_names(&name(*id)) {
                    return Err("a column formula of this session names it".into());
                }
            }
            TreeEdit::SheetName { book, sheet, .. } => {
                fits_window(*book)?;
                let old = self.sheet_name_of(*book, *sheet);
                if formula_names(&old) {
                    return Err("a column formula of this session names the sheet".into());
                }
            }
            TreeEdit::ColumnName {
                book,
                sheet,
                column,
                ..
            } => {
                fits_window(*book)?;
                let s = self.sheet_name_of(*book, *sheet);
                needs(*book, Some(&s))?;
                if session.formulas.iter().any(|(r, f)| {
                    r.book_id == *book
                        && r.sheet == s
                        && f.formula
                            .split(|c: char| !c.is_ascii_alphanumeric())
                            .any(|t| t.eq_ignore_ascii_case(column))
                }) || formula_names(&format!("!{column}"))
                {
                    return Err("a column formula of this session names it".into());
                }
                if self
                    .imported
                    .iter()
                    .any(|(id, sheet, c)| id == book && *sheet == s && c == column)
                {
                    return Err(format!(
                        "{column} is re-read from the file it was imported from, by this name"
                    ));
                }
            }
            TreeEdit::MoveWindow { id, to } => {
                fits_window(*id)?;
                *to = path(to)?;
                if own(*id) {
                    return Ok((None, Vec::new()));
                }
            }
            TreeEdit::DeleteWindow { id } => {
                fits_window(*id)?;
                needs(*id, None)?;
                if own(*id) {
                    return Ok((None, vec![*id]));
                }
            }
            TreeEdit::DeleteSheet { book, sheet } => {
                fits_window(*book)?;
                needs(*book, Some(&self.sheet_name_of(*book, *sheet)))?;
            }
            TreeEdit::DeleteWithGraphs { graphs, target } => {
                let (mine, file): (Vec<WindowId>, Vec<WindowId>) =
                    graphs.iter().partition(|&&g| own(g));
                for &g in graphs.iter() {
                    needs(g, None)?;
                }
                let (inner, _) = self.check_session(target, session, unsaved, window_folder)?;
                let Some(inner) = inner else {
                    return Err("not a deletion of the file".into());
                };
                *graphs = file;
                **target = inner;
                return Ok((Some(op), mine));
            }
            TreeEdit::DuplicateBook { id } => {
                fits_window(*id)?;
                if session.formulas.iter().any(|(r, _)| r.book_id == *id) {
                    return Err("a copy would lose a column formula the file cannot take".into());
                }
            }
            TreeEdit::DuplicateSheet { book, sheet } => {
                fits_window(*book)?;
                let s = self.sheet_name_of(*book, *sheet);
                if session
                    .formulas
                    .iter()
                    .any(|(r, _)| r.book_id == *book && r.sheet == s)
                {
                    return Err("a copy would lose a column formula the file cannot take".into());
                }
            }
            TreeEdit::DuplicateGraph { id } => {
                fits_window(*id)?;
                if unsaved.iter().any(|t| t.graph_id == *id) {
                    return Err(format!(
                        "a copy of {} would not hold the fit of this session",
                        name(*id)
                    ));
                }
                if own(*id) {
                    return Ok((None, Vec::new()));
                }
            }
            TreeEdit::NoteText { id, .. } => fits_window(*id)?,
            TreeEdit::FolderName { path: p, .. } => *p = path(p)?,
            TreeEdit::NewFolder { parent, .. } => *parent = path(parent)?,
            TreeEdit::MoveFolder { path: p, to } => {
                *p = path(p)?;
                *to = path(to)?;
            }
            TreeEdit::DeleteFolder { path: p } => {
                let mut f = &self.project.root;
                for &i in p.iter() {
                    f = f
                        .folders
                        .get(i)
                        .ok_or("that folder is not in the project")?;
                }
                if let Some(w) = f.windows.first() {
                    return Err(format!("the folder is not empty: it holds {}", w.name()));
                }
                *p = path(p)?;
            }
            TreeEdit::NewNote { folder, .. } | TreeEdit::NewBook { folder } => {
                *folder = path(folder)?;
            }
        }
        Ok((Some(op), Vec::new()))
    }

    fn sheet_name_of(&self, book: WindowId, sheet: usize) -> String {
        match self.project.root.window(book) {
            Some(Window::Workbook(b)) => b
                .sheets
                .get(sheet)
                .map_or_else(String::new, |s| s.name.clone()),
            _ => String::new(),
        }
    }

    /// `op` with its window ids renamed into the file's.
    fn in_file_terms(&self, mut op: TreeEdit, in_file: &dyn Fn(WindowId) -> WindowId) -> TreeEdit {
        match &mut op {
            TreeEdit::LongName { id, .. }
            | TreeEdit::ShortName { id, .. }
            | TreeEdit::MoveWindow { id, .. }
            | TreeEdit::NoteText { id, .. }
            | TreeEdit::DeleteWindow { id }
            | TreeEdit::DuplicateBook { id }
            | TreeEdit::DuplicateGraph { id } => *id = in_file(*id),
            TreeEdit::ColumnName { book, .. }
            | TreeEdit::SheetName { book, .. }
            | TreeEdit::DeleteSheet { book, .. }
            | TreeEdit::DuplicateSheet { book, .. } => *book = in_file(*book),
            TreeEdit::DeleteWithGraphs { graphs, target } => {
                for g in graphs.iter_mut() {
                    *g = in_file(*g);
                }
                **target = self.in_file_terms((**target).clone(), in_file);
            }
            TreeEdit::FolderName { .. }
            | TreeEdit::NewFolder { .. }
            | TreeEdit::MoveFolder { .. }
            | TreeEdit::DeleteFolder { .. }
            | TreeEdit::NewNote { .. }
            | TreeEdit::NewBook { .. } => {}
        }
        op
    }
}

/// A saved fit names its source and graph in its workbook's comments, and is found by those
/// names when the file is opened: after a rename they are written anew.
fn follow_saved_fits(
    old: &Project,
    after: Vec<u8>,
    op: &TreeEdit,
    computed: &crate::links::Computed,
) -> Result<Vec<u8>, String> {
    let project = |b: &[u8]| {
        exodus_opj::read_project(b)
            .map(|d| d.project)
            .map_err(|e| e.to_string())
    };
    let name = |id: WindowId| old.root.window(id).map(|w| (w.name().to_string(), w));
    // (key of the line, text before the rename, text after)
    let change: Option<(&[&str], String, String)> = match op {
        TreeEdit::ShortName { id, name: new } => match name(*id) {
            Some((n, Window::Workbook(_))) => {
                Some((&["y", "x"], format!("[{n}]"), format!("[{new}]")))
            }
            Some((n, Window::Graph(_))) => Some((&["graph"], n, new.clone())),
            _ => None,
        },
        TreeEdit::SheetName {
            book,
            sheet,
            name: new,
        } => match name(*book) {
            Some((n, Window::Workbook(b))) => b.sheets.get(*sheet).map(|s| {
                (
                    &["y", "x"][..],
                    format!("[{n}]{}!", s.name),
                    format!("[{n}]{new}!"),
                )
            }),
            _ => None,
        },
        _ => None,
    };
    let Some((keys, from, to)) = change else {
        return Ok(after);
    };
    let mut fresh = project(&after)?;
    let mut hit = Vec::new();
    session::books_mut(&mut fresh.root, &mut |b| {
        let book = b.name.clone();
        for s in b.sheets.iter_mut().filter(|s| s.name == "Parameters") {
            for c in &mut s.columns {
                if !c.comments.starts_with(crate::fitsave::MARK) {
                    continue;
                }
                let lines: Vec<String> = c
                    .comments
                    .split('\n')
                    .map(|line| match line.split_once(": ") {
                        Some((k, v)) if keys.contains(&k) => {
                            let v = match (k, v.strip_prefix(&from)) {
                                ("graph", _) if v.trim_end() == from => to.clone(),
                                ("graph", _) => v.to_string(),
                                (_, Some(rest)) => format!("{to}{rest}"),
                                _ => v.to_string(),
                            };
                            format!("{k}: {v}")
                        }
                        _ => line.to_string(),
                    })
                    .collect();
                let new = lines.join("\n");
                if new != c.comments {
                    c.comments = new;
                    hit.push(book.clone());
                }
            }
        }
    });
    if hit.is_empty() {
        return Ok(after);
    }
    let why = || {
        format!(
            "the saved fit in {} names {from} and its note cannot be rewritten",
            hit.join(", ")
        )
    };
    let built = crate::save::build(after, &fresh, computed).map_err(|_| why())?;
    if built.refused.is_empty() {
        Ok(built.bytes)
    } else {
        Err(format!("{}: {}", why(), built.refused[0].why))
    }
}

/// The part of `op` that concerns graphs made here, done on the session and the list of their
/// names; `dropped` are those it deletes.
fn session_change(
    session: &mut Session,
    created: &mut Vec<String>,
    op: &TreeEdit,
    dropped: &[WindowId],
    v: &Ctx,
) -> Result<(), String> {
    let taken = |name: &str, but: WindowId| {
        v.project
            .root
            .all_windows()
            .iter()
            .any(|w| w.id() != but && w.name().eq_ignore_ascii_case(name))
    };
    // Ids of the dropped graphs as they were before the step: names tell them now.
    let gone: Vec<String> = dropped
        .iter()
        .filter_map(|&id| v.project.root.window(id).map(|w| w.name().to_string()))
        .collect();
    session.graphs.retain(|m| !gone.contains(&m.graph.name));
    created.retain(|n| !gone.contains(n));
    let target = match op {
        TreeEdit::LongName { id, .. }
        | TreeEdit::ShortName { id, .. }
        | TreeEdit::MoveWindow { id, .. }
        | TreeEdit::DuplicateGraph { id } => v.project.root.window(*id).map(|w| w.name()),
        _ => None,
    };
    let Some(k) = target.and_then(|t| session.graphs.iter().position(|m| m.graph.name == t)) else {
        return Ok(());
    };
    match op {
        TreeEdit::LongName { long, .. } => {
            if long.chars().any(char::is_control) {
                return Err("a long name may not hold control characters".into());
            }
            session.graphs[k].graph.label.clone_from(long);
        }
        TreeEdit::ShortName { id, name } => {
            if let Some(why) = exodus_opj::short_name_refusal(name) {
                return Err(why);
            }
            if taken(name, *id) {
                return Err(format!("a window named {name:?} exists already"));
            }
            let old = std::mem::replace(&mut session.graphs[k].graph.name, name.clone());
            for c in created.iter_mut().filter(|c| **c == old) {
                c.clone_from(name);
            }
        }
        TreeEdit::MoveWindow { to, .. } => {
            let mut f = &v.project.root;
            let mut names = Vec::new();
            for &i in to {
                f = f
                    .folders
                    .get(i)
                    .ok_or("that folder is not in the project")?;
                names.push(f.name.clone());
            }
            session.graphs[k].folder = names;
            session.graphs[k].index = usize::MAX;
        }
        TreeEdit::DuplicateGraph { .. } => {
            let mut copy = session.graphs[k].clone();
            copy.graph.name = (1..)
                .map(|n| format!("Graph{n}"))
                .find(|n| !taken(n, WindowId::NONE))
                .expect("a free name");
            let top = session
                .graphs
                .iter()
                .map(|m| m.graph.id.0)
                .chain([v.project.next_window_id().0])
                .max()
                .unwrap_or(0);
            copy.graph.id = WindowId(top + 1);
            copy.index = usize::MAX;
            created.push(copy.graph.name.clone());
            session.graphs.push(copy);
        }
        _ => {}
    }
    Ok(())
}
