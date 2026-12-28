//! Column widths written into corpus files and read back.

use std::path::PathBuf;

use exodus_model::{Column, ColumnRef, Folder, Window};
use exodus_opj::{ProjectEdit, read_project};

/// The first worksheet column of the project and what names it.
fn first(f: &Folder) -> Option<(ColumnRef, Column)> {
    for w in &f.windows {
        if let Window::Workbook(b) = w
            && let Some(s) = b.sheets.first()
            && let Some(c) = s.columns.first()
        {
            let r = ColumnRef {
                book: b.name.clone(),
                book_id: b.id,
                sheet: s.name.clone(),
                column: c.name.clone(),
            };
            return Some((r, c.clone()));
        }
    }
    f.folders.iter().find_map(first)
}

#[test]
fn a_width_written_is_read_back() {
    let dir = std::env::var_os("EXODUS_CORPUS").map(PathBuf::from);
    let Some(entries) = dir.and_then(|d| std::fs::read_dir(d).ok()) else {
        eprintln!("skipped: no corpus");
        return;
    };
    let (mut written, mut refused) = (0, Vec::new());
    for path in entries.flatten().map(|e| e.path()) {
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
        if !ext.eq_ignore_ascii_case("opj") && !ext.eq_ignore_ascii_case("opju") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let Ok(mut pe) = ProjectEdit::open(bytes) else {
            continue;
        };
        let Some((r, c)) = first(&pe.original().project.root) else {
            continue;
        };
        let width = c.width.wrapping_add(33).max(1);
        match pe.set_column_width(&r, width).and_then(|()| pe.to_bytes()) {
            Ok(out) => {
                let after = read_project(&out).unwrap().project;
                let (_, now) = first(&after.root).unwrap();
                assert_eq!(now.width, width, "{}", path.display());
                written += 1;
            }
            Err(e) => refused.push(e.to_string()),
        }
    }
    eprintln!("written {written}, refused {}: {refused:?}", refused.len());
    assert!(written > 400);
}

/// The columns a file marks hidden are those its own preview leaves out.
#[test]
fn hidden_columns_are_read_as_the_preview_shows_them() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
        return;
    };
    let path = std::path::Path::new(&dir).join("19160428__ErSbTe-graphs.opju");
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let project = exodus_opj::read_project(&bytes).expect("reads").project;
    let hidden = project
        .root
        .all_windows()
        .into_iter()
        .find_map(|w| match w {
            exodus_model::Window::Workbook(b) if b.name == "Book1" => Some(
                b.sheets[0]
                    .columns
                    .iter()
                    .filter(|c| c.hidden)
                    .map(|c| c.name.clone())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        });
    assert_eq!(hidden.expect("Book1"), ["C", "F", "I", "L"]);
}
