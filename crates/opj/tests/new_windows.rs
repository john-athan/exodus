//! New workbooks and sheets (`docs/format/new-windows.md`), proved without Origin: add them to a
//! bounded sample of corpus files, write, read back, and compare with the model.
//!
//! Run under `tools/re/memcap.sh 8000`. Skips when the corpus is absent
//! (`EXODUS_REQUIRE_CORPUS=1` makes that a failure).

use exodus_model::{Cell, ColumnData, Designation, Folder, MISSING, Project, Window, WindowId};
use exodus_opj::{NewColumn, NewSheet, ProjectEdit, read_project, read_project_stored};
use std::path::PathBuf;

fn corpus() -> Option<Vec<PathBuf>> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("EXODUS_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        return None;
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        })
        .collect();
    v.sort();
    Some(v)
}

fn col(name: &str, d: Designation, data: ColumnData) -> NewColumn {
    NewColumn {
        name: name.into(),
        designation: d,
        data,
        long_name: format!("{name} long"),
        units: "mV".into(),
        comments: "a comment".into(),
        date: false,
        width: 0,
        hidden: false,
        sampling: None,
    }
}

fn sheet(name: &str) -> NewSheet {
    NewSheet {
        name: name.into(),
        columns: vec![
            col(
                "A",
                Designation::X,
                ColumnData::Numeric(vec![1.0, 2.0, 3.0, 4.5, MISSING]),
            ),
            col(
                "B",
                Designation::Y,
                ColumnData::Numeric(vec![10.0, 20.0, 30.0, 40.0, 50.0]),
            ),
            col(
                "C",
                Designation::Y,
                ColumnData::Text(vec![
                    "a".into(),
                    "bb".into(),
                    String::new(),
                    "d".into(),
                    "e".into(),
                ]),
            ),
            col(
                "D",
                Designation::Y,
                ColumnData::Mixed(vec![
                    Cell::Number(1.0),
                    Cell::Text("x".into()),
                    Cell::Empty,
                    Cell::Number(MISSING),
                    Cell::Number(5.0),
                ]),
            ),
        ],
    }
}

fn same(a: &ColumnData, b: &ColumnData) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

fn check_book(
    back: &exodus_model::Project,
    id: WindowId,
    name: &str,
    label: &str,
    sheets: &[NewSheet],
) -> Result<(), String> {
    let Some(Window::Workbook(b)) = back.root.window(id) else {
        return Err(format!("no workbook {id:?} back"));
    };
    if b.name != name || b.label != label || b.sheets.len() != sheets.len() {
        return Err(format!(
            "book is {:?} {:?} with {} sheets",
            b.name,
            b.label,
            b.sheets.len()
        ));
    }
    for (s, want) in b.sheets.iter().zip(sheets) {
        if s.name != want.name || s.columns.len() != want.columns.len() {
            return Err(format!(
                "sheet {:?} has {} columns",
                s.name,
                s.columns.len()
            ));
        }
        for (c, w) in s.columns.iter().zip(&want.columns) {
            if c.name != w.name
                || c.designation != w.designation
                || c.long_name != w.long_name
                || c.units != w.units
                || c.comments != w.comments
            {
                return Err(format!("column {:?} header differs", w.name));
            }
            // A numeric column may come back as Text & Numeric when the file has no numeric
            // column to copy; the values are the same either way.
            let ok = same(&c.data, &w.data)
                || matches!((&c.data, &w.data), (ColumnData::Mixed(m), ColumnData::Numeric(n))
                    if m.len() == n.len() && m.iter().zip(n).all(|(x, y)| matches!(x, Cell::Number(v) if v.to_bits() == y.to_bits() || (v.is_nan() && y.is_nan()))));
            // An `.opj` text column is Text & Numeric: it reads back as mixed cells.
            let ok = ok
                || matches!((&c.data, &w.data), (ColumnData::Mixed(m), ColumnData::Text(t))
                if m.len() == t.len() && m.iter().zip(t).all(|(x, y)| match x {
                    Cell::Text(v) => v == y,
                    Cell::Empty => y.is_empty(),
                    Cell::Number(_) => false,
                }));
            if !ok {
                return Err(format!("column {:?} data is {:?}", w.name, c.data));
            }
        }
    }
    Ok(())
}

