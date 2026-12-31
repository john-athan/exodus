//! Embedded pictures, formulas and brackets of real files, each checked against Origin's
//! thumbnail. Each test skips with a notice when the corpus is absent.

use std::path::PathBuf;

use exodus_model::{Folder, Graph, Picture, ShapeKind, Window};
use exodus_opj::{Decoded, read_project};
use exodus_scene::Item;

fn corpus_file(name: &str) -> Option<Decoded> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        assert!(
            std::env::var("EXODUS_REQUIRE_CORPUS").is_err(),
            "EXODUS_REQUIRE_CORPUS is set but the corpus is absent"
        );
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

/// The pictures of a graph of a file; `None` without the corpus. No warning of the graph may
/// say that a picture, formula or bracket is left out.
fn pictures(file: &str, graph: &str) -> Option<(Vec<Picture>, Graph)> {
    let d = corpus_file(file)?;
    let left_out: Vec<_> = d
        .warnings
        .iter()
        .filter(|w| w.subject == graph)
        .filter(|w| {
            ["picture", "LaTeX", "bracket"]
                .iter()
                .any(|k| w.message.contains(k))
        })
        .collect();
    assert!(left_out.is_empty(), "{left_out:?}");
    let g = find(&d.project.root, graph).expect(graph).clone();
    let p = g.layers.iter().flat_map(|l| l.pictures.clone()).collect();
    Some((p, g))
}

fn items(p: &Picture) -> &[Item] {
    let scene = p.vector.as_ref().expect("a vector picture");
    assert!(scene.width > 0.0 && scene.height > 0.0);
    &scene.items
}

/// A metafile of paths and texts.
#[test]
fn a_metafile_is_played() {
    let Some((p, _)) = pictures("15110945__XRD.opju", "Graph4") else {
        return;
    };
    let drawn = items(&p[0]);
    assert!(drawn.iter().any(|i| matches!(i, Item::Path { .. })));
    assert!(drawn.iter().any(|i| matches!(i, Item::Text { .. })));
}

/// An EMF+ picture's plain records: a mask and a picture, both bitmaps.
#[test]
fn a_metafile_of_bitmaps_shows_them() {
    let Some((p, _)) = pictures("19550276__Figures_v19.opju", "Graph2") else {
        return;
    };
    assert_eq!(p.len(), 2);
    for p in &p {
        assert!(items(p).iter().any(|i| matches!(i, Item::Image { .. })));
    }
}

/// A formula is MathJax's SVG: outlines, filled black.
#[test]
fn a_latex_formula_is_drawn() {
    let Some((p, _)) = pictures("20328786__DATASET SOLMAT.opju", "Graph2") else {
        return;
    };
    assert!(items(&p[0]).len() > 10);
}

/// Pixels without a file around them, a JPEG, a PNG past 8192 pixels, and a bitmap with
/// colour masks.
#[test]
fn pasted_images_of_every_kind() {
    for (file, graph, n) in [
        ("20829855__Origin data.opju", "Figure5Graph", 1),
        ("21510529__Origin data.opju", "Graph7", 3),
        ("20394635__data_QCM2.opju", "Graph_Fig3b", 1),
        ("19533297__BandAlignment.opju", "Graph12", 1),
    ] {
        let Some((p, _)) = pictures(file, graph) else {
            continue;
        };
        assert_eq!(p.len(), n, "{file} {graph}");
        for p in &p {
            assert!(p.width > 0 && p.height > 0, "{file} {graph}");
            assert_eq!(p.rgba.len(), 4 * p.width as usize * p.height as usize);
        }
    }
}

/// Both kinds of bracket: a leg, the bar and a leg each.
#[test]
fn significance_brackets_are_lines() {
    for (file, graph, brackets) in [
        ("20412964__FIGURE 1.opju", "Graph6", 3),
        (
            "22852285__Static_mechanical_tests.opju",
            "Graph_SEA_Stepped",
            4,
        ),
    ] {
        let Some((_, g)) = pictures(file, graph) else {
            continue;
        };
        let lines = g
            .layers
            .iter()
            .flat_map(|l| &l.shapes)
            .filter(|s| s.kind == ShapeKind::Line)
            .count();
        assert!(lines >= 3 * brackets, "{graph}: {lines}");
    }
}
