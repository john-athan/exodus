//! The project as a flat list for the sidebar.

use ordinate_model::{Folder, Project, Window};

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
        let text = if label.is_empty() || label == name {
            name.clone()
        } else {
            format!("{name}  {label}")
        };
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

/// Every graph in project order (what the exporters walk).
pub fn graphs(project: &Project) -> Vec<&ordinate_model::Graph> {
    fn go<'a>(f: &'a Folder, out: &mut Vec<&'a ordinate_model::Graph>) {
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
