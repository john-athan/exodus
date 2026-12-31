//! Tick labels, label variables and plot colours on real corpus files, each as Origin's stored
//! thumbnail shows it. Each test skips with a notice when the corpus is absent and fails when
//! `EXODUS_REQUIRE_CORPUS=1`.

use exodus_model::{Categories, Folder, Graph, Rgba, Window};
use exodus_opj::{Decoded, read_project};
use std::path::PathBuf;

fn corpus_file(name: &str) -> Option<Decoded> {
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
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
        return None;
    };
    let bytes = std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    Some(read_project(&bytes).unwrap_or_else(|e| panic!("{name}: {e}")))
}

fn find<'a>(f: &'a Folder, name: &str) -> Option<&'a Graph> {
    f.windows
        .iter()
        .find_map(|w| match w {
            Window::Graph(g) if g.name == name => Some(g),
            _ => None,
        })
        .or_else(|| f.folders.iter().find_map(|s| find(s, name)))
}

fn graph<'a>(d: &'a Decoded, name: &str) -> &'a Graph {
    find(&d.project.root, name).unwrap_or_else(|| panic!("no graph {name}"))
}

fn said(d: &Decoded, graph: &str, part: &str) -> bool {
    d.warnings
        .iter()
        .any(|w| w.subject == graph && w.message.contains(part))
}

#[test]
fn a_reversed_axis_keeps_its_major_step() {
    let Some(d) = corpus_file("23984126__Raman TO-TM nova.opju") else {
        return;
    };
    let x = &graph(&d, "Graph8").layers[0].x;
    assert_eq!((x.from, x.to, x.major_step), (2000.0, 100.0, Some(200.0)));
}

#[test]
fn a_tick_dataset_byte_without_a_dataset_says_nothing() {
    let Some(d) = corpus_file("17568142__FigS4.opju") else {
        return;
    };
    assert!(!said(&d, "Graph1", "tick-indexed"));
}

#[test]
fn the_date_stamp_is_the_day_the_window_was_made() {
    let Some(d) = corpus_file("8161216__Deconvolution_sediments.opju") else {
        return;
    };
    let g = graph(&d, "GreenRiverseddecon");
    let has = |s: &str| {
        g.layers
            .iter()
            .flat_map(|l| l.texts.iter())
            .any(|t| t.text.contains(s))
    };
    assert!(has("2023-05-17") && !has("$(@D"));
    assert!(!said(&d, "GreenRiverseddecon", "@D"));
}

#[test]
fn an_automatic_line_colour_is_black() {
    let Some(d) = corpus_file("24531040__09_doksuri.opju") else {
        return;
    };
    let plots = &graph(&d, "Graph4").layers[0].plots;
    assert_eq!(plots[1].style.color, Rgba(0, 0, 0, 255));
    assert!(!said(&d, "Graph4", "colour not resolved"));
}

#[test]
fn a_symbol_without_edge_colour_is_drawn_in_its_fill() {
    let Some(d) = corpus_file("19160474__DySbTe_graphs.opju") else {
        return;
    };
    let style = &graph(&d, "Graph2").layers[0].plots[0].style;
    assert_eq!(style.color, Rgba(0x61, 0x9f, 0xc9, 255));
    assert_eq!(style.symbol_fill, Some(style.color));
    assert!(!said(&d, "Graph2", "colour not resolved"));
}

#[test]
fn decimal_commas_in_factors_and_formulas() {
    let Some(d) = corpus_file("18746519__source data.opju") else {
        return;
    };
    assert_eq!(graph(&d, "Graph28").layers[0].x.factor, Some(1.299));
    let y = &graph(&d, "Graph29").layers[0].y;
    assert_eq!(y.label_formula.as_deref(), Some("X+1.877"));
}

#[test]
fn a_factor_with_x_divides_nothing() {
    let Some(d) = corpus_file("22106814__All_Data_and_Graphs.opju") else {
        return;
    };
    assert_eq!(graph(&d, "Graph12").layers[0].y.factor, None);
    assert!(!said(&d, "Graph12", "axis factor"));
}

#[test]
fn acute_accents_as_primes_are_not_a_double_byte_text() {
    let Some(d) = corpus_file("14834599__Impedancia.opj") else {
        return;
    };
    assert!(!said(&d, "Graph1", "double-byte"));
}

#[test]
fn a_tick_label_table_names_both_rows() {
    let Some(d) = corpus_file("20995634__Fig2.opju") else {
        return;
    };
    let Some(Categories::Table { inner, outer }) = &graph(&d, "Graph4").layers[0].x.categories
    else {
        panic!("no table");
    };
    assert_eq!((inner.column.as_str(), outer.column.as_str()), ("B", "A"));
}

#[test]
fn a_tick_label_table_of_boxes_takes_their_column_headings() {
    let Some(d) = corpus_file("17853876__Figure_4_IOP_origin_flie.opju") else {
        return;
    };
    let x = &graph(&d, "IOPgraph").layers[0].x;
    assert_eq!(x.categories, Some(Categories::BoxTable));
}
