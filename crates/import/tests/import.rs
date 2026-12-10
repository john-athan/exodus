//! The importer on the synthetic files in `tests/fixtures`: each is a small file made by hand
//! (the workbook by a zip tool, so its entries are deflated, which the unit tests' stored
//! archives are not).

use exodus_import::xlsx::{XCell, XSheet};
use exodus_import::{
    ColType, Decimal, Delimiter, Encoding, HeaderRole, Limit, Settings, Shown, load, xls, xlsx,
};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn one(name: &str, s: &Settings) -> exodus_import::Table {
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
    let cut = std::env::temp_dir().join(format!("exodus-cut-{}.xlsx", std::process::id()));
    std::fs::write(&cut, &b[..b.len() / 2]).unwrap();
    let e = load(&cut, &Settings::default(), Limit::FULL).unwrap_err();
    let _ = std::fs::remove_file(&cut);
    assert!(e.contains("not a zip"), "{e}");
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

fn sheets(book: &xlsx::XBook) -> Vec<(&str, usize, &Vec<Vec<XCell>>)> {
    book.sheets
        .iter()
        .map(|s: &XSheet| (s.name.as_str(), s.rows, &s.cols))
        .collect()
}

/// The `.xls` that LibreOffice made from the `.xlsx` gives the same sheets as that `.xlsx`.
fn same_as_xlsx(stem: &str) -> xlsx::XBook {
    let a = xls::read(&bytes(&format!("{stem}.xls")), usize::MAX).unwrap();
    let b = xlsx::read(&bytes(&format!("{stem}.xlsx")), usize::MAX).unwrap();
    assert_eq!(sheets(&a), sheets(&b), "{stem}");
    a
}

#[test]
fn xls_strings_numbers_dates_booleans_formulas_and_sheets_match_the_xlsx() {
    let book = same_as_xlsx("mixed");
    assert_eq!(book.sheets.len(), 2);
    assert_eq!(book.sheets[1].name, "Second sheet");
    let s = &book.sheets[0];
    assert_eq!(s.cols[3][2], XCell::Text("TRUE".into()));
    assert!(matches!(s.cols[2][2], XCell::Date(_)));
    assert_eq!(s.cols[4][4], XCell::Text("Zo\u{eb} \u{20ac}5!".into()));
    assert!(s.notes.iter().any(|n| n.contains("hold formulas")));
}

#[test]
fn xls_in_the_1904_system_matches_the_xlsx() {
    let book = same_as_xlsx("epoch1904");
    let want = exodus_import::value::day_number(1904, 1, 1, 0.0).unwrap() + 40000.0;
    assert_eq!(book.sheets[0].cols[1][1], XCell::Date(want));
}

#[test]
fn an_sst_that_continues_over_records_matches_the_xlsx() {
    let b = bytes("longsst.xls");
    assert!(b.len() > 100_000);
    let book = same_as_xlsx("longsst");
    let s = &book.sheets[0];
    assert_eq!(s.rows, 1503);
    assert_eq!(s.cols[0][1500], XCell::Text("Q".repeat(9000)));
    assert_eq!(s.cols[0][1501], XCell::Text("W\u{20ac}".repeat(6000)));
    assert_eq!(s.cols[0][1502], XCell::Text("tail \u{fc}".into()));
}

#[test]
fn hidden_sheets_are_left_out_and_said() {
    let book = xls::read(&bytes("hidden.xls"), usize::MAX).unwrap();
    let names: Vec<_> = book.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Shown", "Last"]);
    assert!(book.notes.iter().any(|n| n.contains("hidden")));
}

#[test]
fn xls_written_by_excel() {
    // Apache POI test data: both date systems read to 2000-01-01.
    let jan1 = exodus_import::value::day_number(2000, 1, 1, 0.0).unwrap();
    let book = xls::read(&bytes("1904DateWindowing.xls"), usize::MAX).unwrap();
    assert_eq!(book.sheets[0].cols[0][0], XCell::Date(jan1));
    assert_eq!(book.sheets[0].cols[1][0], XCell::Date(jan1));
    let book = xls::read(&bytes("DateFormats.xls"), usize::MAX).unwrap();
    let s = &book.sheets[0];
    assert_eq!(s.rows, 5);
    assert_eq!(s.cols[0][0], XCell::Text("US date".into()));
    assert!(s.cols[1].iter().all(|c| matches!(c, XCell::Date(_))));
    let book = xls::read(&bytes("StringFormulas.xls"), usize::MAX).unwrap();
    assert_eq!(book.sheets[0].cols[0][0], XCell::Text("XYZ".into()));
    assert!(book.sheets[0].notes[0].contains("1 cells hold formulas"));
    let book = xls::read(&bytes("TwoSheetsOneHidden.xls"), usize::MAX).unwrap();
    assert_eq!(book.sheets.len(), 1);
    assert_eq!(book.sheets[0].name, "Sheet2");
}

#[test]
fn an_excel_95_workbook_is_read() {
    let book = xls::read(&bytes("testEXCEL_95.xls"), usize::MAX).unwrap();
    let s = &book.sheets[0];
    assert_eq!(s.name, "Feuil1");
    assert_eq!(
        s.cols[0][0],
        XCell::Text("Sample Excel Worksheet - Numbers and their Squares".into())
    );
    assert_eq!(s.cols[1][3], XCell::Text("Number".into()));
    assert_eq!(s.cols[2][8], XCell::Num(16.0));
}

#[test]
fn encrypted_workbooks_are_refused_with_their_reason() {
    for n in ["password.xls", "xor-encryption-abc.xls"] {
        let e = xls::read(&bytes(n), usize::MAX).unwrap_err();
        assert!(e.contains("password") && e.contains("xlsx"), "{n}: {e}");
    }
}

#[test]
fn a_compound_file_is_a_workbook_whatever_its_name() {
    let dir = std::env::temp_dir().join(format!("exodus-xls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for ext in ["dat", "csv", "xlsx", "xls"] {
        let p = dir.join(format!("renamed.{ext}"));
        std::fs::write(&p, bytes("mixed.xls")).unwrap();
        let l = load(&p, &Settings::default(), Limit::FULL).unwrap();
        assert_eq!(l.tables.len(), 2, "{ext}");
        assert_eq!(l.tables[0].0, "Data");
        // The same sheets as a `.xlsx` file gives: header lines, types, dates.
        let t = &l.tables[0].1;
        assert_eq!(t.header.len(), 2);
        assert_eq!(t.columns[2].ty, ColType::Date);
        assert_eq!(t.shown(0, 3), Shown::Text("TRUE"));
    }
    // A `.xls` that is plain text is read as text; one that is a web page is refused.
    let p = dir.join("text.xls");
    std::fs::write(&p, "a;b\n1;2\n3;4\n").unwrap();
    assert_eq!(
        load(&p, &Settings::default(), Limit::FULL).unwrap().tables[0]
            .1
            .rows,
        2
    );
    std::fs::write(&p, "<html><table></table></html>").unwrap();
    assert!(
        load(&p, &Settings::default(), Limit::FULL)
            .unwrap_err()
            .contains("web page")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_xls_preview_stops_early() {
    let b = bytes("longsst.xls");
    let l = exodus_import::load_workbook_bytes(
        &b,
        &Settings::default(),
        Limit {
            rows: 20,
            ..Limit::PREVIEW
        },
    )
    .unwrap();
    assert!(l.tables[0].1.truncated);
    assert_eq!(l.tables[0].1.rows, 20);
}
