//! The companion file that keeps a project's pane layout, one arrangement per folder:
//! `<file name>.ordinate-layout` next to the project. Plain text, versioned; the format is
//! described in `docs/layout-file.md`. Version 3 is written and read. Versions 1 and 2 were
//! written while a folder's automatic arrangement merged overlapping windows into tabs, and
//! saved every folder visited; they are recognised and ignored, so those folders get today's
//! arrangement. Pure: printing and parsing only, no file system.
//!
//! Windows are named, not numbered, so the file still means the same after the project gained
//! or lost a window; a name the project no longer has is left out when the layout is applied.

use crate::split::{Dir, Node, Pane, PaneId, Workspace};
use std::collections::BTreeMap;

pub const MAGIC: &str = "ordinate-layout";
pub const VERSION: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum SavedNode {
    Pane {
        tabs: Vec<String>,
        active: usize,
    },
    Split {
        dir: Dir,
        ratio: f64,
        a: Box<SavedNode>,
        b: Box<SavedNode>,
    },
}

/// One folder's arrangement: its split tree, focus and maximized pane.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderLayout {
    pub root: SavedNode,
    /// Index of the focused pane in tree order (first leaf is 0).
    pub focus: usize,
    /// Index of the maximized pane in tree order, if one is.
    pub maximized: Option<usize>,
    /// The least height of a row of panes in a scrolling workspace (`Workspace::row_min`).
    pub row_min: Option<f64>,
}

/// A folder by the names of the folders leading to it from the root; empty is the root.
pub type FolderPath = Vec<String>;

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    /// The folder shown; `None`: the folder the project opens in.
    pub active: Option<FolderPath>,
    /// Graphs whose X axes are linked, by name.
    pub linked_x: Vec<String>,
    /// The arrangements of the folders the user rearranged; any number, none included.
    pub folders: Vec<(FolderPath, FolderLayout)>,
}

/// Why a layout file is not used.
#[derive(Clone, Debug, PartialEq)]
pub enum Unusable {
    /// Written by an earlier ordinate in this version, whose arrangements no longer apply.
    Older(u32),
    /// Not a layout file, or one that breaks the format: what and where.
    Broken(String),
}

impl From<String> for Unusable {
    fn from(s: String) -> Unusable {
        Unusable::Broken(s)
    }
}

impl From<&str> for Unusable {
    fn from(s: &str) -> Unusable {
        Unusable::Broken(s.to_string())
    }
}

/// A name on one line: newlines and backslashes escaped, so any window name round-trips.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

/// A folder path: `/` for the root, else `/` before each name, a `/` inside a name as `\\/`.
fn path_text(p: &[String]) -> String {
    if p.is_empty() {
        return "/".into();
    }
    p.iter()
        .map(|n| format!("/{}", escape(n).replace('/', "\\/")))
        .collect()
}

fn parse_path(s: &str, line: usize) -> Result<FolderPath, String> {
    let s = s.trim();
    let Some(rest) = s.strip_prefix('/') else {
        return Err(format!("line {line}: folder {s:?} does not start with /"));
    };
    if rest.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = rest.chars();
    while let Some(c) = it.next() {
        match c {
            '/' => out.push(std::mem::take(&mut cur)),
            '\\' => match it.next() {
                Some('/') => cur.push('/'),
                Some('\\') => cur.push('\\'),
                Some('n') => cur.push('\n'),
                Some('r') => cur.push('\r'),
                other => {
                    return Err(format!(
                        "line {line}: unknown escape \\{}",
                        other.unwrap_or(' ')
                    ));
                }
            },
            _ => cur.push(c),
        }
    }
    out.push(cur);
    if out.iter().any(|n| n.is_empty()) {
        return Err(format!("line {line}: folder {s:?} has an empty name"));
    }
    Ok(out)
}

fn unescape(s: &str, line: usize) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            other => {
                return Err(format!(
                    "line {line}: unknown escape \\{}",
                    other.unwrap_or(' ')
                ));
            }
        }
    }
    Ok(out)
}

/// Shortest decimal that reads back as the same ratio.
fn ratio_text(r: f64) -> String {
    format!("{r}")
}

