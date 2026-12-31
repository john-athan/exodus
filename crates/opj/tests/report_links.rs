//! Report links over the real corpus (read only): `cell://[Book]FitLinear1!Parameters.Intercept.Value+Error`
//! resolves to the value in the report tree stored in the file. Skips with a notice when the
//! corpus is absent.

use exodus_opj::report::{LinkRef, Resolved, parse_link, read_reports};
use std::path::PathBuf;

fn bytes(name: &str) -> Option<Vec<u8>> {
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
        eprintln!("corpus absent: skipping");
        return None;
    };
    std::fs::read(dir.join(name)).ok()
}

fn link(l: &str) -> LinkRef {
    parse_link(l, "Table2", "Sheet1").unwrap()
}

/// An `.opju` keeps the trees after the project as runs; the link forms the cells hold.
#[test]
fn an_opju_report_resolves() {
    let Some(b) = bytes("14016517__Diffusion-related_simulations.opju") else {
        return;
    };
    let r = read_reports(&b);
    let get = |l: &str| r.resolve(&link(l));
    assert_eq!(
        get("cell://[taumezzi]FitLinear1!Notes.Equation"),
        Some(Resolved::Text("y = a + b*x".into()))
    );
    // The row's first name is the data fitted, its second the parameter.
    assert_eq!(
        get("cell://[taumezzi]FitLinear1!Parameters.Intercept.row_label"),
        Some(Resolved::Text("TmazzieMalato".into()))
    );
    assert_eq!(
        get("cell://[taumezzi]FitLinear1!Parameters.Intercept.row_label2"),
        Some(Resolved::Text("Intercept".into()))
    );
    assert_eq!(
        get("cell://[taumezzi]FitLinear1!Parameters.Intercept.Value+Error"),
        Some(Resolved::Pair(921.6306136483845, 9.478737281700624))
    );
    assert_eq!(
        get("cell://[taumezzi]FitLinear1!RegStats.C1.RSqCOD"),
        Some(Resolved::Number(0.9465414773874844))
    );
    assert_eq!(get("cell://[taumezzi]FitLinear1!Nope.C1.X"), None);
}

/// An `.opj` stores the same trees as plain text.
#[test]
fn an_opj_report_resolves() {
    let Some(b) = bytes("18058045__Nitric-Oxide-Analyzer.opj") else {
        return;
    };
    let r = read_reports(&b);
    assert!(!r.is_empty());
    let l = parse_link(
        "cell://[Book1]FitLinear5!Notes.Equation.row_label",
        "Book1",
        "S",
    )
    .unwrap();
    assert_eq!(r.resolve(&l), Some(Resolved::Text("Equation".into())));
}

fn resolved(name: &str, l: &str) -> Option<Option<Resolved>> {
    Some(read_reports(&bytes(name)?).resolve(&link(l)))
}

/// Reports run in one batch share their label: every sheet with it shows what they all say.
/// An entry that holds nothing (the F value of an ANOVA's error row) is an empty cell.
#[test]
fn sheets_of_one_batch_share_a_label() {
    let name = "19450268__Data.opju";
    let Some(slope) = resolved(
        name,
        "cell://[MRR]FitPolynomial1!Parameters.Intercept.Value",
    ) else {
        return;
    };
    assert!(matches!(slope, Some(Resolved::Number(_))));
    assert_eq!(
        slope,
        resolved(
            name,
            "cell://[ToolRa]FitPolynomial1!Parameters.Intercept.Value"
        )
        .unwrap()
    );
    assert_eq!(
        resolved(name, "cell://[MRR]FitPolynomial1!ANOVAs.Error1.FValue").unwrap(),
        Some(Resolved::Text(String::new()))
    );
}

/// A label in Chinese repeats its own characters, so it is nowhere in the file as written:
/// the sheet's LZ4 blocks are expanded to find it.
#[test]
fn a_packed_label_finds_its_sheet() {
    let l = "cell://[Book4]FitNL1!Notes.Model.row_label";
    let Some(got) = resolved("19151575__Fig3.opju", l) else {
        return;
    };
    assert!(got.is_some());
}

/// Copies of a tree number their embedded graph's picture anew; they are still one report.
/// The batch summary heads its columns with two lines.
#[test]
fn picture_numbers_and_second_column_labels() {
    let l = "cell://[Book1BAAHALA]FitLinear1!Summary.Intercept_Value.col_label2";
    if let Some(got) = resolved("22828403__Solubility Data.opju", l) {
        assert_eq!(got, Some(Resolved::Text("Value".into())));
    }
}

/// A link whose value the report holds is not counted as a cell left as text, and the cell
/// still holds the link: the file is saved with it.
#[test]
fn a_shown_link_is_no_warning() {
    let Some(b) = bytes("19450268__Data.opju") else {
        return;
    };
    let d = exodus_opj::read_project(&b).unwrap();
    let cells: Vec<_> = d
        .warnings
        .iter()
        .filter(|w| w.message.contains("cell formula(s) or link(s)"))
        .collect();
    assert!(cells.is_empty(), "{cells:?}");
    let stored = exodus_opj::cellformula::formula_cells(&d.project);
    assert!(stored.iter().any(|c| c.text.starts_with("cell://")));
}

#[test]
fn a_quoted_sheet_name() {
    let l = parse_link("cell://[B]\"Fig 2B FitLinear1\"!Notes.Weight", "", "").unwrap();
    assert_eq!(l.sheet, "fig 2b fitlinear1");
}

/// A repeat token of an `.opju` tree stands for three bytes more than it says: read with two,
/// a number loses a digit of each run (1.5888838... became 1.588838...). The value is the
/// slope of the log-log fit recomputed from the sheet's data.
#[test]
fn a_repeated_digit_is_not_lost() {
    let l = "cell://[Book9C]FitLinear5!Parameters.Slope.Value";
    if let Some(got) = resolved("19114867__PL.opju", l) {
        assert_eq!(got, Some(Resolved::Number(1.588_883_821_738_473_5)));
    }
}
