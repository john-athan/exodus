//! Masked points: what the reader finds in the corpus, and what the writer does with them
//! (`docs/format/mask.md`). Corpus tests skip when the corpus is absent;
//! `EXODUS_REQUIRE_CORPUS=1` makes them fail.

use exodus_model::{Column, ColumnData, ColumnRef, Folder, Window};
use exodus_opj::{ProjectEdit, RecordFile, read_project};
use std::path::PathBuf;

fn corpus_file(prefix: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let found = dir.and_then(|d| {
        std::fs::read_dir(d)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
            })
    });
    match found {
        Some(p) => Some(std::fs::read(p).unwrap()),
        None => {
            if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
                panic!("EXODUS_REQUIRE_CORPUS=1 but {prefix} is absent");
            }
            eprintln!("{prefix}: corpus file absent, skipping");
            None
        }
    }
}

fn masked_columns(f: &Folder, out: &mut Vec<(ColumnRef, Column)>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            for s in &b.sheets {
                for c in s.columns.iter().filter(|c| !c.mask.is_empty()) {
                    let r = ColumnRef {
                        book: b.name.clone(),
                        book_id: b.id,
                        sheet: s.name.clone(),
                        column: c.name.clone(),
                    };
                    out.push((r, c.clone()));
                }
            }
        }
    }
    for s in &f.folders {
        masked_columns(s, out);
    }
}

fn masked(bytes: &[u8]) -> Vec<(ColumnRef, Column)> {
    let mut v = Vec::new();
    masked_columns(&read_project(bytes).unwrap().project.root, &mut v);
    v
}

const KPFM: &str = "21914369__KPFM";
const PBE: &str = "17568142__Fig1.2";

#[test]
fn the_opj_masks_are_the_rows_the_file_sets() {
    let Some(b) = corpus_file(KPFM) else { return };
    let m = masked(&b);
    let rows: Vec<Vec<u32>> = m.iter().map(|(_, c)| c.mask.rows().to_vec()).collect();
    assert_eq!(
        rows,
        vec![
            vec![7, 11, 15, 18, 21, 28, 32],
            vec![14, 17, 19, 20, 22, 23]
        ]
    );
    assert!(
        read_project(&b)
            .unwrap()
            .warnings
            .iter()
            .all(|w| !w.message.contains("mask block"))
    );
}

#[test]
fn the_opju_masks_are_the_rows_the_file_sets() {
    let Some(b) = corpus_file(PBE) else { return };
    let m = masked(&b);
    let names: Vec<String> = m
        .iter()
        .map(|(r, _)| format!("{}_{}", r.book, r.column))
        .collect();
    assert_eq!(names, ["PBE0_Y", "PBE2_Y"]);
    for (_, c) in &m {
        assert_eq!(c.mask.rows(), &[2, 3]);
    }
}

#[test]
fn an_unedited_file_with_masks_is_written_back_byte_for_byte() {
    for p in [KPFM, PBE] {
        let Some(b) = corpus_file(p) else { return };
        assert!(!masked(&b).is_empty());
        let pe = ProjectEdit::open(b.clone()).unwrap();
        assert!(pe.to_bytes().unwrap() == b, "{p} changed without an edit");
    }
}

/// The dataset records of an `.opj` file, as bytes.
fn mask_blocks(b: &[u8]) -> Vec<Vec<u8>> {
    let rf = RecordFile::parse(b).unwrap();
    rf.datasets.iter().map(|d| d.mask.payload.clone()).collect()
}

#[test]
fn an_edit_that_keeps_the_rows_keeps_the_mask_block_and_the_mask() {
    for (p, opj) in [(KPFM, true), (PBE, false)] {
        let Some(b) = corpus_file(p) else { return };
        let (r, col) = masked(&b).remove(0);
        let ColumnData::Numeric(mut v) = col.data.clone() else {
            // The KPFM columns are Text & Numeric: edit one number cell.
            let ColumnData::Mixed(mut cells) = col.data.clone() else {
                panic!("a numeric or mixed column")
            };
            cells[0] = exodus_model::Cell::Number(123.5);
            let mut pe = ProjectEdit::open(b.clone()).unwrap();
            pe.set_values(&r, &ColumnData::Mixed(cells)).unwrap();
            let out = pe.to_bytes().unwrap();
            assert_ne!(out, b);
            assert_eq!(mask_blocks(&out), mask_blocks(&b));
            let (_, after) = masked(&out).remove(0);
            assert_eq!(after.mask, col.mask);
            continue;
        };
        v[0] = 123.5;
        let mut pe = ProjectEdit::open(b.clone()).unwrap();
        pe.set_values(&r, &ColumnData::Numeric(v)).unwrap();
        let out = pe.to_bytes().unwrap();
        assert_ne!(out, b);
        if opj {
            assert_eq!(mask_blocks(&out), mask_blocks(&b));
        }
        let (_, after) = masked(&out).remove(0);
        assert_eq!(after.mask, col.mask);
    }
}

#[test]
fn rows_inserted_into_a_column_with_masked_cells_move_the_mask_with_them() {
    let Some(b) = corpus_file(KPFM) else { return };
    let (r, col) = masked(&b).remove(0);
    let mut pe = ProjectEdit::open(b).unwrap();
    pe.insert_rows(r.book_id, &r.sheet, 0, 2).unwrap();
    let out = pe.to_bytes().unwrap();
    let after = read_project(&out).unwrap().project;
    let moved: Vec<u32> = col.mask.rows().iter().map(|r| r + 2).collect();
    assert_eq!(after.root.find_column(&r).unwrap().mask.rows(), moved);
}

