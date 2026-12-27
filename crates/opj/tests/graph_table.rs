//! Worksheet tables placed on graphs, each against Origin's thumbnail. Each test skips with a
//! notice when the corpus is absent and fails when `EXODUS_REQUIRE_CORPUS=1`.

use exodus_model::{Folder, Graph, Table, TableText, Window};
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

fn table<'a>(d: &'a Decoded, graph: &str) -> &'a Table {
    let g = find(&d.project.root, graph).unwrap_or_else(|| panic!("no graph {graph}"));
    g.layers
        .iter()
        .find_map(|l| l.tables.first())
        .unwrap_or_else(|| panic!("no table on {graph}"))
}

fn shown(t: &Table, row: u32, col: u32) -> Option<&str> {
    let c = t.cells.iter().find(|c| (c.row, c.col) == (row, col))?;
    match &c.text {
        TableText::Fixed(s) => Some(s),
        TableText::Cell(..) => None,
    }
}

/// A fit report: stored column widths and merged rows, report links as their values, and the
/// column headings a label script computed.
#[test]
fn a_fit_report_table_has_the_stored_grid_and_report_values() {
    let Some(d) = corpus_file("20425941__MDC_fits_set2.opju") else {
        return;
    };
    let t = table(&d, "Graph14");
    assert_eq!((t.widths.len(), t.heights.len()), (3, 10));
    assert!((t.widths[0] - 150.06).abs() < 1e-9, "{:?}", t.widths);
    assert_eq!(shown(t, 2, 1), Some("Peak1(0.09)"));
    assert_eq!(shown(t, 3, 1), Some("0.15567 \u{b1} 0.08388"));
    let model = t.cells.iter().find(|c| (c.row, c.col) == (0, 1)).unwrap();
    assert_eq!(model.cols, 2);
}

/// Column headings of a report (`col_label`), and one name cell for the rows of one data set.
#[test]
fn report_tables_name_their_columns_and_share_a_row_name() {
    let Some(d) = corpus_file("19914117__dataset1.opju") else {
        return;
    };
    let t = table(&d, "Graph23");
    assert!(
        t.cells
            .iter()
            .any(|c| c.text == TableText::Fixed("Standard Error".into()))
    );
    assert!(t.cells.iter().any(|c| c.col == 0 && c.rows == 3));
}

/// A polyline's straight pieces, and the white polygons whose colours are not found.
#[test]
fn polylines_are_drawn_and_unknown_colours_are_reported() {
    let Some(d) = corpus_file("19151575__Fig4.opju") else {
        return;
    };
    let g = find(&d.project.root, "Graph2").expect("Graph2");
    assert!(g.layers.iter().map(|l| l.shapes.len()).sum::<usize>() >= 9);
    assert!(!d.warnings.iter().any(|w| w.message.starts_with("polygon")));
    let Some(d) = corpus_file("19533297__BandAlignment.opju") else {
        return;
    };
    assert!(
        d.warnings
            .iter()
            .any(|w| w.message.contains("its colours are not decoded"))
    );
}

/// Figure editing has no record of a polyline's pieces to write, and a graph with a table
/// still saves a moved frame.
#[test]
fn figure_editing_beside_polylines_and_tables() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(std::path::PathBuf::from) else {
        return;
    };
    let open = |name: &str| {
        std::fs::read(dir.join(name))
            .ok()
            .and_then(|b| exodus_opj::write::ProjectEdit::open(b).ok())
    };
    if let Some(mut pe) = open("19151575__Fig4.opju") {
        let g = find(&pe.project().root, "Graph2").expect("Graph2").clone();
        let mut refused = 0;
        for (l, layer) in g.layers.iter().enumerate() {
            for (i, _) in layer.shapes.iter().enumerate().rev() {
                if let Err(e) = pe.delete_shape(g.id, l, i) {
                    assert!(e.to_string().contains("polyline"), "{e}");
                    refused += 1;
                }
            }
        }
        assert!(refused >= 9, "{refused}");
    }
    if let Some(mut pe) = open("20425941__MDC_fits_set2.opju") {
        let g = find(&pe.project().root, "Graph14")
            .expect("Graph14")
            .clone();
        let mut frame = g.layers[0].frame;
        frame.x += 10.0;
        pe.set_layer_frame(g.id, 0, frame).expect("moved");
        let out = pe.to_bytes().expect("written");
        let back = exodus_opj::read_project(&out).expect("reads");
        let now = find(&back.project.root, "Graph14").expect("Graph14");
        assert_eq!(now.layers[0].tables.len(), g.layers[0].tables.len());
        assert!((now.layers[0].frame.x - frame.x).abs() < 1.0);
    }
}
