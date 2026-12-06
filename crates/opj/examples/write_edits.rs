//! Writes an edited copy of each `.opj` or `.opju` given, for checks outside this crate (proof
//! d of `docs/saving.md`: liborigin reads the written `.opj` files).
//!
//!   cargo run --release -p ordinate-opj --example write_edits -- OUT_DIR FILE...
//!
//! Each file gets one edit set on the first column the writer can edit: cell 1 becomes 42.5,
//! two rows are appended (1.5 and the missing value), long name and units become "Zeit" and
//! "s", and a column `ZZ` of three values is added after the sheet's last column. A file the
//! writer refuses is reported and skipped. Copies keep the file name; the inputs are only read.

use ordinate_model::{Cell, ColumnData, ColumnRef, Designation, Folder, MISSING, Window};
use ordinate_opj::ProjectEdit;
use std::path::PathBuf;

fn columns(f: &Folder, out: &mut Vec<(ColumnRef, ColumnData)>) {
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
                        c.data.clone(),
                    ));
                }
            }
        }
    }
    for s in &f.folders {
        columns(s, out);
    }
}

fn cells(d: &ColumnData) -> Vec<Cell> {
    match d {
        ColumnData::Numeric(v) => v.iter().map(|&x| Cell::Number(x)).collect(),
        ColumnData::Text(v) => v.iter().map(|s| Cell::Text(s.clone())).collect(),
        ColumnData::Mixed(v) => v.clone(),
    }
}

fn edit(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let probe = ProjectEdit::open(bytes.clone()).map_err(|e| e.to_string())?;
    let mut cols = Vec::new();
    columns(&probe.project().root, &mut cols);
    let mut last = String::from("no column");
    for (r, d) in cols {
        let mut e = ProjectEdit::open(bytes.clone()).map_err(|e| e.to_string())?;
        let mut c = cells(&d);
        if c.is_empty() {
            c.push(Cell::Empty);
        }
        c[0] = Cell::Number(42.5);
        c.extend([Cell::Number(1.5), Cell::Number(MISSING)]);
        let run = (|| {
            e.set_values(&r, &ColumnData::Mixed(c))?;
            e.set_label(&r, Some("Zeit"), Some("s"), None)?;
            e.add_column(
                r.book_id,
                &r.sheet,
                "ZZ",
                Designation::Y,
                &ColumnData::Numeric(vec![0.5, -2.0, 1e10]),
            )?;
            e.to_bytes()
        })();
        match run {
            Ok(out) => return Ok(out),
            Err(err) => last = err.to_string(),
        }
    }
    Err(last)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().expect("usage: write_edits OUT_DIR FILE..."));
    std::fs::create_dir_all(&out).expect("output folder");
    let (mut ok, mut refused) = (0, 0);
    for f in args {
        let p = PathBuf::from(&f);
        let bytes = std::fs::read(&p).expect("readable input");
        match edit(bytes) {
            Ok(b) => {
                let dst = out.join(p.file_name().expect("a file name"));
                assert!(dst != p, "would overwrite the input");
                std::fs::write(&dst, b).expect("written");
                ok += 1;
            }
            Err(e) => {
                eprintln!("refused {f}: {e}");
                refused += 1;
            }
        }
    }
    eprintln!("written: {ok}, refused: {refused}");
}