fn print_node(n: &SavedNode, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    match n {
        SavedNode::Pane { tabs, active } => {
            out.push_str(&format!("{pad}pane {active}\n"));
            for t in tabs {
                out.push_str(&format!("{pad}  tab {}\n", escape(t)));
            }
        }
        SavedNode::Split { dir, ratio, a, b } => {
            let d = match dir {
                Dir::Row => "row",
                Dir::Column => "column",
            };
            out.push_str(&format!("{pad}{d} {}\n", ratio_text(*ratio)));
            print_node(a, depth + 1, out);
            print_node(b, depth + 1, out);
        }
    }
}

/// The file text, in the current version.
pub fn print(s: &Saved) -> String {
    let mut out = format!("{MAGIC} {VERSION}\n");
    if let Some(a) = &s.active {
        out.push_str(&format!("active {}\n", path_text(a)));
    }
    for l in &s.linked_x {
        out.push_str(&format!("link-x {}\n", escape(l)));
    }
    for (path, f) in &s.folders {
        out.push_str(&format!("folder {}\n", path_text(path)));
        out.push_str(&format!("  focus {}\n", f.focus));
        if let Some(m) = f.maximized {
            out.push_str(&format!("  maximized {m}\n"));
        }
        if let Some(h) = f.row_min {
            out.push_str(&format!("  row-min {}\n", ratio_text(h)));
        }
        print_node(&f.root, 1, &mut out);
    }
    out
}

struct Lines<'a> {
    lines: Vec<(usize, &'a str)>,
    at: usize,
}

impl<'a> Lines<'a> {
    fn peek(&self) -> Option<(usize, &'a str)> {
        self.lines.get(self.at).copied()
    }
    fn next(&mut self) -> Option<(usize, &'a str)> {
        let l = self.peek();
        self.at += 1;
        l
    }
}

fn word(line: &str) -> (&str, &str) {
    match line.split_once(' ') {
        Some((w, rest)) => (w, rest),
        None => (line, ""),
    }
}

fn index(s: &str, line: usize, what: &str) -> Result<usize, String> {
    s.trim()
        .parse::<usize>()
        .map_err(|_| format!("line {line}: {what} {s:?} is not a whole number"))
}

const MAX_DEPTH: usize = 64;

fn parse_node(ls: &mut Lines<'_>, depth: usize) -> Result<SavedNode, String> {
    if depth > MAX_DEPTH {
        return Err("splits nested deeper than 64".into());
    }
    let (n, line) = ls
        .next()
        .ok_or_else(|| "the file ends where a pane or split should be".to_string())?;
    let (w, rest) = word(line);
    match w {
        "pane" => {
            let active = index(rest, n, "active tab")?;
            let mut tabs = Vec::new();
            while let Some((_, l)) = ls.peek() {
                let (w, name) = word(l);
                if w != "tab" {
                    break;
                }
                ls.next();
                tabs.push(unescape(name, n)?);
            }
            Ok(SavedNode::Pane { tabs, active })
        }
        "row" | "column" => {
            let ratio: f64 = rest
                .trim()
                .parse()
                .map_err(|_| format!("line {n}: ratio {rest:?} is not a number"))?;
            if !(ratio.is_finite() && ratio > 0.0 && ratio < 1.0) {
                return Err(format!("line {n}: ratio {ratio} is not between 0 and 1"));
            }
            let dir = if w == "row" { Dir::Row } else { Dir::Column };
            let a = parse_node(ls, depth + 1)?;
            let b = parse_node(ls, depth + 1)?;
            Ok(SavedNode::Split {
                dir,
                ratio,
                a: Box::new(a),
                b: Box::new(b),
            })
        }
        _ => Err(format!(
            "line {n}: expected pane, row or column, found {w:?}"
        )),
    }
}

fn leaves(n: &SavedNode) -> usize {
    match n {
        SavedNode::Pane { .. } => 1,
        SavedNode::Split { a, b, .. } => leaves(a) + leaves(b),
    }
}

/// A folder's head lines before its tree: `focus`, `maximized`, `row-min`, in any order.
fn parse_head(ls: &mut Lines<'_>) -> Result<(usize, Option<usize>, Option<f64>), String> {
    let (mut focus, mut maximized, mut row_min) = (0usize, None, None);
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        match w {
            "focus" => focus = index(rest, n, "focus")?,
            "maximized" => maximized = Some(index(rest, n, "maximized")?),
            "row-min" => {
                let h: f64 = rest
                    .trim()
                    .parse()
                    .map_err(|_| format!("line {n}: row-min {rest:?} is not a number"))?;
                if !(h.is_finite() && h > 0.0) {
                    return Err(format!("line {n}: row-min {h} is not a positive height"));
                }
                row_min = Some(h);
            }
            _ => break,
        }
        ls.next();
    }
    Ok((focus, maximized, row_min))
}

