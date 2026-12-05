//! The companion file that keeps a project's pane layout: `<file name>.ordinate-layout` next
//! to the project. Plain text, versioned; the format is described in
//! `docs/layout-file.md`. Pure: printing and parsing only, no file system.
//!
//! Windows are named, not numbered, so the file still means the same after the project gained
//! or lost a window; a name the project no longer has is left out when the layout is applied.

use crate::split::{Dir, Node, Pane, PaneId, Workspace};
use std::collections::BTreeMap;

pub const MAGIC: &str = "ordinate-layout";
pub const VERSION: u32 = 1;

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

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub root: SavedNode,
    /// Index of the focused pane in tree order (first leaf is 0).
    pub focus: usize,
    /// Index of the maximized pane in tree order, if one is.
    pub maximized: Option<usize>,
    /// Graphs whose X axes are linked, by name.
    pub linked_x: Vec<String>,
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

pub fn print(s: &Saved) -> String {
    let mut out = format!("{MAGIC} {VERSION}\n");
    out.push_str(&format!("focus {}\n", s.focus));
    if let Some(m) = s.maximized {
        out.push_str(&format!("maximized {m}\n"));
    }
    for l in &s.linked_x {
        out.push_str(&format!("link-x {}\n", escape(l)));
    }
    print_node(&s.root, 0, &mut out);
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

/// Reads a layout file. Any deviation from the format is an error that says where; the caller
/// ignores the file then and keeps its default layout.
pub fn parse(text: &str) -> Result<Saved, String> {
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
        return Err(format!("not a layout file (first line {head:?})"));
    }
    let ver = ver.trim();
    if ver != VERSION.to_string() {
        return Err(format!(
            "unknown layout version {ver:?} (this ordinate reads {VERSION})"
        ));
    }
    let (mut focus, mut maximized, mut linked_x) = (0usize, None, Vec::new());
    while let Some((n, l)) = ls.peek() {
        let (w, rest) = word(l);
        match w {
            "focus" => focus = index(rest, n, "focus")?,
            "maximized" => maximized = Some(index(rest, n, "maximized")?),
            "link-x" => linked_x.push(unescape(rest, n)?),
            _ => break,
        }
        ls.next();
    }
    let root = parse_node(&mut ls, 0)?;
    if let Some((n, l)) = ls.next() {
        return Err(format!("line {n}: unexpected {l:?} after the layout"));
    }
    let count = leaves(&root);
    if focus >= count || maximized.is_some_and(|m| m >= count) {
        return Err(format!(
            "focus or maximized names a pane past the {count} there are"
        ));
    }
    Ok(Saved {
        root,
        focus,
        maximized,
        linked_x,
    })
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

/// The layout of `ws` with windows named by `name_of` (tree row to window name).
pub fn save(
    ws: &Workspace,
    linked_x: &[usize],
    name_of: &dyn Fn(usize) -> Option<String>,
) -> Saved {
    let order = ws.leaves();
    let pos = |id: PaneId| order.iter().position(|&p| p == id);
    Saved {
        root: save_node(&ws.root, ws, name_of),
        focus: pos(ws.focus).unwrap_or(0),
        maximized: ws.maximized.and_then(pos),
        linked_x: linked_x.iter().filter_map(|&g| name_of(g)).collect(),
    }
}

/// A saved layout made into a workspace again, windows found by `row_of` (window name to tree
/// row). Names it cannot find are left out and returned. A pane left without tabs stays, so
/// the split looks as it was saved.
pub fn restore(
    s: &Saved,
    row_of: &dyn Fn(&str) -> Option<usize>,
) -> Option<(Workspace, Vec<usize>, Vec<String>)> {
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
    let ws = Workspace::restore(root, panes, id(s.focus), s.maximized.map(id))?;
    let mut linked = Vec::new();
    for name in &s.linked_x {
        match row_of(name) {
            Some(r) => linked.push(r),
            None => missing.push(name.clone()),
        }
    }
    Some((ws, linked, missing))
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

    fn sample() -> Saved {
        Saved {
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
            linked_x: vec!["Graph1".into(), "Decay fit".into()],
        }
    }

    #[test]
    fn print_then_parse_gives_the_same_layout() {
        let s = sample();
        let text = print(&s);
        assert!(text.starts_with("ordinate-layout 1\n"));
        assert_eq!(parse(&text).unwrap(), s);
        // Ratios survive exactly.
        let mut odd = sample();
        if let SavedNode::Split { ratio, .. } = &mut odd.root {
            *ratio = 1.0 / 3.0;
        }
        assert_eq!(parse(&print(&odd)).unwrap(), odd);
    }

    #[test]
    fn the_printed_form_is_readable() {
        let text = print(&sample());
        assert!(text.contains("row 0.37\n  pane 1\n    tab Graph1\n    tab Book1\n"));
        assert!(text.contains("link-x Decay fit\n"));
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
        let saved = save(&ws, &[0, 1], &name_of);
        let text = print(&saved);
        let (back, linked, missing) = restore(&parse(&text).unwrap(), &row_of).unwrap();
        assert_eq!(linked, vec![0, 1]);
        assert!(missing.is_empty());
        let area = ordinate_scene::Rect {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        let rects = |w: &Workspace| w.layout(area).0.iter().map(|p| p.1).collect::<Vec<_>>();
        assert_eq!(rects(&back), rects(&ws));
        let tabs = |w: &Workspace| {
            w.leaves()
                .iter()
                .map(|id| (w.panes[id].tabs.clone(), w.panes[id].active))
                .collect::<Vec<_>>()
        };
        assert_eq!(tabs(&back), tabs(&ws));
        assert_eq!(back.focused().tabs, vec![1]);
        // A window the project lost is left out and named.
        let fewer = |n: &str| (n != "Graph2").then(|| row_of(n)).flatten();
        let (_, linked, missing) = restore(&saved, &fewer).unwrap();
        assert_eq!(linked, vec![0]);
        assert_eq!(missing, vec!["Graph2".to_string(), "Graph2".to_string()]);
    }

    #[test]
    fn broken_or_foreign_files_are_errors_not_guesses() {
        assert!(parse("").is_err());
        assert!(parse("something else 1\npane 0\n").is_err());
        let v = parse("ordinate-layout 7\npane 0\n").unwrap_err();
        assert!(v.contains("unknown layout version"), "{v}");
        assert!(parse("ordinate-layout 1\nrow 0.5\npane 0\n").is_err());
        assert!(parse("ordinate-layout 1\nrow 1.5\npane 0\npane 0\n").is_err());
        assert!(parse("ordinate-layout 1\npane 0\npane 0\n").is_err());
        assert!(parse("ordinate-layout 1\nfocus 3\npane 0\n").is_err());
        assert!(parse("ordinate-layout 1\npane x\n").is_err());
        assert!(parse("ordinate-layout 1\npane 0\n  tab a\\q\n").is_err());
        let deep = format!("ordinate-layout 1\n{}", "row 0.5\n".repeat(100));
        assert!(parse(&deep).is_err());
        // Comments and blank lines are fine.
        let ok = parse("# saved by hand\nordinate-layout 1\n\npane 0\n  tab Graph1\n").unwrap();
        assert_eq!(ok.root, pane(&["Graph1"], 0));
    }
}
