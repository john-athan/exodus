//! Tests over the real corpus (read only). They skip with a notice when it is absent and fail
//! when `ORDINATE_REQUIRE_CORPUS=1`.

use ordinate_model::{ColumnData, ColumnRef, MISSING, Window};
use ordinate_opj::{Opj, RecordFile, read_project};
use std::path::PathBuf;

fn corpus_files() -> Option<Vec<PathBuf>> {
    let dir = std::env::var_os("ORDINATE_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        if std::env::var("ORDINATE_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("ORDINATE_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set ORDINATE_CORPUS)");
        return None;
    };
    let mut v = Vec::new();
    for d in [dir.clone(), dir.join("reader-tests")] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("opj")) {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    Some(v)
}

#[test]
fn every_opj_round_trips_byte_for_byte() {
    let Some(files) = corpus_files() else { return };
    let mut n = 0;
    for p in &files {
        let b = std::fs::read(p).unwrap();
        let rf = RecordFile::parse(&b).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(rf.to_bytes() == b, "{} does not round trip", p.display());
        n += 1;
    }
    eprintln!("round-tripped {n} files");
    assert!(n > 0);
}

#[test]
fn every_opj_decodes() {
    let Some(files) = corpus_files() else { return };
    for p in &files {
        let b = std::fs::read(p).unwrap();
        read_project(&b).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    }
}

/// Editing one column changes that dataset's records and nothing else.
#[test]
fn editing_a_column_touches_only_its_dataset() {
    let Some(files) = corpus_files() else { return };
    let mut edited = 0;
    for p in files.iter().take(40) {
        let b = std::fs::read(p).unwrap();
        let before = Opj::parse(&b).unwrap();
        let proj = before.project().unwrap().project;
        let mut target = None;
        fn find(f: &ordinate_model::Folder, out: &mut Option<(ColumnRef, Vec<f64>)>) {
            for w in &f.windows {
                if let Window::Workbook(wb) = w {
                    for s in &wb.sheets {
                        for c in &s.columns {
                            if let (None, ColumnData::Numeric(v)) = (&*out, &c.data)
                                && !v.is_empty()
                            {
                                {
                                    *out = Some((
                                        ColumnRef {
                                            book: wb.name.clone(),
                                            book_id: wb.id,
                                            sheet: s.name.clone(),
                                            column: c.name.clone(),
                                        },
                                        v.clone(),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            for s in &f.folders {
                find(s, out);
            }
        }
        find(&proj.root, &mut target);
        let Some((r, mut v)) = target else { continue };
        v[0] = 42.5;
        v.push(MISSING);
        let mut after = Opj::parse(&b).unwrap();
        if after
            .set_column(&r, &ColumnData::Numeric(v.clone()))
            .is_err()
        {
            continue;
        }
        let out = after.to_bytes();
        // The edit reads back.
        let again = Opj::parse(&out).unwrap();
        assert_eq!(again.to_bytes(), out);
        let (a, o) = (before.records(), again.records());
        let changed: Vec<usize> = (0..a.datasets.len())
            .filter(|&i| a.datasets[i] != o.datasets[i])
            .collect();
        assert_eq!(changed.len(), 1, "{}", p.display());
        // Everything else is equal.
        assert_eq!(
            (
                &a.version_line,
                &a.global,
                &a.windows,
                &a.parameters,
                &a.notes,
                &a.tree,
                &a.tail
            ),
            (
                &o.version_line,
                &o.global,
                &o.windows,
                &o.parameters,
                &o.notes,
                &o.tree,
                &o.tail
            )
        );
        // And the bytes before the dataset are identical.
        let di = changed[0];
        let start = a.datasets[di].header.offset;
        assert_eq!(&b[..start], &out[..start]);
        let tail = a.tail.len();
        assert_eq!(&b[b.len() - tail..], &out[out.len() - tail..]);
        edited += 1;
    }
    assert!(edited > 0);
}