#[test]
fn a_mask_set_and_cleared_reads_back() {
    for p in [KPFM, PBE] {
        let Some(b) = corpus_file(p) else { return };
        let (r, _) = masked(&b).remove(0);
        for rows in [&[0u32, 1][..], &[]] {
            let mut pe = ProjectEdit::open(b.clone()).unwrap();
            pe.set_mask(&r, rows).unwrap();
            let out = pe.to_bytes().unwrap();
            let after = read_project(&out).unwrap().project;
            assert_eq!(after.root.find_column(&r).unwrap().mask.rows(), rows);
        }
    }
}

#[test]
fn a_mask_block_of_a_form_not_known_is_a_warning_and_an_unreadable_mask() {
    let Some(mut b) = corpus_file(KPFM) else {
        return;
    };
    // Row byte 3 of the first masked column's block becomes 7: neither masked nor not.
    let rf = RecordFile::parse(&b).unwrap();
    let (r, _) = masked(&b).remove(0);
    let ds = rf
        .datasets
        .iter()
        .find(|d| !d.mask.payload.is_empty() && d.mask.payload.contains(&1))
        .unwrap();
    let at = ds.mask.payload_offset() + exodus_opj::mask::HEAD + 3;
    b[at] = 7;
    let d = read_project(&b).unwrap();
    let w: Vec<_> = d
        .warnings
        .iter()
        .filter(|w| w.message.contains("mask block is not understood"))
        .collect();
    assert_eq!(w.len(), 1, "{:?}", d.warnings);
    assert!(w[0].message.contains("0x07") && w[0].message.contains("ordinary points"));
    let mut cols = Vec::new();
    fn all(f: &Folder, out: &mut Vec<Column>) {
        for w in &f.windows {
            if let Window::Workbook(b) = w {
                out.extend(b.sheets.iter().flat_map(|s| s.columns.iter().cloned()));
            }
        }
        for s in &f.folders {
            all(s, out);
        }
    }
    all(&d.project.root, &mut cols);
    assert!(cols.iter().any(|c| c.mask.is_unreadable()));
    let _ = r;
}

/// Every corpus file: two rows of one column of its first and last worksheet are masked, saved
/// and read back, then unmasked again. `to_bytes` itself compares every other record and the
/// whole project.
#[test]
fn corpus_masks_set_and_cleared_read_back() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(PathBuf::from) else {
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        })
        .collect();
    files.sort();
    // The debug build takes every eighth file.
    let every = if cfg!(debug_assertions) { 8 } else { 1 };
    let (mut ok, mut wrong, mut in_files) = (0usize, Vec::new(), 0usize);
    let mut refused: std::collections::BTreeMap<String, usize> = Default::default();
    for p in files.iter().step_by(every) {
        let b = std::fs::read(p).unwrap();
        let Ok(pe) = ProjectEdit::open(b.clone()) else {
            continue;
        };
        let mut cols = Vec::new();
        fn pick(f: &Folder, out: &mut Vec<(ColumnRef, usize)>) {
            for w in &f.windows {
                let Window::Workbook(b) = w else { continue };
                let Some(s) = b.sheets.first() else { continue };
                for c in s.columns.iter().take(1) {
                    let n = match &c.data {
                        ColumnData::Numeric(v) => v.len(),
                        ColumnData::Text(v) => v.len(),
                        ColumnData::Mixed(v) => v.len(),
                    };
                    let r = ColumnRef {
                        book: b.name.clone(),
                        book_id: b.id,
                        sheet: s.name.clone(),
                        column: c.name.clone(),
                    };
                    if n >= 3 && c.mask.is_empty() {
                        out.push((r, n));
                    }
                }
            }
            f.folders.iter().for_each(|s| pick(s, out));
        }
        pick(&pe.project().root, &mut cols);
        let mut any = false;
        let ends = [cols.first(), cols.last().filter(|_| cols.len() > 1)];
        for (r, n) in ends.into_iter().flatten() {
            let rows = [0u32, *n as u32 - 1];
            let mut pe = ProjectEdit::open(b.clone()).unwrap();
            let done = pe.set_mask(r, &rows).and_then(|()| pe.to_bytes());
            let out = match done {
                Ok(out) => out,
                Err(e) => {
                    let why = e.to_string();
                    let why = why.rsplit("} ").next().unwrap_or("").to_string();
                    *refused.entry(why).or_default() += 1;
                    continue;
                }
            };
            let after = read_project(&out).unwrap().project;
            let got = after.root.find_column(r).map(|c| c.mask.rows().to_vec());
            if got.as_deref() != Some(&rows) {
                wrong.push(format!("{}: masked {got:?}", p.display()));
                continue;
            }
            let mut pe = ProjectEdit::open(out).unwrap();
            match pe.set_mask(r, &[]).and_then(|()| pe.to_bytes()) {
                Ok(back) => {
                    let after = read_project(&back).unwrap().project;
                    let clear = after.root.find_column(r).is_some_and(|c| c.mask.is_empty());
                    if !clear {
                        wrong.push(format!("{}: still masked", p.display()));
                        continue;
                    }
                }
                Err(e) => {
                    wrong.push(format!("{}: unmask refused: {e}", p.display()));
                    continue;
                }
            }
            ok += 1;
            any = true;
        }
        in_files += usize::from(any);
    }
    eprintln!("masks: {ok} columns written and read back in {in_files} files; refused {refused:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