/// `back` without the new window `id`, its later numbers moved down by one, is the project
/// the file held: every window, cell and plot.
fn rest_unchanged(bytes: &[u8], mut back: Project, id: WindowId) -> Result<(), String> {
    fn go(f: &mut Folder, new: WindowId) {
        let down = |i: WindowId| {
            if i.0 > new.0 { WindowId(i.0 - 1) } else { i }
        };
        f.windows.retain(|w| w.id() != new);
        for w in &mut f.windows {
            match w {
                Window::Workbook(b) => b.id = down(b.id),
                Window::Matrix(m) => m.id = down(m.id),
                Window::Note(n) => n.id = down(n.id),
                Window::Graph(g) => {
                    g.id = down(g.id);
                    g.refs_mut(&mut |r| r.book_id = down(r.book_id));
                }
            }
        }
        for s in &mut f.folders {
            go(s, new);
        }
    }
    go(&mut back.root, id);
    let before = read_project(bytes).map_err(|e| e.to_string())?.project;
    if format!("{:?}", before.root) == format!("{:?}", back.root) {
        Ok(())
    } else {
        Err("something beside the new window changed".into())
    }
}

/// Every corpus file that holds a book of datasets without a window takes a workbook (with a
/// sheet name of another length than the one it copies), and nothing else of it changes.
#[test]
fn a_workbook_beside_books_without_a_window() {
    let Some(files) = corpus() else { return };
    let (mut wrong, mut written, mut refused) = (Vec::new(), [0; 2], 0);
    let mut why: std::collections::BTreeMap<String, usize> = Default::default();
    for p in &files {
        if std::fs::metadata(p).is_ok_and(|m| m.len() > 8 << 20) {
            continue;
        }
        let bytes = std::fs::read(p).unwrap();
        let Ok(read) = read_project(&bytes) else {
            continue;
        };
        if !read
            .warnings
            .iter()
            .any(|w| w.message.contains("no window"))
        {
            continue;
        }
        let Ok(mut pe) = ProjectEdit::open(bytes.clone()) else {
            continue;
        };
        let book = vec![sheet("Parameters"), sheet("Sheet2")];
        match pe.add_workbook("NewBk", "My new book", &[], &book) {
            Err(e) => {
                refused += 1;
                *why.entry(e.to_string().chars().take(110).collect())
                    .or_insert(0) += 1;
            }
            Ok(id) => match pe.to_bytes() {
                Err(e) => wrong.push(format!("{}: to_bytes: {e}", p.display())),
                Ok(out) => {
                    let back = read_project(&out).unwrap().project;
                    let r = check_book(&back, id, "NewBk", "My new book", &book)
                        .and_then(|()| rest_unchanged(&bytes, back, id));
                    match r {
                        Ok(()) => {
                            written[usize::from(out.starts_with(b"CPYUA"))] += 1;
                        }
                        Err(e) => wrong.push(format!("{}: {e}", p.display())),
                    }
                }
            },
        }
    }
    eprintln!("{why:#?}");
    eprintln!(
        "loose: written {} opj, {} opju, refused {refused}, wrong {}",
        written[0],
        written[1],
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(written[0] > 0 && written[1] > 0, "nothing was written");
}

#[test]
fn new_windows_sample() {
    let Some(files) = corpus() else { return };
    let step = (files.len() / 40).max(1);
    let (mut wrong, mut written, mut refused) = (Vec::new(), 0, 0);
    let mut why: std::collections::BTreeMap<String, usize> = Default::default();
    for p in files.iter().step_by(step).take(60) {
        let bytes = std::fs::read(p).unwrap();
        let Ok(mut pe) = ProjectEdit::open(bytes.clone()) else {
            continue;
        };
        let book = vec![sheet("Sheet1"), sheet("Sheet2")];
        match pe.add_workbook("NewBk", "My new book", &[], &book) {
            Err(e) => {
                refused += 1;
                *why.entry(format!(
                    "book: {}",
                    e.to_string().chars().skip(40).take(60).collect::<String>()
                ))
                .or_insert(0) += 1;
            }
            Ok(id) => {
                // A second book and a sheet in the first new one are refused or equally right.
                let out = match pe.to_bytes() {
                    Ok(o) => o,
                    Err(e) => {
                        wrong.push(format!("{}: to_bytes: {e}", p.display()));
                        continue;
                    }
                };
                let back = read_project(&out).unwrap().project;
                match check_book(&back, id, "NewBk", "My new book", &book) {
                    Ok(()) => written += 1,
                    Err(e) => wrong.push(format!("{}: {e}", p.display())),
                }
                if let Err(e) = rest_unchanged(&bytes, back, id) {
                    wrong.push(format!("{}: {e}", p.display()));
                }
            }
        }
        // Into the first subfolder, when the file has one.
        let before = read_project(&bytes).unwrap().project;
        if let Some(f) = before.root.folders.first() {
            let mut pe = ProjectEdit::open(bytes.clone()).unwrap();
            let one = vec![sheet("Sheet1")];
            if let Ok(id) = pe.add_workbook("InFolder", "", std::slice::from_ref(&f.name), &one) {
                let out = match pe.to_bytes() {
                    Ok(o) => o,
                    Err(e) => {
                        wrong.push(format!("{}: folder to_bytes: {e}", p.display()));
                        continue;
                    }
                };
                let back = read_project(&out).unwrap().project;
                let there = back
                    .root
                    .folders
                    .first()
                    .is_some_and(|g| g.windows.iter().any(|w| w.id() == id));
                if there && check_book(&back, id, "InFolder", "", &one).is_ok() {
                    written += 1;
                } else {
                    wrong.push(format!("{}: not in folder {:?}", p.display(), f.name));
                }
            }
        }
        // A sheet in the first workbook of the file.
        let mut pe = ProjectEdit::open(bytes.clone()).unwrap();
        let before = read_project(&bytes).unwrap().project;
        let Some(Window::Workbook(first)) = before
            .root
            .all_windows()
            .into_iter()
            .find(|w| matches!(w, Window::Workbook(_)))
        else {
            continue;
        };
        let want = sheet("Sheet3");
        match pe.add_sheet(first.id, &want) {
            Err(e) => {
                refused += 1;
                *why.entry(format!(
                    "sheet: {}",
                    e.to_string().chars().skip(40).take(60).collect::<String>()
                ))
                .or_insert(0) += 1;
            }
            Ok(()) => match pe.to_bytes() {
                Err(e) => wrong.push(format!("{}: add_sheet to_bytes: {e}", p.display())),
                Ok(out) => {
                    let back = read_project(&out).unwrap().project;
                    match back.root.window(first.id) {
                        Some(Window::Workbook(b))
                            if b.sheets.len() == first.sheets.len() + 1
                                && b.sheets.last().is_some_and(|s| {
                                    s.name == "Sheet3" && s.columns.len() == 4
                                }) =>
                        {
                            written += 1;
                        }
                        _ => wrong.push(format!("{}: sheet missing back", p.display())),
                    }
                }
            },
        }
    }
    eprintln!("{why:#?}");
    eprintln!(
        "written {written}, refused {refused}, wrong {}",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(written > 0, "nothing was written");
}

/// A copied column keeps its sampling interval: without it a curve with no x column would be
/// drawn and fitted over row numbers after a save.
#[test]
fn a_new_column_keeps_its_sampling_interval() {
    let Some(files) = corpus() else { return };
    let mut seen = 0;
    for path in files.iter().filter(|p| {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        n.starts_with("23333679__") || n.starts_with("23820352__")
    }) {
        let bytes = std::fs::read(path).expect("read");
        let mut pe = ProjectEdit::open(bytes).expect("writer");
        let book = pe
            .original()
            .project
            .root
            .all_windows()
            .into_iter()
            .find_map(|w| match w {
                Window::Workbook(b) => Some(b.id),
                _ => None,
            });
        let Some(book) = book else { continue };
        let mut new = sheet("Sampled");
        new.columns[1].sampling = Some((5.0, 0.25));
        if pe.add_sheet(book, &new).is_err() {
            continue;
        }
        let out = pe.to_bytes().expect("save");
        let back = read_project_stored(&out).expect("reread").project;
        let found = back.root.all_windows().into_iter().any(|w| match w {
            Window::Workbook(b) => b.sheets.iter().any(|s| {
                s.name == "Sampled"
                    && s.columns[1].sampling == Some((5.0, 0.25))
                    && s.columns[0].sampling.is_none()
            }),
            _ => false,
        });
        assert!(found, "{}", path.display());
        seen += 1;
    }
    assert!(seen > 0, "no sampled file took a new sheet");
}

/// The interval also survives a column added to an existing sheet and a duplicated sheet.
#[test]
fn an_added_and_a_copied_column_keep_their_sampling() {
    let Some(files) = corpus() else { return };
    let (mut added, mut copied) = (0, 0);
    // Sampled columns are rare, and a sheet with drawn objects cannot be copied: look until
    // both ways were tried.
    for path in &files {
        if added > 0 && copied > 0 {
            break;
        }
        let bytes = std::fs::read(path).expect("read");
        let project = read_project_stored(&bytes).expect("parse").project;
        let sampled = project.root.all_windows().into_iter().find_map(|w| {
            let Window::Workbook(b) = w else { return None };
            b.sheets.iter().enumerate().find_map(|(i, s)| {
                let c = s.columns.iter().find(|c| c.sampling.is_some())?;
                Some((b.id, i, s.name.clone(), c.name.clone(), c.sampling))
            })
        });
        let Some((book, sheet_no, sheet, column, sampling)) = sampled else {
            continue;
        };
        let columns_of = |bytes: &[u8], sheet: &str| {
            let back = read_project_stored(bytes).expect("reread").project;
            back.root.all_windows().into_iter().find_map(|w| match w {
                Window::Workbook(b) if b.id == book => b
                    .sheets
                    .iter()
                    .find(|s| s.name == sheet)
                    .map(|s| s.columns.clone()),
                _ => None,
            })
        };

        let mut pe = ProjectEdit::open(bytes.clone()).expect("writer");
        let data = ColumnData::Numeric(vec![1.0, 2.0, 3.0]);
        let plain = pe.add_column(book, &sheet, "zzplain", Designation::Y, &data);
        let kept = pe.add_column(book, &sheet, "zzkept", Designation::Y, &data);
        if let (Ok(_), Ok(kept)) = (plain, kept) {
            pe.set_new_column_sampling(&kept, (5.0, 0.25))
                .expect("sampling");
            let out = pe.to_bytes().expect("save");
            let columns = columns_of(&out, &sheet).expect("the sheet");
            let of = |name: &str| {
                columns
                    .iter()
                    .find(|c| c.name == name)
                    .expect("new")
                    .sampling
            };
            assert_eq!(of("zzkept"), Some((5.0, 0.25)), "{}", path.display());
            assert_eq!(of("zzplain"), None, "{}", path.display());
            added += 1;
        }

        let op = exodus_opj::TreeEdit::DuplicateSheet {
            book,
            sheet: sheet_no,
        };
        let applied = exodus_opj::apply_tree_edit(bytes, &op);
        if let Ok(applied) = applied {
            let back = read_project_stored(&applied.bytes).expect("reread").project;
            let found = back.root.all_windows().into_iter().any(|w| {
                matches!(w, Window::Workbook(b) if b.id == book
                    && b.sheets.iter().filter(|s| s.columns.iter()
                        .any(|c| c.name == column && c.sampling == sampling)).count() >= 2)
            });
            assert!(found, "{}", path.display());
            copied += 1;
        }
    }
    assert!(added > 0 && copied > 0, "added {added}, copied {copied}");
}
