//! New matrix windows in real files: every corpus file that holds a matrix gets one added,
//! read back, renamed and deleted. Skips without the corpus.

use exodus_model::{Folder, MISSING, MatrixBook, MatrixSheet, Window, WindowId};
use exodus_opj::{ProjectEdit, TreeEdit, apply_tree_edit, read_project};
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for e in read.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        {
            out.push(p);
        }
    }
}

/// Every window but matrices named `without`, as name and content without ids.
fn others(f: &Folder, path: &str, without: &str, out: &mut Vec<String>) {
    for w in &f.windows {
        if w.name() == without {
            continue;
        }
        out.push(match w {
            Window::Matrix(m) => format!(
                "{path}{} {} {:?}",
                m.name,
                m.label,
                m.sheets
                    .iter()
                    .map(|s| (
                        &s.name,
                        s.rows,
                        s.columns,
                        bits(&s.values)
                            .iter()
                            .fold(0u64, |a, &b| a.wrapping_mul(31).wrapping_add(b))
                    ))
                    .collect::<Vec<_>>()
            ),
            Window::Workbook(b) => format!("{path}{} {:?}", b.name, b.sheets.len()),
            Window::Graph(g) => format!("{path}{} {}", g.name, g.layers.len()),
            Window::Note(n) => format!("{path}{} {}", n.name, n.text),
        });
    }
    for s in &f.folders {
        others(s, &format!("{path}{}/", s.name), without, out);
    }
}

fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|v| v.to_bits()).collect()
}

fn book(name: &str, plain: bool, sheets: usize) -> MatrixBook {
    let (rows, columns) = (7, 11);
    MatrixBook {
        id: WindowId::NONE,
        name: name.into(),
        label: "Gaussian, sigma 2 px".into(),
        sheets: (0..sheets)
            .map(|k| {
                let mut values: Vec<f64> = (0..rows * columns)
                    .map(|i| (i as f64 - 30.5) / 7.0 + k as f64)
                    .collect();
                values[3] = MISSING;
                values[5] = 1.0e-300;
                values[6] = -0.0;
                MatrixSheet {
                    name: format!("MSheet{}", k + 1),
                    rows,
                    columns,
                    values,
                    x: if plain {
                        (1.0, columns as f64)
                    } else {
                        (-0.566, 2.566)
                    },
                    y: if plain {
                        (1.0, rows as f64)
                    } else {
                        (10.0, -1.25e-7)
                    },
                }
            })
            .collect(),
    }
}

/// The matrix called `name` reads back as `want`, bit for bit.
fn check(bytes: &[u8], want: &MatrixBook) -> Result<WindowId, String> {
    let got = read_project(bytes).map_err(|e| e.to_string())?.project;
    let all = got.root.all_windows();
    let Some(Window::Matrix(m)) = all.iter().find(|w| w.name() == want.name) else {
        return Err(format!("no matrix {}", want.name));
    };
    if m.label != want.label || m.sheets.len() != want.sheets.len() {
        return Err("name, comment or sheet count differ".into());
    }
    for (a, b) in want.sheets.iter().zip(&m.sheets) {
        if (&a.name, a.rows, a.columns, a.x, a.y) != (&b.name, b.rows, b.columns, b.x, b.y)
            || bits(&a.values) != bits(&b.values)
        {
            return Err(format!(
                "sheet {} differs: {:?} {}x{} {:?} {:?}",
                a.name, b.name, b.rows, b.columns, b.x, b.y
            ));
        }
    }
    Ok(m.id)
}

#[test]
fn a_new_matrix_reads_back_in_every_file_that_holds_one() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(PathBuf::from) else {
        assert!(std::env::var_os("EXODUS_REQUIRE_CORPUS").is_none());
        eprintln!("no corpus: skipped");
        return;
    };
    let mut all = Vec::new();
    files(&dir, &mut all);
    all.sort();
    let (mut holding, mut written, mut refused, mut wrong) = (0, 0, 0, Vec::new());
    for path in all {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(read) = read_project(&bytes) else {
            continue;
        };
        if !read
            .project
            .root
            .all_windows()
            .iter()
            .any(|w| matches!(w, Window::Matrix(_)))
        {
            continue;
        }
        holding += 1;
        let into_folder: Vec<String> = read
            .project
            .root
            .folders
            .first()
            .map(|f| vec![f.name.clone()])
            .unwrap_or_default();
        let add = |want: &MatrixBook, folder: &[String]| -> Result<Vec<u8>, String> {
            let mut pe = ProjectEdit::open(bytes.clone()).map_err(|e| e.to_string())?;
            pe.add_matrix(want, folder).map_err(|e| e.to_string())?;
            pe.to_bytes().map_err(|e| e.to_string())
        };
        // An XY mapping of its own where the file can hold one, else 1..=n.
        let (mut want, mut got) = (book("MBookX1", false, 1), None);
        let mut why = String::new();
        for (plain, sheets, folder) in [(false, 1, &[][..]), (true, 1, &[][..])] {
            want = book("MBookX1", plain, sheets);
            match add(&want, folder) {
                Ok(out) => {
                    got = Some((out, plain));
                    break;
                }
                Err(e) => why = e,
            }
        }
        let Some((out, plain)) = got else {
            refused += 1;
            eprintln!("REFUSED {name}: {why}");
            continue;
        };
        written += 1;
        let mut fail = |what: &str, e: String| wrong.push(format!("{name}: {what}: {e}"));
        let id = match check(&out, &want) {
            Ok(id) => id,
            Err(e) => {
                fail("read back", e);
                continue;
            }
        };
        let list = |b: &[u8], without: &str| {
            let mut v = Vec::new();
            others(&read_project(b).unwrap().project.root, "", without, &mut v);
            v
        };
        if list(&bytes, "MBookX1") != list(&out, "MBookX1") {
            fail("other windows", "differ".into());
        }
        // Two sheets, in the first folder.
        let two = book("MBookX2", plain, 2);
        match add(&two, &into_folder) {
            Ok(out) => {
                if let Err(e) = check(&out, &two) {
                    fail("two sheets", e);
                }
            }
            Err(e) => eprintln!("two sheets or folder refused {name}: {e}"),
        }
        // Renamed and deleted the normal way.
        let rename = TreeEdit::ShortName {
            id,
            name: "Renamed1".into(),
        };
        match apply_tree_edit(out.clone(), &rename) {
            Ok(a) => {
                let mut moved = want.clone();
                moved.name = "Renamed1".into();
                if let Err(e) = check(&a.bytes, &moved) {
                    fail("rename", e);
                }
            }
            Err(e) => eprintln!("rename refused {name}: {e}"),
        }
        match apply_tree_edit(out.clone(), &TreeEdit::DeleteWindow { id }) {
            Ok(a) => {
                if list(&a.bytes, "") != list(&bytes, "") {
                    fail("delete", "the windows are not the file's again".into());
                }
            }
            Err(e) => eprintln!("delete refused {name}: {e}"),
        }
        eprintln!("written {name}{}", if plain { " (1..=n only)" } else { "" });
    }
    eprintln!(
        "files with a matrix {holding}, written {written}, refused {refused}, wrong {}",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}
