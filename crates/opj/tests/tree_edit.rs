//! Structural changes over the corpus: each one is written, read back and checked, or refused.
//! Run with `--release`; `EXODUS_CORPUS` names the folder.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use exodus_model::{Project, Window, WindowId};
use exodus_opj::{TreeEdit, apply_tree_edit, read_project};

/// The cells of every sheet by book and sheet name.
fn cells(p: &Project) -> BTreeMap<String, Vec<String>> {
    // Windows in different folders may share a name.
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for w in p.root.all_windows() {
        if let Window::Workbook(b) = w {
            for (i, s) in b.sheets.iter().enumerate() {
                let data: Vec<_> = s.columns.iter().map(|c| (&c.name, &c.data)).collect();
                out.entry(format!("{}/{i}", b.name))
                    .or_default()
                    .push(format!("{data:?}"));
            }
        }
    }
    out
}

/// The changes tried on one file, by name.
fn ops(p: &Project) -> Vec<(&'static str, Vec<TreeEdit>)> {
    let all = p.root.all_windows();
    let book = all.iter().find_map(|w| match w {
        Window::Workbook(b) => Some(b),
        _ => None,
    });
    let graph = all.iter().rev().find_map(|w| match w {
        Window::Graph(g) => Some(g.id),
        _ => None,
    });
    let note = all.iter().find_map(|w| match w {
        Window::Note(n) => Some(n.id),
        _ => None,
    });
    let mut out: Vec<(&'static str, Vec<TreeEdit>)> = Vec::new();
    let new = |name: &str| TreeEdit::NewFolder {
        parent: Vec::new(),
        name: name.into(),
    };
    let n = p.root.folders.len();
    if let Some(b) = book {
        let id = b.id;
        out.push((
            "long name",
            vec![TreeEdit::LongName {
                id,
                long: "Renamed by the test".into(),
            }],
        ));
        out.push((
            "short name (book)",
            vec![TreeEdit::ShortName {
                id,
                name: "Zzrenamed".into(),
            }],
        ));
        out.push((
            "sheet name",
            vec![TreeEdit::SheetName {
                book: id,
                sheet: 0,
                name: "Zzsheet".into(),
            }],
        ));
        out.push((
            "move window",
            vec![new("Zz target"), TreeEdit::MoveWindow { id, to: vec![n] }],
        ));
        out.push(("duplicate book", vec![TreeEdit::DuplicateBook { id }]));
        out.push((
            "duplicate sheet",
            vec![TreeEdit::DuplicateSheet { book: id, sheet: 0 }],
        ));
    }
    if let Some(id) = graph {
        out.push((
            "short name (graph)",
            vec![TreeEdit::ShortName {
                id,
                name: "Zzgraph".into(),
            }],
        ));
        out.push(("delete graph", vec![TreeEdit::DeleteWindow { id }]));
        out.push(("duplicate graph", vec![TreeEdit::DuplicateGraph { id }]));
    }
    // The first workbook that can be deleted, if any: each try is one op.
    let books: Vec<WindowId> = all
        .iter()
        .filter_map(|w| match w {
            Window::Workbook(b) => Some(b.id),
            _ => None,
        })
        .collect();
    if !books.is_empty() {
        out.push((
            "delete book",
            books
                .iter()
                .map(|&id| TreeEdit::DeleteWindow { id })
                .collect(),
        ));
    }
    if let Some((b, k)) = all.iter().find_map(|w| match w {
        Window::Workbook(b) if b.sheets.len() > 1 => Some((b.id, b.sheets.len())),
        _ => None,
    }) {
        out.push((
            "delete sheet",
            (0..k)
                .rev()
                .map(|sheet| TreeEdit::DeleteSheet { book: b, sheet })
                .collect(),
        ));
    }
    // Books that graphs plot, each with those graphs.
    let plotters = |book: WindowId| -> Vec<WindowId> {
        all.iter()
            .filter_map(|w| match w {
                Window::Graph(g) => {
                    let mut hit = false;
                    g.clone().refs_mut(&mut |r| hit |= r.book_id == book);
                    hit.then_some(g.id)
                }
                _ => None,
            })
            .collect()
    };
    let with: Vec<TreeEdit> = books
        .iter()
        .filter_map(|&id| {
            let graphs = plotters(id);
            (!graphs.is_empty()).then(|| TreeEdit::DeleteWithGraphs {
                graphs,
                target: Box::new(TreeEdit::DeleteWindow { id }),
            })
        })
        .collect();
    if !with.is_empty() {
        out.push(("delete book with graphs", with));
    }
    // Column formulas: a book or sheet they name keeps its name; copies keep them.
    let books_of = || {
        all.iter().filter_map(|w| match w {
            Window::Workbook(b) => Some(b),
            _ => None,
        })
    };
    let formulas: Vec<String> = books_of()
        .flat_map(|b| &b.sheets)
        .flat_map(|s| &s.columns)
        .filter_map(|c| c.formula.as_ref().map(|f| f.stored().to_lowercase()))
        .collect();
    if let Some(b) = books_of().find(|b| {
        let named = format!("[{}]", b.name.to_lowercase());
        formulas.iter().any(|f| f.contains(&named))
    }) {
        out.push((
            "short name, in a formula",
            vec![TreeEdit::ShortName {
                id: b.id,
                name: "Zzshort".into(),
            }],
        ));
    }
    if let Some(b) = books_of().find(|b| {
        b.sheets
            .iter()
            .any(|s| s.columns.iter().any(|c| c.formula.is_some()))
    }) {
        out.push((
            "duplicate with formulas",
            vec![TreeEdit::DuplicateBook { id: b.id }],
        ));
    }
    if n > 0 {
        out.push((
            "folder name",
            vec![TreeEdit::FolderName {
                path: vec![0],
                name: "Zz folder".into(),
            }],
        ));
    }
    out.push(("new folder", vec![new("Zz new")]));
    out.push((
        "move and delete folder",
        vec![
            new("Zz a"),
            new("Zz b"),
            TreeEdit::MoveFolder {
                path: vec![n + 1],
                to: vec![n],
            },
            TreeEdit::DeleteFolder { path: vec![n, 0] },
        ],
    ));
    if let Some(id) = note {
        out.push((
            "note text",
            vec![TreeEdit::NoteText {
                id,
                text: "one\ntwo".into(),
            }],
        ));
        out.push(("delete note", vec![TreeEdit::DeleteWindow { id }]));
        out.push((
            "new note",
            vec![TreeEdit::NewNote {
                folder: Vec::new(),
                name: "Zznote".into(),
                text: "made here".into(),
            }],
        ));
    }
    out.push((
        "new workbook",
        vec![TreeEdit::NewBook { folder: Vec::new() }],
    ));
    out
}

/// What the change must have done, checked on the file read back.
fn check(before: &Project, after: &Project, op: &TreeEdit) -> Result<(), String> {
    let (old, new) = (cells(before), cells(after));
    let names = |p: &Project| -> Vec<String> {
        let mut v: Vec<String> = p
            .root
            .all_windows()
            .iter()
            .map(|w| w.name().to_string())
            .collect();
        v.sort();
        v
    };
    // Every sheet that was not renamed, deleted or added holds the same cells.
    let op_target = match op {
        TreeEdit::DeleteWithGraphs { target, .. } => target,
        _ => op,
    };
    let touched = |k: &str| match op_target {
        TreeEdit::ShortName { id, .. } | TreeEdit::DeleteWindow { id } => before
            .root
            .window(*id)
            .is_some_and(|w| k.rsplit_once('/').is_some_and(|x| x.0 == w.name())),
        TreeEdit::DeleteSheet { book, .. } => before
            .root
            .window(*book)
            .is_some_and(|w| k.rsplit_once('/').is_some_and(|x| x.0 == w.name())),
        _ => false,
    };
    for (k, v) in &old {
        let now = new.get(k);
        if !touched(k) && !v.iter().all(|x| now.is_some_and(|n| n.contains(x))) {
            return Err(format!("cells of {k} changed"));
        }
    }
    let (a, b) = (names(before).len(), names(after).len());
    let want = match op {
        TreeEdit::DeleteWindow { .. } => a - 1,
        TreeEdit::DeleteWithGraphs { graphs, .. } => a - 1 - graphs.len(),
        TreeEdit::NewBook { .. }
        | TreeEdit::DuplicateBook { .. }
        | TreeEdit::DuplicateGraph { .. }
        | TreeEdit::NewNote { .. } => a + 1,
        _ => a,
    };
    if b != want {
        return Err(format!("{b} windows, expected {want}"));
    }
    let formulas = |p: &Project| -> Vec<String> {
        let mut v: Vec<String> = p
            .root
            .all_windows()
            .iter()
            .filter_map(|w| match w {
                Window::Workbook(b) => Some(b),
                _ => None,
            })
            .flat_map(|b| &b.sheets)
            .flat_map(|s| &s.columns)
            .filter_map(|c| c.formula.as_ref().map(|f| f.stored()))
            .collect();
        v.sort();
        v
    };
    match op {
        TreeEdit::DuplicateBook { id } => {
            let own = |p: &Project, id: WindowId| match p.root.window(id) {
                Some(Window::Workbook(b)) => b
                    .sheets
                    .iter()
                    .flat_map(|s| &s.columns)
                    .filter(|c| c.formula.is_some())
                    .count(),
                _ => 0,
            };
            let want = formulas(before).len() + own(before, *id);
            let got = formulas(after).len();
            if got == want {
                Ok(())
            } else {
                Err(format!("{got} column formulas, expected {want}"))
            }
        }
        TreeEdit::ShortName { id, .. }
            if before.root.window(*id).is_some_and(|w| {
                let named = format!("[{}]", w.name().to_lowercase());
                formulas(after)
                    .iter()
                    .any(|f| f.to_lowercase().contains(&named))
            }) =>
        {
            Err("a column formula still names the old short name".into())
        }
        TreeEdit::ShortName { name, .. } if !names(after).contains(name) => {
            Err("the new name is not there".into())
        }
        TreeEdit::LongName { id, long } => match after.root.window(*id) {
            Some(Window::Workbook(b)) if b.label.starts_with(long.as_str()) => Ok(()),
            _ => Err("the long name is not there".into()),
        },
        _ => Ok(()),
    }
}

/// A refusal with the names taken out, so that the same reason counts once.
fn reason(e: &str) -> String {
    for (key, short) in [
        ("is named inside", "old name is used inside the file"),
        (" plot", "graphs plot it"),
        ("refers to", "something refers to it by name"),
        (
            "read back as intended",
            "read back differs, nothing written",
        ),
        ("is not empty", "folder not empty"),
        ("exists already", "name taken"),
        ("only sheet", "only sheet"),
        ("only window", "only window"),
    ] {
        if e.contains(key) {
            return short.to_string();
        }
    }
    e.chars().take(150).collect()
}

/// What one file gave.
#[derive(Default)]
struct Tally {
    /// (operation, format) -> (written, refused, wrong)
    count: BTreeMap<(&'static str, &'static str), (usize, usize, usize)>,
    reasons: BTreeMap<(&'static str, String), usize>,
    wrong: Vec<String>,
    example: Vec<String>,
}

/// Every change on one file. A file above 6 MB waits for the other large ones, for memory.
fn one_file(path: &Path, only: Option<&str>, large: &Mutex<()>) -> Tally {
    let mut t = Tally::default();
    let file = path.file_name().unwrap().to_string_lossy().into_owned();
    if only.is_some_and(|o| !file.contains(o)) {
        return t;
    }
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    let _alone = (size > 6 << 20).then(|| large.lock().unwrap_or_else(|e| e.into_inner()));
    let bytes = std::fs::read(path).expect("read");
    if bytes.len() > 80 << 20 {
        return t;
    }
    let Ok(read) = read_project(&bytes) else {
        return t;
    };
    let format = if bytes.starts_with(b"CPYUA") {
        "opju"
    } else {
        "opj"
    };
    for (name, chain) in ops(&read.project) {
        let c = t.count.entry((name, format)).or_default();
        // Delete book and delete sheet try each candidate until one is written.
        let tries: Vec<Vec<TreeEdit>> = if name.starts_with("delete ") {
            chain.iter().take(8).map(|o| vec![o.clone()]).collect()
        } else {
            vec![chain]
        };
        let mut refusal = None;
        let mut done = false;
        for chain in tries {
            let mut now = bytes.clone();
            let mut ok = true;
            for op in &chain {
                let before = read_project(&now).expect("read").project;
                match apply_tree_edit(now.clone(), op) {
                    Ok(a) => {
                        let after = read_project(&a.bytes).map_err(|e| e.to_string());
                        let res = after.and_then(|r| check(&before, &r.project, op));
                        if let Err(e) = res {
                            c.2 += 1;
                            t.wrong.push(format!("{file}: {name}: {e}"));
                        }
                        now = a.bytes;
                    }
                    Err(e) => {
                        let e = e.to_string();
                        refusal = Some(e);
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                done = true;
                break;
            }
        }
        if done {
            if name == "delete book with graphs" {
                t.example.push(file.clone());
            }
            c.0 += 1;
        } else if let Some(e) = refusal {
            c.1 += 1;
            *t.reasons.entry((name, reason(&e))).or_default() += 1;
        }
    }
    t
}

#[test]
fn structural_changes_over_the_corpus() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
        assert!(std::env::var_os("EXODUS_REQUIRE_CORPUS").is_none());
        return;
    };
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("corpus")
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        })
        .collect();
    files.sort();
    let only = std::env::var("TREE_EDIT_ONLY").ok();
    // (operation, format) -> (written, refused, wrong)
    let mut count: BTreeMap<(&str, &str), (usize, usize, usize)> = BTreeMap::new();
    let mut reasons: BTreeMap<(&str, String), (usize, String)> = BTreeMap::new();
    let mut wrong = Vec::new();
    let mut example = Vec::new();
    // Four workers take the files in turn; the results are added up in the order of the files.
    let (next, large) = (AtomicUsize::new(0), Mutex::new(()));
    let mut done: Vec<(usize, Tally)> = std::thread::scope(|s| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = files.get(i) else {
                    return mine;
                };
                mine.push((i, one_file(path, only.as_deref(), &large)));
            }
        };
        let workers: Vec<_> = (0..4).map(|_| s.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a worker"))
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    assert_eq!(done.len(), files.len(), "every file was taken once");
    for (i, t) in done {
        let file = files[i].file_name().unwrap().to_string_lossy();
        for (k, v) in t.count {
            let c = count.entry(k).or_default();
            *c = (c.0 + v.0, c.1 + v.1, c.2 + v.2);
        }
        for (k, n) in t.reasons {
            let r = reasons.entry(k).or_default();
            *r = (r.0 + n, file.to_string());
        }
        wrong.extend(t.wrong);
        example.extend(t.example);
    }
    println!("operation                format  written refused wrong");
    for ((op, f), (w, r, x)) in &count {
        println!("{op:<24} {f:<6} {w:>8} {r:>7} {x:>5}");
    }
    for ((op, why), (n, example)) in &reasons {
        if *n > 1 || only.is_some() {
            println!("refused {op}: {n} x {why}   (e.g. {example})");
        }
    }
    println!(
        "deleted with graphs in: {:?}",
        &example[..example.len().min(12)]
    );
    for w in wrong.iter().take(60) {
        println!("WRONG {w}");
    }
    assert_eq!(wrong.len(), 0, "wrong results");
}
