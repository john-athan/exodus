//! The importer on the synthetic files in `tests/fixtures`: each is a small file made by hand
//! (the workbook by a zip tool, so its entries are deflated, which the unit tests' stored
//! archives are not).

use ordinate_import::{
    ColType, Decimal, Delimiter, Encoding, HeaderRole, Limit, Settings, Shown, load,
};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn one(name: &str, s: &Settings) -> ordinate_import::Table {
    let mut l = load(&fixture(name), s, Limit::FULL).unwrap();
    assert_eq!(l.tables.len(), 1);
    l.tables.remove(0).1
}

#[test]
fn a_german_csv_with_a_units_row_and_dates() {
    let t = one("german.csv", &Settings::default());
    let r = t.resolved.as_ref().unwrap();
    assert_eq!(
        (r.delimiter, r.decimal, r.header_lines),
        (Delimiter::Semicolon, Decimal::Comma, 2)
    );
    assert_eq!(r.roles, [HeaderRole::LongName, HeaderRole::Units]);
    assert_eq!(t.rows, 3);
    assert_eq!(t.shown(1, 1), Shown::Number(2.5));
    // An empty cell of a numeric column is Origin's missing value.
    assert_eq!(t.shown(2, 1), Shown::Missing);
    assert_eq!(t.columns[2].ty, ColType::Date);
    let (Shown::Date(a), Shown::Date(b)) = (t.shown(0, 2), t.shown(1, 2)) else {
        panic!("dates expected");
    };
    assert!((b - a - (1.0 + 1.5 / 24.0)).abs() < 1e-9);
    let (ws, dates) = t.worksheet("german", &t.roles());
    assert_eq!(dates, ["C"]);
    assert_eq!(ws.columns[1].long_name, "Spannung");
    assert_eq!(ws.columns[1].units, "V");
}

#[test]
fn tsv_with_a_comment_line_and_units() {
    let t = one("units.tsv", &Settings::default());
    assert_eq!(t.resolved.as_ref().unwrap().header_lines, 2);
    assert_eq!(t.columns[2].ty, ColType::Text);
    assert_eq!(t.shown(1, 2), Shown::Text("bad"));
}

#[test]
fn utf16_and_latin1_files_read_the_same_text() {
    let a = one("utf16.txt", &Settings::default());
    assert_eq!(a.resolved.as_ref().unwrap().encoding, Encoding::Utf16Le);
    let b = one("latin1.csv", &Settings::default());
    assert_eq!(b.resolved.as_ref().unwrap().encoding, Encoding::Latin1);
    for t in [&a, &b] {
        assert_eq!(t.shown(0, 1), Shown::Text("M\u{e4}rz"));
        assert_eq!(t.shown(1, 1), Shown::Text("\u{dc}ber"));
        assert_eq!(t.shown(1, 0), Shown::Number(2.5));
    }
    // Asked for the wrong encoding, Latin-1 bytes are not valid UTF-8: said, not hidden.
    let wrong = one(
        "latin1.csv",
        &Settings {
            encoding: Some(Encoding::Utf8),
            ..Settings::default()
        },
    );
    assert!(wrong.problems.iter().any(|p| p.contains("not valid UTF-8")));
}

#[test]
fn a_deflated_workbook_with_two_sheets_formulas_and_dates() {
    let l = load(&fixture("deflated.xlsx"), &Settings::default(), Limit::FULL).unwrap();
    assert_eq!(l.tables.len(), 2);
    let (name, t) = &l.tables[0];
    assert_eq!(name, "Spectrum");
    assert_eq!(t.rows, 200);
    assert_eq!(
        t.header,
        [
            ["Wavelength", "Intensity", "Taken"],
            ["nm", "counts per s", ""]
        ]
    );
    assert_eq!(t.shown(0, 0), Shown::Number(400.0));
    assert_eq!(t.shown(199, 1), Shown::Number((400.0 + 199.0 * 0.5) * 2.0));
    assert_eq!(t.columns[2].ty, ColType::Date);
    assert!(
        t.problems
            .iter()
            .any(|p| p.contains("200 cells hold formulas") && p.contains("not the formulas"))
    );
    let (name, t) = &l.tables[1];
    assert_eq!(name, "Notes & log");
    assert_eq!(t.shown(0, 0), Shown::Text("M\u{fc}ller & Sohn"));
    assert_eq!(t.shown(0, 1), Shown::Text("checked"));
}

#[test]
fn a_workbook_preview_stops_early_and_a_broken_one_is_refused() {
    let l = load(
        &fixture("deflated.xlsx"),
        &Settings::default(),
        Limit {
            rows: 20,
            ..Limit::PREVIEW
        },
    )
    .unwrap();
    assert_eq!(l.tables[0].1.rows, 20);
    assert!(l.tables[0].1.truncated);
    // Cut in half: a zip with no end record.
    let b = std::fs::read(fixture("deflated.xlsx")).unwrap();
    let cut = std::env::temp_dir().join(format!("ordinate-cut-{}.xlsx", std::process::id()));
    std::fs::write(&cut, &b[..b.len() / 2]).unwrap();
    let e = load(&cut, &Settings::default(), Limit::FULL).unwrap_err();
    let _ = std::fs::remove_file(&cut);
    assert!(e.contains("not a zip"), "{e}");
}
