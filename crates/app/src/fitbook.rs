//! The workbook of a removed fit. It goes with its fit, in the same undo step, and the next
//! Save takes it out of the file (`save.rs`), unless something else uses it or it holds
//! something Exodus did not write. Then it stays, and the reason is said.

use exodus_model::{Folder, Project, Window, Workbook};
use std::collections::BTreeMap;

/// Workbooks the file needs, each with the reason.
type Linked = BTreeMap<String, String>;

/// A workbook taken out of the project, and where it was: the folder indices from the root,
/// and its place among that folder's windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    pub folder: Vec<usize>,
    pub at: usize,
    pub book: Workbook,
}

/// The sheets `fitting::install` writes, each with its columns.
const SHEETS: [(&str, &[&str]); 3] = [
    (
        "Parameters",
        &[
            "Name", "Value", "Error", "LCL", "UCL", "Status", "Start", "Min", "Max",
        ],
    ),
    ("Curve", &["X", "Fit", "LCL", "UCL", "LPL", "UPL"]),
    ("Residuals", &["X", "Residual"]),
];

fn as_written(b: &Workbook) -> bool {
    b.sheets.len() == SHEETS.len()
        && b.sheets.iter().zip(SHEETS).all(|(s, (name, columns))| {
            s.name == name
                && s.columns
                    .iter()
                    .map(|c| c.name.as_str())
                    .eq(columns.iter().copied())
                && s.columns.iter().all(|c| c.formula.is_none())
        })
}

fn find(f: &Folder, name: &str, path: &mut Vec<usize>) -> Option<(Vec<usize>, usize)> {
    if let Some(at) = f
        .windows
        .iter()
        .position(|w| matches!(w, Window::Workbook(b) if b.name == name))
    {
        return Some((path.clone(), at));
    }
    for (i, s) in f.folders.iter().enumerate() {
        path.push(i);
        if let Some(found) = find(s, name, path) {
            return Some(found);
        }
        path.pop();
    }
    None
}

fn folder_mut<'a>(f: &'a mut Folder, path: &[usize]) -> Option<&'a mut Folder> {
    path.iter().try_fold(f, |f, &i| f.folders.get_mut(i))
}

/// Why the fit workbook `name` of `project` has to stay; `None` when it can go with its fit.
/// `linked` are those the file needs, with the reason.
pub fn why_kept(project: &Project, name: &str, linked: &Linked) -> Option<String> {
    let windows = project.root.all_windows();
    let book = windows.iter().find_map(|w| match w {
        Window::Workbook(b) if b.name == name => Some(b),
        _ => None,
    })?;
    if !as_written(book) {
        return Some(
            "it holds sheets, columns or formulas Exodus did not write for the fit".into(),
        );
    }
    let named = format!("[{}]", name.to_lowercase());
    for w in &windows {
        match w {
            Window::Graph(g) => {
                let mut used = false;
                (*g).clone().refs_mut(&mut |r| {
                    used |= if r.book_id.is_none() {
                        r.book == name
                    } else {
                        r.book_id == book.id
                    };
                });
                if used {
                    return Some(format!("{} uses it", g.name));
                }
            }
            Window::Workbook(b) if b.name != name => {
                let refers = b.sheets.iter().flat_map(|s| &s.columns).any(|c| {
                    c.comments.to_lowercase().contains(&named)
                        || c.formula
                            .as_ref()
                            .is_some_and(|f| f.formula.to_lowercase().contains(&named))
                });
                if refers {
                    return Some(format!("{} refers to it", b.name));
                }
            }
            _ => {}
        }
    }
    linked.get(name).cloned()
}

/// Why the file `bytes` cannot lose the workbook `name` with the curves that plot it, found by
/// doing it on a copy. `None` when it can, or does not hold the workbook.
pub fn file_refusal(bytes: Vec<u8>, name: &str) -> Option<String> {
    let tried = || -> exodus_opj::Result<()> {
        let mut pe = exodus_opj::ProjectEdit::open(bytes)?;
        let project = &pe.original().project;
        let windows = project.root.all_windows();
        if !windows.iter().any(|w| w.name() == name) {
            return Ok(());
        }
        let mut curves = Vec::new();
        for w in &windows {
            let Window::Graph(g) = w else { continue };
            for (l, layer) in g.layers.iter().enumerate() {
                for (p, plot) in layer.plots.iter().enumerate().rev() {
                    if plot.y.book == name {
                        curves.push((g.id, l, p));
                    }
                }
            }
        }
        for (g, l, p) in curves {
            pe.delete_plot(g, l, p)?;
        }
        let bytes = pe.to_bytes()?;
        let read = exodus_opj::read_project(&bytes)?.project;
        if let Some(w) = read.root.all_windows().iter().find(|w| w.name() == name) {
            let op = exodus_opj::TreeEdit::DeleteWindow { id: w.id() };
            exodus_opj::apply_tree_edit(bytes, &op)?;
        }
        Ok(())
    };
    tried()
        .err()
        .map(|e| crate::save::plain(&crate::save::edit_message(&e)))
}

