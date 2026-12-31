//! The write path (`ProjectEdit`), proved without Origin: see `docs/saving.md`.
//!
//! * a: every corpus file, opened and written with no edit, is the same bytes;
//! * b: edits written and read back give the edited project, every other column unchanged
//!   and the same warnings (checked here independently of the writer's own verification);
//! * c: the encoders reproduce Origin's bytes (blobs, checksums, token records);
//! * e: crafted edge cases.
//!
//! Corpus tests skip when the corpus is absent; `EXODUS_REQUIRE_CORPUS=1` makes them fail.
//! Run them under `tools/re/memcap.sh 4096`.

use exodus_model::{
    Cell, Column, ColumnData, ColumnRef, Designation, Folder, MISSING, Project, Window,
};
use exodus_opj::blob::{self, Layout, Stored};
use exodus_opj::{Opju, ProjectEdit, encode, read_project};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn corpus_files() -> Option<Vec<PathBuf>> {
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
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
        return None;
    };
    let mut v = Vec::new();
    for d in [dir.clone(), dir.join("reader-tests")] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                }) {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    Some(v)
}

fn columns(f: &Folder, out: &mut Vec<(ColumnRef, Column)>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            for s in &b.sheets {
                for c in &s.columns {
                    out.push((
                        ColumnRef {
                            book: b.name.clone(),
                            book_id: b.id,
                            sheet: s.name.clone(),
                            column: c.name.clone(),
                        },
                        c.clone(),
                    ));
                }
            }
        }
    }
    for s in &f.folders {
        columns(s, out);
    }
}

/// The names of the graphs with a plot of one of `books`.
fn graphs_showing(f: &Folder, books: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for w in &f.windows {
        if let Window::Graph(g) = w {
            let shows = g.layers.iter().flat_map(|l| &l.plots).any(|p| {
                [
                    Some(&p.y),
                    p.x.as_ref(),
                    p.y_error.as_ref(),
                    p.x_error.as_ref(),
                ]
                .into_iter()
                .flatten()
                .any(|r| books.contains(&r.book))
            });
            if shows {
                out.push(g.name.clone());
            }
        }
    }
    for s in &f.folders {
        out.extend(graphs_showing(s, books));
    }
    out
}

fn all_columns(p: &Project) -> Vec<(ColumnRef, Column)> {
    let mut v = Vec::new();
    columns(&p.root, &mut v);
    v
}

/// A cell as the model holds it: a number (Origin's missing value is one), a text, or an empty
/// cell (an empty text is one). The missing value and an empty cell differ (`docs/saving.md`).
#[derive(Debug, PartialEq)]
enum C<'a> {
    N(u64),
    T(&'a str),
    Empty,
}

fn cell(d: &ColumnData, i: usize) -> C<'_> {
    let len = match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    };
    if i >= len {
        return C::Empty;
    }
    match d {
        ColumnData::Numeric(v) => C::N(v[i].to_bits()),
        ColumnData::Text(v) if v[i].is_empty() => C::Empty,
        ColumnData::Text(v) => C::T(&v[i]),
        // A mixed column keeps the empty cell, the empty text and the missing value apart.
        ColumnData::Mixed(v) => match &v[i] {
            Cell::Number(x) => C::N(x.to_bits()),
            Cell::Text(s) => C::T(s),
            Cell::Empty => C::Empty,
        },
    }
}

fn len(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

/// Row `i` is the same cell in both. A column of numbers only has no empty cell and a column
/// of texts only no missing value: there the two stand for each other. In mixed columns they
/// never do.
fn same_at(a: &ColumnData, b: &ColumnData, i: usize) -> bool {
    let (x, y) = (cell(a, i), cell(b, i));
    let blank = |c: &C<'_>| *c == C::Empty || *c == C::T("") || *c == C::N(MISSING.to_bits());
    let pure = |d: &ColumnData| !matches!(d, ColumnData::Mixed(_));
    x == y || (pure(a) || pure(b)) && blank(&x) && blank(&y)
}

fn same(a: &ColumnData, b: &ColumnData) -> bool {
    len(a) == len(b) && (0..len(a)).all(|i| same_at(a, b, i))
}

fn to_cells(d: &ColumnData) -> Vec<Cell> {
    (0..len(d))
        .map(|i| match cell(d, i) {
            C::N(b) => Cell::Number(f64::from_bits(b)),
            C::T(s) => Cell::Text(s.to_string()),
            C::Empty => Cell::Empty,
        })
        .collect()
}

/// What an edit is expected to do to the columns of the project.
enum Expect {
    /// This column holds these cells now, with these attributes.
    Column(ColumnRef, Column),
    /// This column is gone.
    Gone(ColumnRef),
}

/// Reads `out` back and checks it against the project before the edit (read from
/// `before_bytes`) and what the edit was meant to do. Returns a description of the first
/// difference. A cell the file stores as a cell formula or link is compared by its stored
/// text, which must be as before: Origin computes its value on open, from cells the edit may
/// have changed (`docs/saving.md`).
fn check(
    before_bytes: &[u8],
    before: &Project,
    out: &[u8],
    expect: &[Expect],
    warnings_before: &[(String, String)],
) -> Result<(), String> {
    let got = read_project(out).map_err(|e| format!("does not read back: {e}"))?;
    // The stored texts, read only when a difference needs them.
    // The stored texts, read once a difference needs them.
    let mut stored: Option<(BTreeMap<String, Column>, BTreeMap<String, Column>)> = None;
    let read_stored = |b: &[u8]| -> Result<BTreeMap<String, Column>, String> {
        let p = exodus_opj::read_project_stored(b)
            .map_err(|e| format!("does not read back unevaluated: {e}"))?
            .project;
        Ok(all_columns(&p)
            .into_iter()
            .map(|(r, c)| (format!("{r:?}"), c))
            .collect())
    };
    let mut want: BTreeMap<String, Option<Column>> = all_columns(before)
        .into_iter()
        .map(|(r, c)| (format!("{r:?}"), Some(c)))
        .collect();
    let mut edited_books = Vec::new();
    for e in expect {
        match e {
            Expect::Column(r, c) => {
                want.insert(format!("{r:?}"), Some(c.clone()));
                edited_books.push(r.book.clone());
            }
            Expect::Gone(r) => {
                want.insert(format!("{r:?}"), None);
                edited_books.push(r.book.clone());
            }
        }
    }
    let have: BTreeMap<String, Column> = all_columns(&got.project)
        .into_iter()
        .map(|(r, c)| (format!("{r:?}"), c))
        .collect();
    for (k, w) in &want {
        match (w, have.get(k)) {
            (None, None) => {}
            (None, Some(_)) => return Err(format!("{k} is still there")),
            (Some(_), None) => return Err(format!("{k} is gone")),
            (Some(w), Some(h)) => {
                if !same(&w.data, &h.data) {
                    let n = len(&w.data).max(len(&h.data));
                    if stored.is_none() {
                        stored = Some((read_stored(before_bytes)?, read_stored(out)?));
                    }
                    let (sa, sb) = stored.as_ref().expect("read");
                    let formula = |i: usize| {
                        let text = |m: &BTreeMap<String, Column>| match m.get(k).map(|c| &c.data) {
                            Some(ColumnData::Text(v)) => v.get(i).cloned(),
                            Some(ColumnData::Mixed(v)) => match v.get(i) {
                                Some(Cell::Text(t)) => Some(t.clone()),
                                _ => None,
                            },
                            _ => None,
                        };
                        let a = text(sa);
                        a.as_ref()
                            .is_some_and(|t| t.starts_with('=') || t.starts_with("cell://"))
                            && a == text(sb)
                            && len(&w.data) == len(&h.data)
                    };
                    let i = (0..n)
                        .find(|&i| !same_at(&w.data, &h.data, i) && !formula(i))
                        .unwrap_or(n);
                    if i < n {
                        return Err(format!(
                            "{k}: row {i} is {:?}, want {:?} ({} rows, want {})",
                            cell(&h.data, i),
                            cell(&w.data, i),
                            len(&h.data),
                            len(&w.data)
                        ));
                    }
                }
                if (&w.name, &w.long_name, &w.units, &w.comments, w.designation)
                    != (&h.name, &h.long_name, &h.units, &h.comments, h.designation)
                {
                    return Err(format!(
                        "{k}: attributes {:?} want {:?}",
                        (&h.long_name, &h.units, &h.comments, h.designation),
                        (&w.long_name, &w.units, &w.comments, w.designation)
                    ));
                }
            }
        }
    }
    if let Some(k) = have.keys().find(|k| !want.contains_key(*k)) {
        return Err(format!("{k} appeared"));
    }
    // An edited book's warnings, and its datasets' (`Book1_G`), may change with the edit; so
    // may those of a graph plotting it: its point labels show the edited cells.
    let showing = graphs_showing(&before.root, &edited_books);
    let of_edited = |s: &str| {
        edited_books.iter().any(|b| b == s)
            || showing.iter().any(|g| g == s)
            || s.rsplit_once('_')
                .is_some_and(|(b, _)| edited_books.iter().any(|e| e == b))
    };
    // What a table on a graph lacks follows the workbook it shows.
    let of_edited_table = |m: &str| {
        edited_books
            .iter()
            .any(|b| m.starts_with(&format!("table {b:?} ")))
    };
    // What the cells make a graph say follows the edit; the writer's own check compares it
    // with the edited project.
    let old_data = exodus_opj::data_findings(before);
    let new_data = exodus_opj::data_findings(&got.project);
    let mut a: Vec<_> = warnings_before
        .iter()
        .filter(|w| !old_data.contains(w))
        .filter(|(s, m)| !of_edited(s) && !of_edited_table(m))
        .cloned()
        .collect();
    let mut b: Vec<_> = got
        .warnings
        .iter()
        .filter(|w| !of_edited(&w.subject) && !of_edited_table(&w.message))
        .map(|w| (w.subject.clone(), w.message.clone()))
        .filter(|w| !new_data.contains(w))
        .collect();
    a.sort();
    b.sort();
    if a != b {
        let extra = b
            .iter()
            .find(|x| !a.contains(x))
            .or_else(|| a.iter().find(|x| !b.contains(x)));
        return Err(format!("warnings differ ({extra:?})"));
    }
    Ok(())
}

/// Proof a: no edit, same bytes.
#[test]
fn every_corpus_file_writes_back_unchanged() {
    let Some(files) = corpus_files() else { return };
    let mut n = 0;
    let mut refused = Vec::new();
    for p in &files {
        let b = std::fs::read(p).unwrap();
        match ProjectEdit::open(b.clone()) {
            Ok(e) => {
                let out = e
                    .to_bytes()
                    .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                assert!(out == b, "{} changed without an edit", p.display());
                n += 1;
            }
            Err(e) => refused.push(format!("{}: {e}", p.display())),
        }
    }
    eprintln!(
        "written back unchanged: {n} of {}; not opened for editing: {}",
        files.len(),
        refused.len()
    );
    for r in &refused {
        eprintln!("  {r}");
    }
    assert!(n > 0);
}

type EditFn =
    fn(&mut ProjectEdit, &Project, &ColumnRef, &Column) -> Result<Vec<Expect>, exodus_opj::Error>;

/// Every column of the sheet `r` is in, with the cells `f` makes of its cells.
/// (A book may hold two sheets of one name: the one that holds `r` is meant.)
fn sheet_expect(p: &Project, r: &ColumnRef, f: impl Fn(Vec<Cell>) -> Vec<Cell>) -> Vec<Expect> {
    fn sheet<'a>(f: &'a Folder, r: &ColumnRef) -> Option<&'a [Column]> {
        for w in &f.windows {
            if let Window::Workbook(b) = w
                && r.points_into(b.id, &b.name)
                && let Some(s) = b
                    .sheets
                    .iter()
                    .find(|s| s.name == r.sheet && s.columns.iter().any(|c| c.name == r.column))
            {
                return Some(&s.columns);
            }
        }
        f.folders.iter().find_map(|s| sheet(s, r))
    }
    sheet(&p.root, r)
        .unwrap_or_default()
        .iter()
        .map(|c| {
            (
                ColumnRef {
                    column: c.name.clone(),
                    ..r.clone()
                },
                c.clone(),
            )
        })
        .map(|(x, c)| {
            let data = ColumnData::Mixed(f(to_cells(&c.data)));
            Expect::Column(x, Column { data, ..c })
        })
        .collect()
}