/// `active` and `link-x` lines, then one `folder` block per rearranged folder.
fn parse_body(ls: &mut Lines<'_>) -> Result<Saved, String> {
    let (mut active, mut linked_x) = (None, Vec::new());
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        match w {
            "active" => active = Some(parse_path(rest, n)?),
            "link-x" => linked_x.push(unescape(rest, n)?),
            _ => break,
        }
        ls.next();
    }
    let mut folders: Vec<(FolderPath, FolderLayout)> = Vec::new();
    while let Some((n, l)) = ls.next() {
        let (w, rest) = word(l);
        if w != "folder" {
            return Err(format!("line {n}: expected folder, found {w:?}"));
        }
        let path = parse_path(rest, n)?;
        if folders.iter().any(|(p, _)| *p == path) {
            return Err(format!("line {n}: folder {} comes twice", path_text(&path)));
        }
        let (focus, maximized, row_min) = parse_head(ls)?;
        let root = parse_node(ls, 0)?;
        let count = leaves(&root);
        if focus >= count || maximized.is_some_and(|m| m >= count) {
            return Err(format!(
                "line {n}: focus or maximized names a pane past the {count} there are"
            ));
        }
        let fl = FolderLayout {
            root,
            focus,
            maximized,
            row_min,
        };
        folders.push((path, fl));
    }
    Ok(Saved {
        active,
        linked_x,
        folders,
    })
}

/// Reads a layout file of the current version. An older version is `Unusable::Older`; any
/// deviation from the format is `Unusable::Broken` and says where. The caller ignores the file
/// then and keeps the automatic arrangement.
pub fn parse(text: &str) -> Result<Saved, Unusable> {
    let lines: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let mut ls = Lines { lines, at: 0 };
    let (_, head) = ls.next().ok_or("the file is empty")?;
    let (magic, ver) = word(head);
    if magic != MAGIC {
        return Err(format!("not a layout file (first line {head:?})").into());
    }
    let saved = match ver.trim().parse::<u32>() {
        Ok(VERSION) => parse_body(&mut ls)?,
        Ok(v @ 1..VERSION) => return Err(Unusable::Older(v)),
        _ => {
            return Err(Unusable::Broken(format!(
                "unknown layout version {:?} (this ordinate reads {VERSION})",
                ver.trim()
            )));
        }
    };
    if let Some((n, l)) = ls.next() {
        return Err(Unusable::Broken(format!(
            "line {n}: unexpected {l:?} after the layout"
        )));
    }
    Ok(saved)
}

fn save_node(n: &Node, ws: &Workspace, name_of: &dyn Fn(usize) -> Option<String>) -> SavedNode {
    match n {
        Node::Leaf(id) => {
            let p = ws.panes.get(id).cloned().unwrap_or_default();
            // A tab whose window has no name cannot be found again; it is left out, and the
            // active index follows the tabs that stay.
            let mut tabs = Vec::new();
            let mut active = 0;
            for (i, t) in p.tabs.iter().enumerate() {
                if let Some(name) = name_of(*t) {
                    if i == p.active {
                        active = tabs.len();
                    }
                    tabs.push(name);
                }
            }
            SavedNode::Pane { tabs, active }
        }
        Node::Split { dir, ratio, a, b } => SavedNode::Split {
            dir: *dir,
            ratio: *ratio,
            a: Box::new(save_node(a, ws, name_of)),
            b: Box::new(save_node(b, ws, name_of)),
        },
    }
}

/// One folder's arrangement as `ws` has it, windows named by `name_of` (tree row to name).
pub fn save_folder(ws: &Workspace, name_of: &dyn Fn(usize) -> Option<String>) -> FolderLayout {
    let order = ws.leaves();
    let pos = |id: PaneId| order.iter().position(|&p| p == id);
    FolderLayout {
        root: save_node(&ws.root, ws, name_of),
        focus: pos(ws.focus).unwrap_or(0),
        maximized: ws.maximized.and_then(pos),
        row_min: ws.row_min,
    }
}