/// Takes the workbook `name` out of `project` when nothing keeps it.
pub fn take(project: &mut Project, name: &str, linked: &Linked) -> Option<Removed> {
    if why_kept(project, name, linked).is_some() {
        return None;
    }
    let (folder, at) = find(&project.root, name, &mut Vec::new())?;
    match folder_mut(&mut project.root, &folder)?.windows.remove(at) {
        Window::Workbook(book) => Some(Removed { folder, at, book }),
        _ => None,
    }
}

/// Takes the workbooks `names` out, then puts back each of `kept` the project lacks.
pub fn restore(project: &mut Project, dropped: &[String], kept: &[Removed]) {
    for name in dropped {
        if let Some((folder, at)) = find(&project.root, name, &mut Vec::new())
            && let Some(f) = folder_mut(&mut project.root, &folder)
        {
            f.windows.remove(at);
        }
    }
    for r in kept {
        if find(&project.root, &r.book.name, &mut Vec::new()).is_none()
            && let Some(f) = folder_mut(&mut project.root, &r.folder)
        {
            let at = r.at.min(f.windows.len());
            f.windows.insert(at, Window::Workbook(r.book.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fitmodel::ModelKind;
    use crate::fitting::tests::{noise, project_with, target};
    use crate::fitting::{self, FitBook, Spec, Weights};

    fn fitted() -> (Project, FitBook) {
        let x: Vec<f64> = (0..20).map(f64::from).collect();
        let y: Vec<f64> = x
            .iter()
            .zip(noise(20, 1))
            .map(|(x, n)| 2.0 * x + n)
            .collect();
        let mut project = project_with(x, y, None);
        let mut book = FitBook::default();
        let spec = Spec::new(ModelKind::Linear, Weights::None, None);
        fitting::apply(&mut project, &mut book, &target(), spec).unwrap();
        (project, book)
    }

    fn holds(p: &Project, name: &str) -> bool {
        p.root.all_windows().iter().any(|w| w.name() == name)
    }

    #[test]
    fn a_workbook_the_file_holds_goes_with_its_fit_and_comes_back() {
        let (mut project, mut book) = fitted();
        // As after a save and reopen: the workbook is outside the fit folder.
        let folder = &mut project.root.folders[book.folder.unwrap()];
        let at = folder
            .windows
            .iter()
            .position(|w| w.name() == "FitCurve1")
            .unwrap();
        let wb = folder.windows.remove(at);
        project.root.windows.push(wb);
        let before = project.clone();
        let swap = fitting::remove(&mut project, &mut book, &target()).unwrap();
        assert!(!holds(&project, "FitCurve1"));
        swap.before.restore(&mut project, &mut book);
        assert_eq!(project.root.windows, before.root.windows);
        swap.after.restore(&mut project, &mut book);
        assert!(!holds(&project, "FitCurve1"));
    }

    #[test]
    fn a_workbook_that_is_needed_or_changed_stays() {
        let (mut project, mut book) = fitted();
        book.linked
            .insert("FitCurve1".into(), "a link reads it".into());
        fitting::remove(&mut project, &mut book, &target()).unwrap();
        assert!(holds(&project, "FitCurve1"));
        assert_eq!(
            why_kept(&project, "FitCurve1", &book.linked).unwrap(),
            "a link reads it"
        );
        let (mut project, mut book) = fitted();
        let folder = &mut project.root.folders[book.folder.unwrap()];
        for w in &mut folder.windows {
            if let Window::Workbook(b) = w {
                b.sheets[1].columns.pop();
            }
        }
        fitting::remove(&mut project, &mut book, &target()).unwrap();
        assert!(holds(&project, "FitCurve1"));
    }
}
