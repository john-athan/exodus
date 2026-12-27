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
