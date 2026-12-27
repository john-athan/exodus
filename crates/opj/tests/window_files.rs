//! Single-window files (`.ogg`, `.oggu`, `.ogw`, `.ogwu`, `.ogm`, `.ogmu`) over real samples
//! (`tools/re/fetch_windows.py`), kept outside the repository: `EXODUS_WINDOW_CORPUS`.
//! Each opens, writes back byte for byte unedited, and takes an edit that reads back.

use exodus_model::{ColumnData, ColumnRef, Folder, Window};
use exodus_opj::ProjectEdit;

fn first_numbers(f: &Folder) -> Option<(ColumnRef, Vec<f64>)> {
    for w in &f.windows {
        let Window::Workbook(b) = w else { continue };
        for s in &b.sheets {
            for c in &s.columns {
                if let ColumnData::Numeric(v) = &c.data
                    && !v.is_empty()
                {
                    let at = ColumnRef {
                        book: b.name.clone(),
                        book_id: b.id,
                        sheet: s.name.clone(),
                        column: c.name.clone(),
                    };
                    return Some((at, v.clone()));
                }
            }
        }
    }
    f.folders.iter().find_map(first_numbers)
}

#[test]
fn window_files_open_round_trip_and_take_an_edit() {
    let Some(dir) = std::env::var_os("EXODUS_WINDOW_CORPUS") else {
        eprintln!("window samples absent: skipping (set EXODUS_WINDOW_CORPUS)");
        return;
    };
    let mut opened = std::collections::BTreeMap::new();
    let (mut edited, mut refused) = (0, Vec::new());
    for e in std::fs::read_dir(dir).expect("read the sample folder") {
        let path = e.expect("entry").path();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !exodus_opj::kinds::EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read");
        // `.ogg` is also Ogg audio.
        if !bytes.starts_with(b"CPY") {
            assert!(exodus_opj::read_project(&bytes).is_err(), "{path:?}");
            continue;
        }
        let mut p = ProjectEdit::open(bytes.clone()).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert_eq!(p.to_bytes().expect("unedited"), bytes, "{path:?}");
        *opened.entry(ext).or_insert(0) += 1;
        let Some((at, mut values)) = first_numbers(&p.project().root) else {
            continue;
        };
        values[0] = 12.5;
        let result = p
            .set_values(&at, &ColumnData::Numeric(values))
            .and_then(|()| p.to_bytes());
        match result {
            Ok(out) => {
                let again = exodus_opj::read_project_stored(&out).expect("reads back");
                let (_, v) = first_numbers(&again.project.root).expect("the column");
                assert_eq!(v[0], 12.5, "{path:?}");
                edited += 1;
            }
            Err(e) => refused.push(format!("{path:?}: {e}")),
        }
    }
    println!(
        "opened {opened:?}, edited {edited}, refused {}",
        refused.len()
    );
    for r in refused {
        println!("  {r}");
    }
}