/// The whole file: the folder shown, the linked graphs and the workspaces of those `folders`
/// the user rearranged. A folder in its automatic arrangement is left out, so the next ordinate
/// arranges it by its own rules.
pub fn save(
    active: FolderPath,
    folders: &[(FolderPath, &Workspace)],
    linked_x: &[usize],
    name_of: &dyn Fn(usize) -> Option<String>,
) -> Saved {
    Saved {
        active: Some(active),
        linked_x: linked_x.iter().filter_map(|&g| name_of(g)).collect(),
        folders: folders
            .iter()
            .filter(|(_, ws)| ws.rearranged)
            .map(|(p, ws)| (p.clone(), save_folder(ws, name_of)))
            .collect(),
    }
}

/// A saved arrangement made into a workspace again, windows found by `row_of` (window name to
/// tree row). Names it cannot find are left out and returned. A pane left without tabs stays,
/// so the split looks as it was saved. It counts as rearranged, so it is saved again.
pub fn restore(
    s: &FolderLayout,
    row_of: &dyn Fn(&str) -> Option<usize>,
) -> Option<(Workspace, Vec<String>)> {
    fn go(
        n: &SavedNode,
        row_of: &dyn Fn(&str) -> Option<usize>,
        panes: &mut BTreeMap<PaneId, Pane>,
        missing: &mut Vec<String>,
    ) -> Node {
        match n {
            SavedNode::Pane { tabs, active } => {
                let id = panes.len() as PaneId + 1;
                let mut kept = Vec::new();
                let mut act = 0;
                for (i, name) in tabs.iter().enumerate() {
                    match row_of(name) {
                        Some(r) if !kept.contains(&r) => {
                            if i == *active {
                                act = kept.len();
                            }
                            kept.push(r);
                        }
                        Some(_) => {}
                        None => missing.push(name.clone()),
                    }
                }
                panes.insert(
                    id,
                    Pane {
                        tabs: kept,
                        active: act,
                    },
                );
                Node::Leaf(id)
            }
            SavedNode::Split { dir, ratio, a, b } => {
                let a = go(a, row_of, panes, missing);
                let b = go(b, row_of, panes, missing);
                Node::Split {
                    dir: *dir,
                    ratio: *ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }
            }
        }
    }
    let mut panes = BTreeMap::new();
    let mut missing = Vec::new();
    let root = go(&s.root, row_of, &mut panes, &mut missing);
    // Leaves are numbered in tree order from 1, so a tree position is an id less one.
    let id = |i: usize| i as PaneId + 1;
    let mut ws = Workspace::restore(root, panes, id(s.focus), s.maximized.map(id))?;
    ws.row_min = s.row_min;
    ws.rearranged = true;
    Some((ws, missing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::Edge;

    fn pane(tabs: &[&str], active: usize) -> SavedNode {
        SavedNode::Pane {
            tabs: tabs.iter().map(|s| s.to_string()).collect(),
            active,
        }
    }

    fn path(p: &[&str]) -> FolderPath {
        p.iter().map(|s| s.to_string()).collect()
    }

    fn sample() -> Saved {
        Saved {
            active: Some(path(&["Figures"])),
            linked_x: vec!["Graph1".into(), "Decay fit".into()],
            folders: vec![
                (
                    path(&[]),
                    FolderLayout {
                        root: pane(&["Book1"], 0),
                        focus: 0,
                        maximized: None,
                        row_min: None,
                    },
                ),
                (
                    path(&["Figures"]),
                    FolderLayout {
                        root: SavedNode::Split {
                            dir: Dir::Row,
                            ratio: 0.37,
                            a: Box::new(pane(&["Graph1", "Book1"], 1)),
                            b: Box::new(SavedNode::Split {
                                dir: Dir::Column,
                                ratio: 0.5,
                                a: Box::new(pane(&["Decay fit \\ two\nlines"], 0)),
                                b: Box::new(pane(&[], 0)),
                            }),
                        },
                        focus: 2,
                        maximized: Some(1),
                        row_min: None,
                    },
                ),
                (
                    path(&["Raw", "a/b \\ c"]),
                    FolderLayout {
                        root: pane(&["Book2"], 0),
                        focus: 0,
                        maximized: None,
                        row_min: Some(320.0),
                    },
                ),
            ],
        }
    }

    #[test]
    fn print_then_parse_gives_the_same_layout() {
        let s = sample();
        let text = print(&s);
        assert!(text.starts_with("ordinate-layout 3\n"));
        assert_eq!(parse(&text).unwrap(), s);
        // Ratios survive exactly.
        let mut odd = sample();
        if let SavedNode::Split { ratio, .. } = &mut odd.folders[1].1.root {
            *ratio = 1.0 / 3.0;
        }
        assert_eq!(parse(&print(&odd)).unwrap(), odd);
    }

    #[test]
    fn the_printed_form_is_readable() {
        let text = print(&sample());
        assert!(text.contains("active /Figures\n"), "{text}");
        assert!(text.contains("link-x Decay fit\n"));
        assert!(text.contains("folder /\n  focus 0\n  pane 0\n    tab Book1\n"));
        assert!(text.contains(
            "folder /Figures\n  focus 2\n  maximized 1\n  row 0.37\n    pane 1\n      tab Graph1\n"
        ));
        assert!(text.contains("folder /Raw/a\\/b \\\\ c\n"), "{text}");
        assert!(
            text.contains("  row-min 320\n  pane 0\n    tab Book2\n"),
            "{text}"
        );
    }

    #[test]
    fn files_of_an_older_version_are_recognised_and_not_used() {
        let v1 = "ordinate-layout 1\nfocus 1\nrow 0.25\n  pane 0\n    tab Graph1\n  pane 0\n    tab Book1\n";
        assert_eq!(parse(v1), Err(Unusable::Older(1)));
        let v2 = "# by hand\nordinate-layout 2\nactive /\nfolder /\n  focus 0\n  pane 0\n    tab Book1\n";
        assert_eq!(parse(v2), Err(Unusable::Older(2)));
        // Whatever follows the first line: an older file is not read at all.
        assert_eq!(
            parse("ordinate-layout 2\nnonsense\n"),
            Err(Unusable::Older(2))
        );
        // A newer or unknown version is broken, not older.
        for v in [
            "ordinate-layout 4\n",
            "ordinate-layout 0\n",
            "ordinate-layout x\n",
        ] {
            assert!(matches!(parse(v), Err(Unusable::Broken(_))), "{v}");
        }
    }

    #[test]
    fn a_file_without_folders_keeps_the_folder_shown_and_the_links() {
        let s = Saved {
            active: Some(path(&["Raw"])),
            linked_x: vec!["Graph1".into()],
            folders: Vec::new(),
        };
        let text = print(&s);
        assert_eq!(text, "ordinate-layout 3\nactive /Raw\nlink-x Graph1\n");
        assert_eq!(parse(&text).unwrap(), s);
        assert_eq!(parse("ordinate-layout 3\n").unwrap().folders.len(), 0);
    }

    #[test]
    fn a_workspace_survives_save_and_restore() {
        let names = ["Graph1", "Graph2", "Book1", "Notes"];
        let name_of = |t: usize| names.get(t).map(|s| s.to_string());
        let row_of = |n: &str| names.iter().position(|s| *s == n);
        let mut ws = Workspace::new(Some(0));
        ws.add_tab(1, 2);
        let right = ws.split(1, Edge::Right, 1);
        ws.split(right, Edge::Bottom, 3);
        ws.set_ratio(&[], 0.3);
        ws.focus = right;
        ws.row_min = Some(320.0);
        let mut other = Workspace::new(Some(3));
        other.rearranged = true;
        let saved = save(
            vec!["A".into()],
            &[(vec!["A".into()], &ws), (vec![], &other)],
            &[0, 1],
            &name_of,
        );
        let back = parse(&print(&saved)).unwrap();
        assert_eq!(back, saved);
        assert_eq!(back.linked_x, vec!["Graph1".to_string(), "Graph2".into()]);
        let (ws2, missing) = restore(&back.folders[0].1, &row_of).unwrap();
        assert!(missing.is_empty());
        let area = ordinate_scene::Rect {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        let rects = |w: &Workspace| w.layout(area).0.iter().map(|p| p.1).collect::<Vec<_>>();
        assert_eq!(rects(&ws2), rects(&ws));
        let tabs = |w: &Workspace| {
            w.leaves()
                .iter()
                .map(|id| (w.panes[id].tabs.clone(), w.panes[id].active))
                .collect::<Vec<_>>()
        };
        assert_eq!(tabs(&ws2), tabs(&ws));
        assert_eq!(ws2.focused().tabs, vec![1]);
        assert_eq!(ws2.row_min, Some(320.0));
        assert!(
            ws2.rearranged,
            "a restored arrangement is the user's, saved again"
        );
        let (o2, _) = restore(&back.folders[1].1, &row_of).unwrap();
        assert_eq!(tabs(&o2), tabs(&other));
        // A window the project lost is left out and named.
        let fewer = |n: &str| (n != "Graph2").then(|| row_of(n)).flatten();
        let (_, missing) = restore(&back.folders[0].1, &fewer).unwrap();
        assert_eq!(missing, vec!["Graph2".to_string()]);
    }

    #[test]
    fn broken_or_foreign_files_are_errors_not_guesses() {
        let broken = |s: &str| matches!(parse(s), Err(Unusable::Broken(_)));
        assert!(broken(""));
        assert!(broken("something else 3\npane 0\n"));
        let Err(Unusable::Broken(v)) = parse("ordinate-layout 7\npane 0\n") else {
            panic!("version 7 is not ours");
        };
        assert!(v.contains("unknown layout version"), "{v}");
        let deep = format!("ordinate-layout 3\nfolder /\n{}", "row 0.5\n".repeat(100));
        assert!(broken(&deep));
        for v3 in [
            // A tree outside a folder, a folder twice, bad paths, bad heads and trees.
            "ordinate-layout 3\npane 0\n",
            "ordinate-layout 3\nfolder /\npane 0\nfolder /\npane 0\n",
            "ordinate-layout 3\nfolder Raw\npane 0\n",
            "ordinate-layout 3\nfolder /Raw//x\npane 0\n",
            "ordinate-layout 3\nfolder /Raw\\q\npane 0\n",
            "ordinate-layout 3\nactive Raw\nfolder /\npane 0\n",
            "ordinate-layout 3\nfolder /\nfocus 1\npane 0\n",
            "ordinate-layout 3\nfolder /\nmaximized 2\npane 0\n",
            "ordinate-layout 3\nfolder /\nrow-min 0\npane 0\n",
            "ordinate-layout 3\nfolder /\nrow-min x\npane 0\n",
            "ordinate-layout 3\nfolder /\n",
            "ordinate-layout 3\nfolder /\nrow 0.5\npane 0\n",
            "ordinate-layout 3\nfolder /\nrow 1.5\npane 0\npane 0\n",
            "ordinate-layout 3\nfolder /\npane x\n",
            "ordinate-layout 3\nfolder /\npane 0\n  tab a\\q\n",
            "ordinate-layout 3\nfolder /\npane 0\nlink-x Graph1\n",
        ] {
            assert!(broken(v3), "{v3}");
        }
        // Comments and blank lines are fine.
        let ok =
            parse("# saved by hand\nordinate-layout 3\n\nfolder /\n# x\n  pane 0\n  tab Graph1\n")
                .unwrap();
        assert_eq!(ok.folders[0].0, path(&[]));
        assert_eq!(ok.folders[0].1.root, pane(&["Graph1"], 0));
    }

    #[test]
    fn only_rearranged_folders_are_saved() {
        let names = ["Graph1", "Graph2"];
        let name_of = |t: usize| names.get(t).map(|s| s.to_string());
        let auto = Workspace::new(Some(0));
        let mut moved = Workspace::new(Some(0));
        moved.split(1, Edge::Right, 1);
        // Only looked at: a tab chosen, the focus moved. Still automatic.
        let mut looked = Workspace::new(Some(0));
        looked.add_tab(1, 0);
        looked.focus = 1;
        let saved = save(
            vec!["B".into()],
            &[
                (vec!["A".into()], &auto),
                (vec!["B".into()], &moved),
                (vec!["C".into()], &looked),
            ],
            &[],
            &name_of,
        );
        let kept: Vec<&FolderPath> = saved.folders.iter().map(|f| &f.0).collect();
        assert_eq!(kept, vec![&vec!["B".to_string()]]);
        // Nothing rearranged: the folder shown is all there is.
        let saved = save(vec![], &[(vec![], &auto)], &[], &name_of);
        assert_eq!(print(&saved), "ordinate-layout 3\nactive /\n");
    }
}