fn edits() -> Vec<(&'static str, EditFn)> {
    vec![
        ("change one cell", |e, _, r, c| {
            let mut cells = to_cells(&c.data);
            if cells.is_empty() {
                cells.push(Cell::Empty);
            }
            cells[0] = Cell::Number(42.5);
            let d = ColumnData::Mixed(cells);
            e.set_values(r, &d)?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    data: d,
                    ..c.clone()
                },
            )])
        }),
        ("grow by 3 rows with a missing value", |e, _, r, c| {
            let mut cells = to_cells(&c.data);
            cells.extend([
                Cell::Number(1.0),
                Cell::Number(MISSING),
                Cell::Number(-3.25e-7),
            ]);
            let d = ColumnData::Mixed(cells);
            e.set_values(r, &d)?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    data: d,
                    ..c.clone()
                },
            )])
        }),
        ("shrink by one row", |e, _, r, c| {
            let mut cells = to_cells(&c.data);
            cells.pop();
            let d = ColumnData::Mixed(cells);
            e.set_values(r, &d)?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    data: d,
                    ..c.clone()
                },
            )])
        }),
        ("set texts", |e, _, r, c| {
            let d = ColumnData::Mixed(vec![
                Cell::Text("Grüße".into()),
                Cell::Number(2.0),
                Cell::Empty,
                Cell::Text("x".repeat(300)),
            ]);
            e.set_values(r, &d)?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    data: d,
                    ..c.clone()
                },
            )])
        }),
        ("designation", |e, _, r, c| {
            let d = if c.designation == Designation::X {
                Designation::Disregard
            } else {
                Designation::X
            };
            e.set_designation(r, d)?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    designation: d,
                    ..c.clone()
                },
            )])
        }),
        ("label", |e, _, r, c| {
            e.set_label(r, Some("Temperatur ä"), Some("°C"), Some("aus Lauf 3"))?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    long_name: "Temperatur ä".into(),
                    units: "°C".into(),
                    comments: "aus Lauf 3".into(),
                    ..c.clone()
                },
            )])
        }),
        ("label beyond Windows-1252", |e, _, r, c| {
            e.set_label(r, Some("Wellenlänge λ"), Some("nm"), None)?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    long_name: "Wellenlänge λ".into(),
                    units: "nm".into(),
                    ..c.clone()
                },
            )])
        }),
        ("clear label", |e, _, r, c| {
            e.set_label(r, Some(""), Some(""), Some(""))?;
            Ok(vec![Expect::Column(
                r.clone(),
                Column {
                    long_name: String::new(),
                    units: String::new(),
                    comments: String::new(),
                    ..c.clone()
                },
            )])
        }),
        ("insert 2 rows at 1", |e, p, r, _| {
            if !e.has_column_record(r) {
                return Err(exodus_opj::Error::new(
                    0,
                    exodus_opj::ErrorKind::Edit("no column record".into()),
                ));
            }
            e.insert_rows(r.book_id, &r.sheet, 1, 2)?;
            Ok(sheet_expect(p, r, |mut v| {
                if !v.is_empty() {
                    v.splice(1..1, [Cell::Empty, Cell::Empty]);
                }
                v
            }))
        }),
        ("delete row 0", |e, p, r, _| {
            if !e.has_column_record(r) {
                return Err(exodus_opj::Error::new(
                    0,
                    exodus_opj::ErrorKind::Edit("no column record".into()),
                ));
            }
            e.delete_rows(r.book_id, &r.sheet, 0, 1)?;
            Ok(sheet_expect(p, r, |mut v| {
                if !v.is_empty() {
                    v.remove(0);
                }
                v
            }))
        }),
        ("add a column", |e, _, r, _| {
            let d = ColumnData::Numeric(vec![1.0, 2.0, MISSING, 4.5]);
            let nr = e.add_column(r.book_id, &r.sheet, "ZZ", Designation::Y, &d)?;
            Ok(vec![Expect::Column(
                nr,
                Column {
                    name: "ZZ".into(),
                    data: d,
                    ..Column::default()
                },
            )])
        }),
        ("delete the column", |e, _, r, _| {
            e.delete_column(r)?;
            Ok(vec![Expect::Gone(r.clone())])
        }),
    ]
}

