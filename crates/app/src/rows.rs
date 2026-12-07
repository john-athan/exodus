//! The project as a flat list for the sidebar.

use exodus_model::{Folder, Project, Window, WindowId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Workbook,
    Matrix,
    Graph,
    Note,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub depth: usize,
    pub kind: Kind,
    /// Text shown in the sidebar.
    pub text: String,
    /// Folder indices from the root, then (for a window) its index in the last folder.
    pub path: Vec<usize>,
    pub is_window: bool,
}

pub fn flatten(project: &Project) -> Vec<Row> {
    let mut out = Vec::new();
    walk(&project.root, 0, &mut Vec::new(), &mut out);
    out
}

fn walk(folder: &Folder, depth: usize, path: &mut Vec<usize>, out: &mut Vec<Row>) {
    let name = if folder.name.is_empty() {
        "Project"
    } else {
        folder.name.as_str()
    };
    out.push(Row {
        depth,
        kind: Kind::Folder,
        text: name.to_string(),
        path: path.clone(),
        is_window: false,
    });
    for (i, w) in folder.windows.iter().enumerate() {
        let (kind, name, label) = match w {
            Window::Workbook(b) => (Kind::Workbook, &b.name, &b.label),
            Window::Matrix(m) => (Kind::Matrix, &m.name, &m.label),
            Window::Graph(g) => (Kind::Graph, &g.name, &g.label),
            Window::Note(n) => (Kind::Note, &n.name, &n.name),
        };
        let text = display_name(name, label);
        let mut p = path.clone();
        p.push(i);
        out.push(Row {
            depth: depth + 1,
            kind,
            text,
            path: p,
            is_window: true,
        });
    }
    for (i, f) in folder.folders.iter().enumerate() {
        path.push(i);
        walk(f, depth + 1, path, out);
        path.pop();
    }
}

/// Window of a row. The path of a window row is its folder path (all but the last entry) and
/// the window index (the last).
pub fn window<'a>(project: &'a Project, row: &Row) -> Option<&'a Window> {
    if !row.is_window {
        return None;
    }
    let (last, folders) = row.path.split_last()?;
    let mut f = &project.root;
    for &i in folders {
        f = f.folders.get(i)?;
    }
    f.windows.get(*last)
}

/// The window of a row, to change it.
pub fn window_mut<'a>(project: &'a mut Project, row: &Row) -> Option<&'a mut Window> {
    if !row.is_window {
        return None;
    }
    let (last, folders) = row.path.split_last()?;
    let mut f = &mut project.root;
    for &i in folders {
        f = f.folders.get_mut(i)?;
    }
    f.windows.get_mut(*last)
}

/// A window's name with its long name after it, the long name only when it says something
/// the name does not (Origin often stores the name again as the long name).
pub fn display_name(name: &str, label: &str) -> String {
    let l = label.trim();
    if l.is_empty() || l == name.trim() {
        name.to_string()
    } else {
        format!("{name}  {l}")
    }
}

/// Every graph in project order (what the exporters walk).
pub fn graphs(project: &Project) -> Vec<&exodus_model::Graph> {
    fn go<'a>(f: &'a Folder, out: &mut Vec<&'a exodus_model::Graph>) {
        for w in &f.windows {
            if let Window::Graph(g) = w {
                out.push(g);
            }
        }
        for s in &f.folders {
            go(s, out);
        }
    }
    let mut out = Vec::new();
    go(&project.root, &mut out);
    out
}

/// The rows the tree shows: the root folder itself is left out (it is the project), and the
/// contents of a folder in `collapsed` are hidden.
pub fn visible(rows: &[Row], collapsed: &std::collections::BTreeSet<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut hide_below: Option<usize> = None;
    for (i, r) in rows.iter().enumerate() {
        if let Some(d) = hide_below {
            if r.depth > d {
                continue;
            }
            hide_below = None;
        }
        if i == 0 && r.kind == Kind::Folder && r.depth == 0 {
            continue;
        }
        out.push(i);
        if r.kind == Kind::Folder && collapsed.contains(&i) {
            hide_below = Some(r.depth);
        }
    }
    out
}

/// The rows a search keeps (`keep[i]`), in order; the root folder is the project and is left
/// out. A folder is always open: its kept contents show.
pub fn visible_where(rows: &[Row], keep: &[bool]) -> Vec<usize> {
    (1..rows.len())
        .filter(|&i| keep.get(i).copied().unwrap_or(false))
        .collect()
}

/// Number of graphs, workbooks (and matrix books), notes.
pub fn counts(rows: &[Row]) -> (usize, usize, usize) {
    let n = |k: &[Kind]| rows.iter().filter(|r| k.contains(&r.kind)).count();
    (
        n(&[Kind::Graph]),
        n(&[Kind::Workbook, Kind::Matrix]),
        n(&[Kind::Note]),
    )
}

/// The tree row of the window with id `id` (two windows of one name are two ids).
pub fn find_window(project: &Project, rows: &[Row], id: WindowId) -> Option<usize> {
    if id.is_none() {
        return None;
    }
    rows.iter()
        .position(|r| r.is_window && window(project, r).is_some_and(|w| w.id() == id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn project() -> Project {
        let note = |n: &str| {
            Window::Note(exodus_model::Note {
                id: Default::default(),
                name: n.into(),
                text: String::new(),
            })
        };
        Project {
            version: None,
            description: String::new(),
            root: Folder {
                name: String::new(),
                windows: vec![note("N0")],
                folders: vec![
                    Folder {
                        name: "Raw".into(),
                        windows: vec![note("N1"), note("N2")],
                        folders: Vec::new(),
                    },
                    Folder {
                        name: "Figures".into(),
                        windows: vec![note("N3")],
                        folders: Vec::new(),
                    },
                ],
            },
        }
    }

    #[test]
    fn a_long_name_that_repeats_the_name_is_not_shown_twice() {
        assert_eq!(display_name("Graph2", "Graph2"), "Graph2");
        assert_eq!(display_name("Graph2", " Graph2 "), "Graph2");
        assert_eq!(display_name("Graph2", ""), "Graph2");
        assert_eq!(display_name("Book1", "Decay"), "Book1  Decay");
    }

    #[test]
    fn collapsed_folders_hide_their_contents() {
        let rows = flatten(&project());
        let names = |v: Vec<usize>| v.iter().map(|&i| rows[i].text.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(visible(&rows, &BTreeSet::new())),
            ["N0", "Raw", "N1", "N2", "Figures", "N3"]
        );
        let raw = rows.iter().position(|r| r.text == "Raw").unwrap();
        assert_eq!(
            names(visible(&rows, &BTreeSet::from([raw]))),
            ["N0", "Raw", "Figures", "N3"]
        );
        assert_eq!(counts(&rows), (0, 0, 4));
    }
}
