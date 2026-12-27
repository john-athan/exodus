//! Column formulas: what the reader finds in the corpus, and that the writer replaces, adds
//! and clears them (`docs/format/column-formula.md`). Corpus tests skip when the corpus is
//! absent; `EXODUS_REQUIRE_CORPUS=1` makes them fail.

use exodus_model::{ColumnRef, Folder, SetFormula, Window};
use exodus_opj::{ProjectEdit, read_project};
use std::path::PathBuf;

fn corpus_files() -> Vec<PathBuf> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        assert!(
            std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") == false,
            "EXODUS_REQUIRE_CORPUS=1 but the corpus is absent"
        );
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
        return Vec::new();
    };
    let mut v = Vec::new();
    for d in [dir.clone(), dir.join("reader-tests")] {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
            {
                v.push(p);
            }
        }
    }
    v.sort();
    v
}

/// Every worksheet column with its formula.
fn columns(f: &Folder, out: &mut Vec<(ColumnRef, Option<SetFormula>)>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            for s in &b.sheets {
                for c in &s.columns {
                    let r = ColumnRef {
                        book: b.name.clone(),
                        book_id: b.id,
                        sheet: s.name.clone(),
                        column: c.name.clone(),
                    };
                    out.push((r, c.formula.as_deref().cloned()));
                }
            }
        }
    }
    for s in &f.folders {
        columns(s, out);
    }
}

#[derive(Default, Debug)]
struct Tally {
    files_with: usize,
    columns: usize,
    files_written: usize,
    replaced: usize,
    added: usize,
    cleared: usize,
    refused: std::collections::BTreeMap<String, usize>,
}

#[test]
fn corpus_formulas_are_read_replaced_added_and_cleared() {
    let mut t = Tally::default();
    for path in corpus_files() {
        let bytes = std::fs::read(&path).unwrap();
        let Ok(d) = read_project(&bytes) else {
            continue;
        };
        let mut all = Vec::new();
        columns(&d.project.root, &mut all);
        let with = all.iter().filter(|c| c.1.is_some()).count();
        if with == 0 {
            continue;
        }
        t.files_with += 1;
        t.columns += with;
        let Ok(mut pe) = ProjectEdit::open(bytes) else {
            *t.refused
                .entry("file not opened for writing".into())
                .or_default() += 1;
            continue;
        };
        let mut want: Vec<(ColumnRef, Option<SetFormula>)> = Vec::new();
        let note = |e: exodus_opj::Error, t: &mut Tally| {
            let why = e.to_string();
            let short: String = why.chars().take(70).collect();
            *t.refused.entry(short).or_default() += 1;
        };
        // Clear the first formula, lengthen the others.
        for (k, (c, f)) in all.iter().filter(|c| c.1.is_some()).enumerate() {
            let new = (k > 0).then(|| {
                let mut f = f.clone().unwrap();
                f.formula = format!("{} + 0 * col(A) + 0.000000000000000000000000", f.formula);
                f
            });
            match pe.set_column_formula(c, new.as_ref()) {
                Ok(()) => {
                    if new.is_some() {
                        t.replaced += 1;
                    } else {
                        t.cleared += 1;
                    }
                    want.push((c.clone(), new));
                }
                Err(e) => note(e, &mut t),
            }
        }
        if let Some((c, _)) = all.iter().find(|c| c.1.is_none()) {
            let new = Some(SetFormula {
                rows: Some((2, 5)),
                ..SetFormula::new("col(A)*2")
            });
            match pe.set_column_formula(c, new.as_ref()) {
                Ok(()) => {
                    t.added += 1;
                    want.push((c.clone(), new));
                }
                Err(e) => note(e, &mut t),
            }
        }
        if want.is_empty() {
            continue;
        }
        let out = pe
            .to_bytes()
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        t.files_written += 1;
        let back = read_project(&out).unwrap();
        // The warnings' offsets move with the bytes; what they say does not.
        let said = |w: &[exodus_opj::Warning]| {
            w.iter()
                .map(|w| (w.subject.clone(), w.message.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            said(&back.warnings),
            said(&d.warnings),
            "{}",
            path.display()
        );
        let mut got = Vec::new();
        columns(&back.project.root, &mut got);
        assert_eq!(got.len(), all.len(), "{}", path.display());
        for ((c, before), (_, after)) in all.iter().zip(&got) {
            let expect = want.iter().find(|w| w.0 == *c).map_or(before, |w| &w.1);
            assert_eq!(after, expect, "{}: {c:?}", path.display());
        }
    }
    eprintln!("{t:#?}");
}