/// Proof b over the corpus: each edit on the first column of every file, and on the column of
/// the file's last dataset.
#[test]
fn corpus_edits_read_back_as_edited() {
    let Some(files) = corpus_files() else { return };
    // Every file in a release build (`cargo test --release`, the proof); every eighth in a
    // debug build, where the full run takes too long for `tools/validate.sh`.
    let step = if cfg!(debug_assertions) { 8 } else { 1 };
    if step > 1 {
        eprintln!("debug build: every {step}th corpus file (all of them with --release)");
    }
    let files: Vec<_> = files.into_iter().step_by(step).collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures = Vec::new();
    let names = edits();
    for p in &files {
        let b = std::fs::read(p).unwrap();
        let Ok(probe) = ProjectEdit::open(b.clone()) else {
            continue;
        };
        let before = probe.project().clone();
        let warnings: Vec<(String, String)> = probe
            .original()
            .warnings
            .iter()
            .map(|w| (w.subject.clone(), w.message.clone()))
            .collect();
        let cols = all_columns(&before);
        let mut targets = Vec::new();
        if let Some(first) = cols.first() {
            targets.push(first.clone());
        }
        if let Some(last) = cols.last()
            && cols.len() > 1
        {
            targets.push(last.clone());
        }
        for (r, c) in &targets {
            for (name, f) in &names {
                let mut e = ProjectEdit::open(b.clone()).unwrap();
                let expect = match f(&mut e, &before, r, c) {
                    Ok(x) => x,
                    Err(err) => {
                        *counts
                            .entry(format!("{name}: refused up front"))
                            .or_default() += 1;
                        *counts
                            .entry(format!("  why: {}", reason(&err.to_string())))
                            .or_default() += 1;
                        continue;
                    }
                };
                match e.to_bytes() {
                    Ok(out) => match check(&b, &before, &out, &expect, &warnings) {
                        Ok(()) => {
                            *counts
                                .entry(format!("{name}: written and read back"))
                                .or_default() += 1
                        }
                        Err(m) => failures.push(format!("{}: {name} on {r:?}: {m}", p.display())),
                    },
                    Err(err) => {
                        let m = err.to_string();
                        if m.contains("verification failed") {
                            failures.push(format!("{}: {name} on {r:?}: {m}", p.display()));
                        } else {
                            *counts
                                .entry(format!("{name}: refused at write"))
                                .or_default() += 1;
                            *counts.entry(format!("  why: {}", reason(&m))).or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    for (k, v) in &counts {
        eprintln!("{v:>6}  {k}");
    }
    for f in failures.iter().take(40) {
        eprintln!("FAIL {f}");
    }
    assert!(
        failures.is_empty(),
        "{} edits did not read back as edited",
        failures.len()
    );
}

/// Deleting a column that a heatmap of cells reads is refused before anything is written: the
/// file would keep a heatmap of a column that is gone.
#[test]
fn a_heatmap_column_is_not_deleted() {
    let Some(files) = corpus_files() else { return };
    let mut tried = 0;
    for p in files.iter().filter(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("20121878__Fig 4"))
    }) {
        let mut e = ProjectEdit::open(std::fs::read(p).unwrap()).unwrap();
        let (last, _) = all_columns(e.project()).pop().unwrap();
        let why = e.delete_column(&last).unwrap_err().to_string();
        assert!(why.contains("is part of the heatmap in"), "{why}");
        tried += 1;
    }
    assert!(tried > 0, "the heatmap files are missing");
}

/// A refusal message without the column and file it names, to count refusals by kind.
fn reason(m: &str) -> String {
    let m = m.rsplit("edit refused: ").next().unwrap_or(m);
    let mut out = String::new();
    let mut quoted = false;
    for ch in m.chars() {
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if !quoted && !ch.is_ascii_digit() {
            out.push(ch);
        }
    }
    out.chars().take(110).collect()
}

/// Proof c: the encoders give Origin's own bytes for the corpus, counted by kind.
#[test]
fn encoders_reproduce_origin_bytes() {
    let Some(files) = corpus_files() else { return };
    let mut c: BTreeMap<&str, usize> = BTreeMap::new();
    for p in files
        .iter()
        .filter(|p| p.extension().is_some_and(|x| x == "opju"))
    {
        let b = std::fs::read(p).unwrap();
        let o = Opju::parse(&b).unwrap();
        let t = o.tree();
        for d in &t.datasets {
            let (at, n) = d.blob;
            let blob = &b[at..at + n];
            // checksum
            if d.data.payload.len() == 24 {
                if d.data.payload[8..16] == [0x22; 8] {
                    *c.entry("data record placeholder").or_default() += 1;
                } else if d.data.payload[..] == encode::trailer(blob)[..] {
                    *c.entry("data record: length and checksum reproduced")
                        .or_default() += 1;
                } else {
                    *c.entry("data record: checksum differs").or_default() += 1;
                }
            }
            // token framing of the header
            let h = &d.header;
            if b[h.offset..h.end] == encode::token_record(&h.payload)[..] {
                *c.entry("dataset header record reproduced").or_default() += 1;
            } else {
                *c.entry("dataset header record differs").or_default() += 1;
            }
            if n == 0 || blob[0] != 0x05 {
                *c.entry("blob not codec 05").or_default() += 1;
                continue;
            }
            let rows = u32::from_le_bytes(h.payload[0x19..0x1D].try_into().unwrap());
            let Ok(layout) = Layout::of_header(&h.payload) else {
                *c.entry("blob layout not encoded").or_default() += 1;
                continue;
            };
            if layout == Layout::Complex {
                *c.entry("blob layout not encoded").or_default() += 1;
                continue;
            }
            let Ok((cells, used, forms)) =
                blob::decode_stored_forms(blob, rows, blob::MAX_FILE_BYTES, layout)
            else {
                *c.entry("blob not decoded").or_default() += 1;
                continue;
            };
            assert_eq!(used, n, "{}", p.display());
            let ours = match layout {
                Layout::Numbers => encode::numbers_blob(
                    &cells
                        .iter()
                        .map(|c| match c {
                            Stored::Num(x) => *x,
                            _ => MISSING,
                        })
                        .collect::<Vec<_>>(),
                ),
                Layout::Texts => encode::texts_blob(
                    &cells
                        .iter()
                        .map(|c| match c {
                            Stored::Text(s) => s.as_str(),
                            _ => "",
                        })
                        .collect::<Vec<_>>(),
                ),
                _ if forms.dates => encode::items_blob_as(&cells, 3),
                _ => encode::items_blob(&cells),
            };
            if ours == blob {
                *c.entry("blob reproduced byte for byte").or_default() += 1;
            } else {
                let (back, _) = blob::decode_stored(&ours, rows, blob::MAX_FILE_BYTES, layout)
                    .unwrap_or_else(|e| panic!("{}: our blob does not decode: {e}", p.display()));
                assert!(
                    back == cells,
                    "{}: our blob decodes to other cells",
                    p.display()
                );
                *c.entry("blob re-encoded to other bytes, same cells")
                    .or_default() += 1;
            }
        }
        for w in &t.windows {
            for l in &w.layers {
                for cu in &l.curves {
                    let d = &cu.data;
                    if d.frame == exodus_opj::opju_tree::Frame::Raw {
                        let text = exodus_opj::opju_tree::tokens(&d.payload, d.offset).unwrap();
                        if b[d.offset..d.end] == encode::raw_record(&encode::tokens(&text))[..] {
                            *c.entry("column label record reproduced").or_default() += 1;
                        } else {
                            *c.entry("column label record differs").or_default() += 1;
                        }
                    }
                    let h = &cu.header;
                    if b[h.offset..h.end] == encode::token_record(&h.payload)[..] {
                        *c.entry("column header record reproduced").or_default() += 1;
                    } else {
                        *c.entry("column header record differs").or_default() += 1;
                    }
                }
            }
        }
    }
    for (k, v) in &c {
        eprintln!("{v:>7}  {k}");
    }
    // The one blob written differently: `19055200__SEC_Data_Figure_6_.opju` `EcoliNB10uM2_B`,
    // one FPC piece of 19 801 values. From value 967 on Origin takes DFCM where both
    // predictors give the same residue, and at 983, 984, 987 and 989 where FCM's is smaller;
    // no rule over the stream's own state gives that, and every other FPC piece of the corpus
    // follows "DFCM only when smaller". Both streams decode to the same doubles. The date
    // columns `24531040__09_doksuri.opju` and `24531040__10_haikui.opju` `Book1_A` (kind 3
    // segments) are reproduced: the encoder keeps the kind.
    assert_eq!(
        c.get("blob re-encoded to other bytes, same cells")
            .copied()
            .unwrap_or(0),
        1
    );
    assert_eq!(
        c.get("data record: checksum differs").copied().unwrap_or(0),
        1
    );
    assert_eq!(c.get("dataset header record differs"), None);
    assert_eq!(c.get("column header record differs"), None);
    assert_eq!(c.get("column label record differs"), None);
}

// Proof e: crafted edge cases, on two small corpus files (one of each format).

const OPJU_BASE: &str = "7622612__File_2_-_Rheology.opju";
/// Has columns whose texts are kept in a string set (codec 04).
const OPJU_STRING_SET: &str = "7503806__File_2_-_Particle_size_distribution.opju";
const OPJ_BASE: &str = "reader-tests/labplot__origin8_test_workbook.opj";

fn base(name: &str) -> Option<Vec<u8>> {
    let files = corpus_files()?;
    let p = files.iter().find(|p| p.ends_with(name))?;
    Some(std::fs::read(p).unwrap())
}

/// The columns the writer can edit fully (they have a worksheet column record), in order.
fn placed(b: &[u8]) -> Vec<(ColumnRef, Column)> {
    let e = ProjectEdit::open(b.to_vec()).unwrap();
    all_columns(e.project())
        .into_iter()
        .filter(|(r, c)| {
            let mut t = ProjectEdit::open(b.to_vec()).unwrap();
            t.set_designation(r, c.designation).is_ok()
        })
        .collect()
}

/// Applies `f`, writes, and checks the result read back against `expect`.
fn edit_and_check(b: &[u8], f: impl FnOnce(&mut ProjectEdit) -> Vec<Expect>) -> Vec<u8> {
    let mut e = ProjectEdit::open(b.to_vec()).unwrap();
    let before = e.project().clone();
    let warnings: Vec<(String, String)> = e
        .original()
        .warnings
        .iter()
        .map(|w| (w.subject.clone(), w.message.clone()))
        .collect();
    let expect = f(&mut e);
    let out = e.to_bytes().unwrap();
    check(b, &before, &out, &expect, &warnings).unwrap();
    out
}

fn bases() -> Vec<Vec<u8>> {
    [OPJU_BASE, OPJ_BASE].into_iter().filter_map(base).collect()
}

#[test]
fn empty_and_all_missing_columns() {
    for b in bases() {
        let (r, c) = placed(&b)[0].clone();
        for data in [
            ColumnData::Numeric(Vec::new()),
            ColumnData::Numeric(vec![MISSING; 1000]),
            ColumnData::Mixed(vec![Cell::Empty; 17]),
        ] {
            let d = data.clone();
            let (r2, c2) = (r.clone(), c.clone());
            edit_and_check(&b, move |e| {
                e.set_values(&r2, &d).unwrap();
                vec![Expect::Column(r2, Column { data: d, ..c2 })]
            });
        }
    }
}

#[test]
fn a_million_rows() {
    for b in bases() {
        let (r, c) = placed(&b)[0].clone();
        // ramps, runs of equal values, missing values, signed zeros
        let v: Vec<f64> = (0..1_000_000u32)
            .map(|i| match i % 97 {
                0 => MISSING,
                1..=9 => 7.25,
                10 => -0.0,
                _ => f64::from(i) * 1e-3 + f64::from(i % 13),
            })
            .collect();
        let d = ColumnData::Numeric(v);
        let out = edit_and_check(&b, |e| {
            e.set_values(&r, &d).unwrap();
            vec![Expect::Column(
                r.clone(),
                Column {
                    data: d.clone(),
                    ..c.clone()
                },
            )]
        });
        // The value -0.0 keeps its sign bit (the read back compares bits).
        let got = read_project(&out).unwrap();
        let col = all_columns(&got.project)
            .into_iter()
            .find(|(x, _)| *x == r)
            .unwrap()
            .1;
        assert_eq!(len(&col.data), 1_000_000);
        assert_eq!(cell(&col.data, 10), C::N((-0.0f64).to_bits()));
    }
}

#[test]
fn more_rows_than_the_reader_reads_are_refused() {
    for b in bases() {
        let (r, _) = placed(&b)[0].clone();
        let mut e = ProjectEdit::open(b.clone()).unwrap();
        let n = blob::MAX_ROWS as usize + 1;
        let err = e
            .set_values(&r, &ColumnData::Numeric(vec![1.0; n]))
            .unwrap_err();
        assert!(err.to_string().contains("rows"), "{err}");
        let err = e.insert_rows(r.book_id, &r.sheet, 0, n).unwrap_err();
        assert!(err.to_string().contains("rows"), "{err}");
    }
}

#[test]
fn utf8_text_cells_and_labels_in_opju() {
    let Some(b) = base(OPJU_BASE) else { return };
    let (r, c) = placed(&b)[0].clone();
    let d = ColumnData::Mixed(vec![
        Cell::Text("Grüße".into()),
        Cell::Text("温度".into()),
        Cell::Text("😀 ok".into()),
        Cell::Number(1.0),
        Cell::Text("a\tb".into()),
    ]);
    edit_and_check(&b, |e| {
        e.set_values(&r, &d).unwrap();
        e.set_label(
            &r,
            Some("Wellenlänge λ"),
            Some("µm"),
            Some("erste Zeile\r\nzweite"),
        )
        .unwrap();
        vec![Expect::Column(
            r.clone(),
            Column {
                data: d.clone(),
                long_name: "Wellenlänge λ".into(),
                units: "µm".into(),
                comments: "erste Zeile\r\nzweite".into(),
                ..c.clone()
            },
        )]
    });
}

#[test]
fn labels_that_cannot_be_stored_are_refused() {
    let Some(b) = base(OPJU_BASE) else { return };
    let (r, _) = placed(&b)[0].clone();
    let mut e = ProjectEdit::open(b).unwrap();
    assert!(
        e.set_label(&r, Some(&"x".repeat(2 << 20)), None, None)
            .is_err()
    );
    assert!(e.set_label(&r, Some("a\0b"), None, None).is_err());
    assert!(e.set_label(&r, Some("a\nb"), None, None).is_err());
}

#[test]
fn a_column_added_at_the_end_of_a_sheet_and_deleted_again_gives_the_original_bytes() {
    for b in bases() {
        let (r, _) = placed(&b)[0].clone();
        let d = ColumnData::Mixed(vec![Cell::Number(3.0), Cell::Empty, Cell::Number(MISSING)]);
        let out = edit_and_check(&b, |e| {
            let nr = e
                .add_column(r.book_id, &r.sheet, "New1", Designation::YError, &d)
                .unwrap();
            vec![Expect::Column(
                nr,
                Column {
                    name: "New1".into(),
                    designation: Designation::YError,
                    data: d.clone(),
                    ..Column::default()
                },
            )]
        });
        // The new column is the file's last dataset: it can change and go again.
        let nr = ColumnRef {
            column: "New1".into(),
            ..r.clone()
        };
        edit_and_check(&out, |e| {
            e.set_label(&nr, Some("neu"), Some("V"), None).unwrap();
            vec![Expect::Column(
                nr.clone(),
                Column {
                    name: "New1".into(),
                    designation: Designation::YError,
                    long_name: "neu".into(),
                    units: "V".into(),
                    data: d.clone(),
                    ..Column::default()
                },
            )]
        });
        let mut e = ProjectEdit::open(out).unwrap();
        e.delete_column(&nr).unwrap();
        assert!(
            e.to_bytes().unwrap() == b,
            "add then delete is not the original file"
        );
    }
}

#[test]
fn the_last_column_of_the_file() {
    for b in bases() {
        let cols = placed(&b);
        // the column of the file's last dataset is the one delete_column takes
        let Some((r, c)) = cols
            .iter()
            .rev()
            .find(|(r, _)| {
                ProjectEdit::open(b.clone())
                    .unwrap()
                    .delete_column(r)
                    .is_ok()
            })
            .cloned()
        else {
            panic!("no deletable column");
        };
        let d = ColumnData::Numeric(vec![9.0, 8.0, 7.0]);
        edit_and_check(&b, |e| {
            e.set_values(&r, &d).unwrap();
            vec![Expect::Column(
                r.clone(),
                Column {
                    data: d.clone(),
                    ..c.clone()
                },
            )]
        });
        edit_and_check(&b, |e| {
            e.delete_column(&r).unwrap();
            vec![Expect::Gone(r.clone())]
        });
        // any other column is refused: deleting it would renumber the datasets after it
        if let Some((other, _)) = cols.iter().find(|(x, _)| *x != r) {
            let mut e = ProjectEdit::open(b.clone()).unwrap();
            assert!(e.delete_column(other).is_err());
        }
    }
}

#[test]
fn rows_inserted_and_deleted_keep_every_other_cell() {
    for b in bases() {
        let (r, _) = placed(&b)[0].clone();
        let before = ProjectEdit::open(b.clone()).unwrap().project().clone();
        let out = edit_and_check(&b, |e| {
            e.insert_rows(r.book_id, &r.sheet, 0, 3).unwrap();
            sheet_expect(&before, &r, |mut v| {
                v.splice(0..0, [Cell::Empty, Cell::Empty, Cell::Empty]);
                v
            })
        });
        // deleting the same rows again gives the original bytes
        let mut e = ProjectEdit::open(out).unwrap();
        e.delete_rows(r.book_id, &r.sheet, 0, 3).unwrap();
        let back = e.to_bytes().unwrap();
        let p = read_project(&back).unwrap().project;
        for ((x, a), (_, c)) in all_columns(&before).iter().zip(all_columns(&p).iter()) {
            assert!(same(&a.data, &c.data), "{x:?}");
        }
    }
}

#[test]
fn save_never_truncates_and_replaces_in_one_step() {
    let Some(b) = base(OPJU_BASE) else { return };
    let dir = std::env::temp_dir().join(format!("exodus-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (r, c) = placed(&b)[0].clone();
    let mut e = ProjectEdit::open(b.clone()).unwrap();
    let d = ColumnData::Numeric(vec![1.0, 2.0]);
    e.set_values(&r, &d).unwrap();
    // a new path
    let target = dir.join("saved.opju");
    e.save(&target).unwrap();
    let written = std::fs::read(&target).unwrap();
    assert!(written == e.to_bytes().unwrap());
    // over an existing file: replaced whole, no temporary file left behind
    std::fs::write(&target, b"old").unwrap();
    e.save(&target).unwrap();
    assert!(std::fs::read(&target).unwrap() == written);
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|x| x.file_name())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    // a folder that does not exist: an error, nothing written
    assert!(e.save(&dir.join("missing").join("x.opju")).is_err());
    let got = read_project(&written).unwrap();
    let col = all_columns(&got.project)
        .into_iter()
        .find(|(x, _)| *x == r)
        .unwrap()
        .1;
    assert!(same(&col.data, &d));
    assert_eq!(col.long_name, c.long_name);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn formula_cells_are_not_overwritten() {
    let Some(files) = corpus_files() else { return };
    // the first file with a cell formula the writer reads
    for p in &files {
        let b = std::fs::read(p).unwrap();
        let Ok(e) = ProjectEdit::open(b.clone()) else {
            continue;
        };
        for (r, c) in all_columns(e.project()) {
            let mut t = ProjectEdit::open(b.clone()).unwrap();
            let mut cells = to_cells(&c.data);
            if cells.is_empty() {
                continue;
            }
            for x in cells.iter_mut() {
                *x = Cell::Number(1.0);
            }
            if let Err(err) = t.set_values(&r, &ColumnData::Mixed(cells))
                && err.to_string().contains("cell formula")
            {
                let mut t = ProjectEdit::open(b.clone()).unwrap();
                assert!(t.insert_rows(r.book_id, &r.sheet, 0, 1).is_err());
                return;
            }
        }
    }
    panic!("no file with a cell formula found");
}

#[test]
fn string_set_columns_are_refused_and_the_others_still_edit() {
    let Some(b) = base(OPJU_STRING_SET) else {
        return;
    };
    let (mut refused, mut written) = (0, 0);
    for (r, c) in placed(&b) {
        let mut e = ProjectEdit::open(b.clone()).unwrap();
        let d = ColumnData::Numeric(vec![5.0]);
        match e.set_values(&r, &d) {
            Err(err) => {
                assert!(err.to_string().contains("string set"), "{err}");
                refused += 1;
            }
            Ok(()) => {
                edit_and_check(&b, |e| {
                    e.set_values(&r, &d).unwrap();
                    vec![Expect::Column(
                        r.clone(),
                        Column {
                            data: d.clone(),
                            ..c.clone()
                        },
                    )]
                });
                written += 1;
            }
        }
    }
    assert!(refused > 0 && written > 0, "{refused} {written}");
}

#[test]
fn long_labels_and_labels_with_runs_read_back() {
    for b in bases() {
        let (r, c) = placed(&b)[0].clone();
        // runs of equal bytes (token repeats) and more than 127 bytes (several literal runs)
        let long = format!("mu = 0.000000, {}", "Temperatur ".repeat(30));
        let units = "1,000th";
        edit_and_check(&b, |e| {
            e.set_label(&r, Some(&long), Some(units), Some("xxxx    yyyy"))
                .unwrap();
            vec![Expect::Column(
                r.clone(),
                Column {
                    long_name: long.clone(),
                    units: units.into(),
                    comments: "xxxx    yyyy".into(),
                    ..c.clone()
                },
            )]
        });
    }
}

/// The QA repro files: a text and numeric column in each format (`20181598__I-V.opju` Book2,
/// `7393845__Fig.4b.opj` pre1h).
const MIXED_BASES: [&str; 2] = ["20181598__I-V.opju", "7393845__Fig.4b.opj"];

/// The first placed column that takes a text cell.
fn text_numeric_column(b: &[u8]) -> (ColumnRef, Column) {
    placed(b)
        .into_iter()
        .find(|(r, _)| {
            let mut e = ProjectEdit::open(b.to_vec()).unwrap();
            e.set_values(r, &ColumnData::Mixed(vec![Cell::Text("t".into())]))
                .is_ok()
                && e.to_bytes().is_ok()
        })
        .expect("a text and numeric column")
}

fn read_cells(out: &[u8], r: &ColumnRef) -> ColumnData {
    let got = read_project(out).unwrap();
    all_columns(&got.project)
        .into_iter()
        .find(|(x, _)| x == r)
        .unwrap()
        .1
        .data
}

/// An empty cell and Origin's missing value are different cells of a text and numeric column:
/// each is written as Origin stores it and reads back as itself, also where the edit swaps
/// them in place (the stored form of the old cell must not be kept).
#[test]
fn empty_cells_and_missing_values_stay_apart() {
    for name in MIXED_BASES {
        let Some(b) = base(name) else { return };
        let (r, c) = text_numeric_column(&b);
        let first = vec![
            Cell::Text("a".into()),
            Cell::Number(MISSING),
            Cell::Empty,
            Cell::Number(1.5),
            Cell::Empty,
        ];
        let mut swapped = first.clone();
        swapped.swap(1, 2);
        swapped[4] = Cell::Number(MISSING);
        let mut bytes = b.clone();
        for cells in [first, swapped] {
            let d = ColumnData::Mixed(cells.clone());
            bytes = edit_and_check(&bytes, |e| {
                e.set_values(&r, &d).unwrap();
                vec![Expect::Column(
                    r.clone(),
                    Column {
                        data: d.clone(),
                        ..c.clone()
                    },
                )]
            });
            let back = read_cells(&bytes, &r);
            let want: Vec<C<'_>> = (0..cells.len()).map(|i| cell(&d, i)).collect();
            let got: Vec<C<'_>> = (0..cells.len()).map(|i| cell(&back, i)).collect();
            assert_eq!(got, want, "{name}: {back:?}");
        }
    }
}

/// Rows inserted into a text and numeric column are empty cells, not missing values, in both
/// formats (the `.opj` empty cell is an empty text, `01 00 00 ...`).
#[test]
fn inserted_rows_are_empty_cells() {
    for name in MIXED_BASES {
        let Some(b) = base(name) else { return };
        let (r, _) = text_numeric_column(&b);
        let d = ColumnData::Mixed(vec![
            Cell::Text("a".into()),
            Cell::Number(MISSING),
            Cell::Number(2.0),
        ]);
        let mut e = ProjectEdit::open(b.clone()).unwrap();
        e.set_values(&r, &d).unwrap();
        e.insert_rows(r.book_id, &r.sheet, 1, 2).unwrap();
        let out = e.to_bytes().unwrap();
        let back = read_cells(&out, &r);
        let got: Vec<C<'_>> = (0..5).map(|i| cell(&back, i)).collect();
        assert_eq!(
            got,
            vec![
                C::T("a"),
                C::Empty,
                C::Empty,
                C::N(MISSING.to_bits()),
                C::N(2f64.to_bits())
            ],
            "{name}"
        );
    }
}

/// An empty cell, an empty text and the missing value set in a text and numeric column: the
/// empty text is stored as Origin's empty cell and reads back as one, the missing value as
/// itself, in both formats (QA round two: an inserted `.opj` cell read back as `Text("")`).
#[test]
fn empty_cells_read_back_as_empty_cells() {
    for name in MIXED_BASES {
        let Some(b) = base(name) else { return };
        let (r, _) = text_numeric_column(&b);
        let d = ColumnData::Mixed(vec![
            Cell::Text("a".into()),
            Cell::Empty,
            Cell::Text(String::new()),
            Cell::Number(MISSING),
        ]);
        let mut e = ProjectEdit::open(b.clone()).unwrap();
        e.set_values(&r, &d).unwrap();
        let out = e.to_bytes().unwrap();
        let ColumnData::Mixed(back) = read_cells(&out, &r) else {
            panic!("{name}: not a mixed column")
        };
        assert_eq!(
            back[..4],
            [
                Cell::Text("a".into()),
                Cell::Empty,
                Cell::Empty,
                Cell::Number(MISSING)
            ],
            "{name}"
        );
        // and once more through an insert: the moved and the new cells keep their kind
        let mut e = ProjectEdit::open(out).unwrap();
        e.insert_rows(r.book_id, &r.sheet, 1, 1).unwrap();
        let ColumnData::Mixed(back) = read_cells(&e.to_bytes().unwrap(), &r) else {
            panic!("{name}: not a mixed column")
        };
        assert_eq!(
            back[..5],
            [
                Cell::Text("a".into()),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Number(MISSING)
            ],
            "{name}"
        );
    }
}

/// The value layout a dataset header names (both formats keep it at the same offsets).
fn layouts(b: &[u8]) -> Vec<Result<Layout, exodus_opj::Skip>> {
    match Opju::parse(b) {
        Ok(o) => o
            .tree()
            .datasets
            .iter()
            .map(|d| Layout::of_header(&d.header.payload))
            .collect(),
        Err(_) => exodus_opj::RecordFile::parse(b)
            .unwrap()
            .datasets
            .iter()
            .map(|d| Layout::of_header(&d.header.payload))
            .collect(),
    }
}

/// Files with a text and numeric column and a numeric worksheet column (QA round two, Q5).
const NUMERIC_AND_MIXED: [&str; 2] = ["18349687__DSC.opj", "20425941__Fermilevel_set2.opju"];

/// A numeric column added after a text and numeric one is stored as a numeric column, its
/// records copied from a numeric column of the file (as Origin stores a column set to
/// Numeric); a text and numeric one added after it is stored as text and numeric again. In a
/// file without any numeric column the new column is text and numeric, Origin's default for a
/// new column (QA round two, Q5).
#[test]
fn a_new_column_is_stored_as_its_kind() {
    let cases = NUMERIC_AND_MIXED
        .iter()
        .map(|n| (*n, Layout::Numbers))
        .chain(MIXED_BASES.iter().map(|n| (*n, Layout::Items)));
    for (name, numeric) in cases {
        let Some(b) = base(name) else { return };
        let (r, _) = text_numeric_column(&b);
        let mixed = ColumnData::Mixed(vec![Cell::Text("t".into()), Cell::Number(1.0)]);
        let nums = ColumnData::Numeric(vec![5.0, MISSING, 6.0]);
        let mut e = ProjectEdit::open(b.clone()).unwrap();
        let mut added = Vec::new();
        for (col, d) in [("TN", &mixed), ("NUM", &nums), ("TN2", &mixed)] {
            let nr = e
                .add_column(r.book_id, &r.sheet, col, Designation::Y, d)
                .unwrap();
            added.push((nr, d));
        }
        let out = e.to_bytes().unwrap();
        let l = layouts(&out);
        let n = l.len();
        assert_eq!(
            l[n - 3..],
            [Ok(Layout::Items), Ok(numeric), Ok(Layout::Items)],
            "{name}"
        );
        for (nr, d) in &added {
            assert!(same(&read_cells(&out, nr), d), "{name} {nr:?}");
        }
        if name.ends_with(".opj") && numeric == Layout::Numbers {
            // the `.opj` reader takes the kind from the layout: numbers only
            let num = read_cells(&out, &added[1].0);
            assert!(matches!(num, ColumnData::Numeric(_)), "{name}");
        }
    }
}

/// Two workbooks of one name: a reference by name alone cannot tell them apart and is refused
/// with the duplicate named; the same edit by book id is written (see
/// `edits_by_id_reach_only_their_book`). A name only one book has still edits by name.
#[test]
fn edits_that_names_cannot_place_are_refused() {
    let Some(b) = base("10715905__Fig2b.opju") else {
        return;
    };
    let e = ProjectEdit::open(b.clone()).unwrap();
    let err = e.book_named("Book1").unwrap_err().to_string();
    assert!(err.contains("2 workbooks named \"Book1\""), "{err}");

    let Some(b) = base("23555251__LACOSAMIDE_new_2026.opj") else {
        return;
    };
    let mut e = ProjectEdit::open(b.clone()).unwrap();
    let a = ColumnRef {
        book: "Book1".into(),
        sheet: "Sheet1".into(),
        column: "A".into(),
        ..ColumnRef::default()
    };
    let err = e
        .set_values(&a, &ColumnData::Numeric(vec![1.0]))
        .unwrap_err()
        .to_string();
    assert!(err.contains("3 workbooks named \"Book1\""), "{err}");
    assert!(e.set_designation(&a, Designation::X).is_err());
    assert!(e.set_label(&a, Some("x"), None, None).is_err());
    assert!(e.delete_column(&a).is_err());
    // A name only one book has: found by name, written to that book.
    let (r, col) = all_columns(e.project())
        .into_iter()
        .find(|(x, _)| x.book == "LALLSALL" || x.book == "Book2")
        .unwrap();
    let by_name = ColumnRef {
        book_id: Default::default(),
        ..r.clone()
    };
    let unique = all_columns(e.project())
        .iter()
        .filter(|(x, _)| x.book == r.book)
        .map(|(x, _)| x.book_id)
        .collect::<std::collections::HashSet<_>>()
        .len()
        == 1;
    let data = ColumnData::Numeric(vec![1.0, 2.0, 3.5]);
    if unique {
        edit_and_check(&b, |e| {
            e.set_values(&by_name, &data).unwrap();
            vec![Expect::Column(
                r.clone(),
                Column {
                    data: data.clone(),
                    ..col.clone()
                },
            )]
        });
    } else {
        assert!(e.set_values(&by_name, &data).is_err());
    }
}

/// The corpus files with two workbooks of one name (in any case), each with those books' ids.
fn duplicate_books() -> Vec<(PathBuf, Vec<Vec<exodus_model::WindowId>>)> {
    let Some(files) = corpus_files() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in files {
        let Ok(d) = read_project(&std::fs::read(&p).unwrap()) else {
            continue;
        };
        let mut by_name: BTreeMap<String, Vec<exodus_model::WindowId>> = BTreeMap::new();
        for w in d.project.root.all_windows() {
            if let Window::Workbook(b) = w {
                by_name.entry(b.name.to_lowercase()).or_default().push(b.id);
            }
        }
        let groups: Vec<_> = by_name.into_values().filter(|v| v.len() > 1).collect();
        if !groups.is_empty() {
            out.push((p, groups));
        }
    }
    out
}

/// Two workbooks of one name, edited by id: in every corpus file with such books, every book of
/// such a name with a worksheet column gets a cell changed, two rows inserted and a column
/// added, one edit at a time; each is written and read back, and only that book changed (the
/// check compares every column of the project by book id, sheet and column). Nothing is
/// refused for the name.
#[test]
fn edits_by_id_reach_only_their_book() {
    let files = duplicate_books();
    let (mut written, mut refused) = (0, Vec::new());
    for (p, groups) in &files {
        let b = std::fs::read(p).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let placed = placed(&b);
        for id in groups.iter().flatten() {
            let Some((r, c)) = placed.iter().find(|(r, _)| r.book_id == *id).cloned() else {
                continue;
            };
            let mut e = ProjectEdit::open(b.clone()).unwrap();
            let before = e.project().clone();
            type Edit = Box<dyn Fn(&mut ProjectEdit) -> Result<Vec<Expect>, exodus_opj::Error>>;
            let edits: Vec<(&str, Edit)> = vec![
                ("cell", {
                    let (r, c) = (r.clone(), c.clone());
                    Box::new(move |e: &mut ProjectEdit| {
                        let data = match &c.data {
                            ColumnData::Numeric(v) => {
                                let mut v = v.clone();
                                v.resize(v.len().max(1), MISSING);
                                v[0] = 4242.5;
                                ColumnData::Numeric(v)
                            }
                            ColumnData::Text(v) => {
                                let mut v = v.clone();
                                v.resize(v.len().max(1), String::new());
                                v[0] = "dup".into();
                                ColumnData::Text(v)
                            }
                            ColumnData::Mixed(v) => {
                                let mut v = v.clone();
                                v.resize(v.len().max(1), Cell::Empty);
                                v[0] = Cell::Number(4242.5);
                                ColumnData::Mixed(v)
                            }
                        };
                        e.set_values(&r, &data)?;
                        Ok(vec![Expect::Column(
                            r.clone(),
                            Column {
                                data: data.clone(),
                                ..c.clone()
                            },
                        )])
                    })
                }),
                ("insert rows", {
                    let (r, before) = (r.clone(), before.clone());
                    Box::new(move |e: &mut ProjectEdit| {
                        e.insert_rows(r.book_id, &r.sheet, 1, 2)?;
                        Ok(sheet_expect(&before, &r, |mut v| {
                            if !v.is_empty() {
                                v.splice(1..1, [Cell::Empty, Cell::Empty]);
                            }
                            v
                        }))
                    })
                }),
                ("add column", {
                    let r = r.clone();
                    Box::new(move |e: &mut ProjectEdit| {
                        let d = ColumnData::Numeric(vec![1.5, 2.5]);
                        let nr = e.add_column(r.book_id, &r.sheet, "DUPZ", Designation::Y, &d)?;
                        assert_eq!((nr.book_id, nr.column.as_str()), (r.book_id, "DUPZ"));
                        let got = e
                            .project()
                            .root
                            .find_column(&nr)
                            .expect("new column")
                            .clone();
                        assert_eq!(len(&got.data), 2);
                        Ok(vec![Expect::Column(nr, got)])
                    })
                }),
            ];
            let warnings: Vec<(String, String)> = e
                .original()
                .warnings
                .iter()
                .map(|w| (w.subject.clone(), w.message.clone()))
                .collect();
            for (what, f) in &edits {
                e = ProjectEdit::open(b.clone()).unwrap();
                match f(&mut e).and_then(|x| e.to_bytes().map(|out| (x, out))) {
                    Ok((expect, out)) => {
                        check(&b, &before, &out, &expect, &warnings)
                            .unwrap_or_else(|m| panic!("{name} book {} {what}: {m}", id.0));
                        written += 1;
                    }
                    Err(err) => {
                        let m = err.to_string();
                        assert!(
                            !m.contains("named"),
                            "{name} book {} {what}: refused for the name: {m}",
                            id.0
                        );
                        refused.push(format!("{name} #{} {what}: {m}", id.0));
                    }
                }
            }
        }
    }
    eprintln!(
        "{} files with two books of one name: {written} edits by id written and read back, {} refused for other reasons",
        files.len(),
        refused.len()
    );
    for r in &refused {
        eprintln!("  {r}");
    }
    if !files.is_empty() {
        assert!(written > 0);
    }
}

/// `.opju` files whose `PrvwOPJU` field is 0 (no thumbnail table; five corpus files of build
/// 195): read, written back unchanged, and edited with the field left at 0.
#[test]
fn files_without_a_thumbnail_table() {
    for name in [
        "23336664__data.opju",
        "22284598__Raw data_Figure S31_Origin File.opju",
    ] {
        let Some(b) = base(name) else { return };
        let got = read_project(&b).unwrap();
        assert!(!all_columns(&got.project).is_empty(), "{name}");
        let e = ProjectEdit::open(b.clone()).unwrap();
        assert!(e.to_bytes().unwrap() == b, "{name}");
        let (r, c) = placed(&b)[0].clone();
        let d = ColumnData::Numeric(vec![1.0, 2.0, MISSING, 4.0]);
        let out = edit_and_check(&b, |e| {
            e.set_values(&r, &d).unwrap();
            vec![Expect::Column(
                r.clone(),
                Column {
                    data: d.clone(),
                    ..c.clone()
                },
            )]
        });
        assert_ne!(out.len(), b.len(), "{name}: the edit changed the size");
        let tag = out.windows(8).position(|w| w == b"PrvwOPJU").unwrap();
        assert_eq!(out[tag + 8..tag + 16], [0; 8], "{name}: the field stays 0");
    }
}

/// `new_column_stores_numbers` says what `add_column` does with numbers: true on a sheet of a
/// file with a numeric worksheet column, false (Text & Numeric) on one without.
#[test]
fn a_new_column_stores_numbers_only_where_a_numeric_column_is_there() {
    let sheet = |b: &[u8]| {
        let (r, _) = placed(b).into_iter().next().unwrap();
        (r.book_id, r.sheet)
    };
    for (name, expect) in [
        (NUMERIC_AND_MIXED[0], true),
        ("1482093__R0-2.opj", false),
        ("20181598__I-V.opju", false),
    ] {
        let Some(b) = base(name) else { return };
        let (book, sh) = sheet(&b);
        let mut e = ProjectEdit::open(b.clone()).unwrap();
        assert_eq!(e.new_column_stores_numbers(book, &sh), expect, "{name}");
        let nums = ColumnData::Numeric(vec![5.0]);
        let r = e
            .add_column(book, &sh, "NUMX", Designation::Y, &nums)
            .unwrap();
        let out = e.to_bytes().unwrap();
        let stored = layouts(&out).last().cloned().unwrap();
        let want = if expect {
            Layout::Numbers
        } else {
            Layout::Items
        };
        assert_eq!(stored, Ok(want), "{name} {r:?}");
    }
}

/// A file whose graph labels points with `$(x)` (see `graph_points`): Graph5 links 22 texts to
/// rows of `Book1` A and other columns.
const POINT_LABELS: &str = "15485514__Abs_Spectrum_of_LAB_in_c-hex_25.6_mM_3.2_mM_0.4_mM.opju";

/// The texts of a graph, in order.
fn graph_texts(p: &Project, name: &str) -> Vec<String> {
    fn find<'a>(f: &'a Folder, name: &str) -> Option<&'a exodus_model::Graph> {
        f.windows
            .iter()
            .find_map(|w| match w {
                Window::Graph(g) if g.name == name => Some(g),
                _ => None,
            })
            .or_else(|| f.folders.iter().find_map(|s| find(s, name)))
    }
    find(&p.root, name)
        .map(|g| {
            g.layers
                .iter()
                .flat_map(|l| &l.texts)
                .map(|t| t.text.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// A point label shows the cell it is linked to. An edit of that cell, or of the rows before
/// it, changes what the label shows; the label itself is not changed, so Save writes the edit
/// (it was refused as "the project differs outside the column values") and the label read back
/// shows the edited value.
#[test]
fn point_labels_follow_the_edited_cells() {
    let Some(b) = base(POINT_LABELS) else { return };
    let before = read_project(&b).unwrap().project;
    let texts = graph_texts(&before, "Graph5");
    // `Book1` A holds 190, 191, ...: Graph5's second and third texts show its rows 62 and 25.
    assert_eq!(texts[1..3], ["252", "215"]);
    let (r, c) = all_columns(&before)
        .into_iter()
        .find(|(r, _)| r.book == "Book1" && r.column == "A")
        .unwrap();
    let shown = |out: &[u8]| graph_texts(&read_project(out).unwrap().project, "Graph5");

    // The labelled cells changed.
    let plus = ColumnData::Mixed(
        to_cells(&c.data)
            .into_iter()
            .map(|x| match x {
                Cell::Number(v) => Cell::Number(v + 1000.0),
                x => x,
            })
            .collect(),
    );
    let (r2, c2) = (r.clone(), c.clone());
    let out = edit_and_check(&b, move |e| {
        e.set_values(&r2, &plus).unwrap();
        vec![Expect::Column(r2, Column { data: plus, ..c2 })]
    });
    let after = shown(&out);
    assert_eq!(after[1..3], ["1252", "1215"]);
    for (a, t) in after.iter().zip(&texts) {
        let moved = t.parse::<f64>().ok().map(|v| format!("{}", v + 1000.0));
        assert!(a == t || Some(a) == moved.as_ref(), "{t:?} became {a:?}");
    }

    // A row deleted before them: they show the next row's value.
    let (r2, p) = (r.clone(), before.clone());
    let out = edit_and_check(&b, move |e| {
        e.delete_rows(r2.book_id, &r2.sheet, 0, 1).unwrap();
        sheet_expect(&p, &r2, |mut v| {
            v.remove(0);
            v
        })
    });
    assert_eq!(shown(&out)[1..3], ["253", "216"]);

    // Text where they were: no number to show, the label keeps its variable.
    let (r2, c2) = (r.clone(), c.clone());
    let mut cells = to_cells(&c.data);
    cells[25] = Cell::Text("x".into());
    cells[62] = Cell::Text("x".into());
    let out = edit_and_check(&b, move |e| {
        let d = ColumnData::Mixed(cells);
        e.set_values(&r2, &d).unwrap();
        vec![Expect::Column(r2, Column { data: d, ..c2 })]
    });
    assert_eq!(shown(&out)[1..3], ["$(x)", "$(x)"]);
}

/// The kind 3 (date) segments of each dataset blob of an `.opju`, in file order.
fn date_blobs(b: &[u8]) -> Vec<bool> {
    let o = Opju::parse(b).unwrap();
    o.tree()
        .datasets
        .iter()
        .map(|d| {
            let (at, n) = d.blob;
            let h = &d.header.payload;
            let (Some(rows), Ok(layout)) = (
                h.get(0x19..0x1D)
                    .map(|r| u32::from_le_bytes(r.try_into().unwrap())),
                Layout::of_header(h),
            ) else {
                return false;
            };
            blob::decode_stored_forms(&b[at..at + n], rows, blob::MAX_FILE_BYTES, layout)
                .is_ok_and(|(_, _, f)| f.dates)
        })
        .collect()
}

/// A date column (`24531040__09_doksuri.opju` `Book1_A`, kind 3 segments) keeps its kind when
/// its values change: the edited blob still holds dates. An edit that would leave fewer than
/// four dates in a row (stored as single items, whose date form is not known) is refused.
#[test]
fn date_columns_stay_dates() {
    let Some(b) = base("24531040__09_doksuri.opju") else {
        return;
    };
    let before = date_blobs(&b);
    assert_eq!(before.iter().filter(|&&d| d).count(), 1);
    let e = ProjectEdit::open(b.clone()).unwrap();
    let (r, col) = all_columns(e.project())
        .into_iter()
        .find(|(r, _)| r.book == "Book1" && r.column == "A")
        .unwrap();
    let ColumnData::Numeric(v) = &col.data else {
        panic!("{:?}", col.data)
    };
    let mut v = v.clone();
    v[0] += 1.0 / 1440.0;
    let data = ColumnData::Numeric(v.clone());
    let out = edit_and_check(&b, |e| {
        e.set_values(&r, &data).unwrap();
        vec![Expect::Column(
            r.clone(),
            Column {
                data: data.clone(),
                ..col.clone()
            },
        )]
    });
    assert_eq!(date_blobs(&out), before);

    let mut e = ProjectEdit::open(b.clone()).unwrap();
    let mut cells: Vec<Cell> = v.iter().map(|&x| Cell::Number(x)).collect();
    cells[1] = Cell::Text("x".into());
    e.set_values(&r, &ColumnData::Mixed(cells)).unwrap();
    let err = e.to_bytes().unwrap_err().to_string();
    assert!(err.contains("is a date column"), "{err}");
}

/// The date columns are named for the app: in `24531040__10_haikui.opju` the one column whose
/// blob holds kind 3 segments, Book1 A; in an `.opj` none.
#[test]
fn date_columns_are_named() {
    let Some(b) = base("24531040__10_haikui.opju") else {
        return;
    };
    let dates = exodus_opj::write::date_columns(&b);
    let names: Vec<(&str, &str)> = dates
        .iter()
        .map(|c| (c.book.as_str(), c.column.as_str()))
        .collect();
    assert_eq!(names, vec![("Book1", "A")]);
    assert_eq!(date_blobs(&b).iter().filter(|&&d| d).count(), 1);
    if let Some(opj) = base(OPJ_BASE) {
        assert!(exodus_opj::write::date_columns(&opj).is_empty());
    }
}

/// A cell link to another book (`20426478__Fig12-16.opju` ErrorsFIGURE C links cells of
/// v5Disp7HEnvl AD) is stored as its text only; Origin computes it on open. An edit of the
/// cells it reads is written, the link's text stays as it was, and read back the link gives
/// the new cell. Rows are not inserted or deleted in a sheet such a link reads: the link names
/// a row.
#[test]
fn links_to_edited_cells_follow_them() {
    let Some(b) = base("20426478__Fig12-16.opju") else {
        return;
    };
    let e = ProjectEdit::open(b.clone()).unwrap();
    let cols = all_columns(e.project());
    let (r, c) = cols
        .iter()
        .find(|(r, _)| r.book == "v5Disp7HEnvl" && r.column == "AD")
        .cloned()
        .unwrap();
    let (link_ref, link_before) = cols
        .iter()
        .find(|(r, _)| r.book == "ErrorsFIGURE" && r.column == "C")
        .cloned()
        .unwrap();
    let mut cells: Vec<Cell> = match &c.data {
        ColumnData::Numeric(v) => v.iter().map(|&x| Cell::Number(x)).collect(),
        ColumnData::Mixed(v) => v.clone(),
        ColumnData::Text(v) => v.iter().map(|t| Cell::Text(t.clone())).collect(),
    };
    for x in &mut cells {
        if let Cell::Number(v) = x {
            *x = Cell::Number(*v + 1000.0);
        }
    }
    let data = ColumnData::Mixed(cells);
    let out = edit_and_check(&b, |e| {
        e.set_values(&r, &data).unwrap();
        vec![Expect::Column(
            r.clone(),
            Column {
                data: data.clone(),
                ..c.clone()
            },
        )]
    });
    let after = read_project(&out).unwrap().project;
    let link_after = after.root.find_column(&link_ref).unwrap();
    assert_ne!(
        link_after.data, link_before.data,
        "the link follows the edit"
    );
    let stored = |b: &[u8]| {
        exodus_opj::read_project_stored(b)
            .unwrap()
            .project
            .root
            .find_column(&link_ref)
            .unwrap()
            .data
            .clone()
    };
    assert_eq!(stored(&out), stored(&b), "the link's text is kept");

    let mut e = ProjectEdit::open(b.clone()).unwrap();
    let err = e
        .insert_rows(r.book_id, &r.sheet, 1, 2)
        .unwrap_err()
        .to_string();
    assert!(err.contains("read by cell formulas or links"), "{err}");
}
