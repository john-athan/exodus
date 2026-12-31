//! Origin's two Y axes in one layer: the right axis's scale and the plots drawn against it.
//! Reads corpus files by their public names; skips where `EXODUS_CORPUS` has none.

use exodus_model::{Folder, Graph, Layer, Window};
use exodus_opj::{GraphAxis, ProjectEdit, read_project};
use std::path::PathBuf;

fn graph<'a>(f: &'a Folder, name: &str) -> Option<&'a Graph> {
    f.windows
        .iter()
        .find_map(|w| match w {
            Window::Graph(g) if g.name == name => Some(g),
            _ => None,
        })
        .or_else(|| f.folders.iter().find_map(|f| graph(f, name)))
}

fn layer(file: &str, name: &str) -> Option<Layer> {
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    let bytes = std::fs::read(dir.join(file)).ok()?;
    let project = read_project(&bytes).expect("reads").project;
    let g = graph(&project.root, name).expect("the graph");
    Some(g.layers[0].clone())
}

#[test]
fn a_right_axis_of_the_layer_has_its_own_scale() {
    for (file, graph, range) in [
        ("23257341__D3.opju", "Graph4", [0.0, 300.0]),
        ("23257341__D3.opju", "Graph1", [-8.0, 10.0]),
        ("20394635__data_QCM.opju", "Graphkin2", [0.0, 225.0]),
        ("23731328__figure5.opju", "Graph4", [0.0, 1.2]),
    ] {
        let Some(l) = layer(file, graph) else {
            continue;
        };
        let right = l.right_y.expect("a right axis");
        assert_eq!([right.from, right.to], range, "{file} {graph}");
        assert!(!l.y.opposite.shown, "{file} {graph}");
        let marked = l.plots.iter().filter(|p| p.style.right_y).count();
        assert!(marked > 0 && marked < l.plots.len(), "{file} {graph}");
    }
}

#[test]
fn trellis_panels_are_named_as_missing() {
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    let Ok(bytes) = std::fs::read(dir.join("18760052__thesis.opju")) else {
        return;
    };
    let warnings = read_project(&bytes).expect("reads").warnings;
    let said = |g: &str| {
        warnings.iter().any(|w| {
            w.message.starts_with("trellis panels (split by Book1_") && w.subject.contains(g)
        })
    };
    assert!(said("Graph23") && said("Graph24") && said("Graph25"));
    assert!(!said("Graph29"));
}

#[test]
fn exchanged_axes_are_read() {
    for (file, name, at, want) in [
        ("19151392__Fig4.opju", "Graph15", 1, true),
        ("19151392__Fig4.opju", "Graph15", 0, false),
    ] {
        let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
            || {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                    .join("Downloads/opju-corpus")
            },
            PathBuf::from,
        );
        let Ok(bytes) = std::fs::read(dir.join(file)) else {
            continue;
        };
        let project = read_project(&bytes).expect("reads").project;
        let g = graph(&project.root, name).expect("the graph");
        assert_eq!(g.layers[at].exchanged, want, "{file} {name} layer {at}");
    }
}

#[test]
fn the_left_axis_is_saved_and_the_right_one_stays() {
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    for (file, name) in [
        ("23257341__D3.opju", "Graph4"),
        ("20394635__data_QCM.opju", "Graphkin2"),
        ("23731328__figure5.opju", "Graph4"),
    ] {
        let Ok(bytes) = std::fs::read(dir.join(file)) else {
            continue;
        };
        let read = |b: &[u8]| {
            let project = read_project(b).expect("reads").project;
            let g = graph(&project.root, name).expect("the graph");
            (g.id, g.layers[0].clone())
        };
        let (id, old) = read(&bytes);
        let (from, to) = (old.y.from - 1.0, old.y.to + 3.0);
        let mut edit = ProjectEdit::open(bytes.clone()).expect("opens");
        edit.set_axis_range(id, 0, GraphAxis::Y, from, to)
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        let saved = edit.to_bytes().expect("saves");
        let new = read(&saved).1;
        assert_eq!((new.y.from, new.y.to), (from, to), "{file}");
        assert_eq!(new.right_y, old.right_y, "{file}");
        assert!(
            (new.plots.iter().map(|p| p.style.right_y))
                .eq(old.plots.iter().map(|p| p.style.right_y)),
            "{file}"
        );
    }
}
