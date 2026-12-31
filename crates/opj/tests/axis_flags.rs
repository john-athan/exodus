//! Origin's "Reverse" box of an axis scale (`docs/format/axis.md`, "Reverse"): read, and kept
//! when the axis is edited and saved.

use exodus_model::{AxisSide, Folder, Graph, Window, WindowId};
use exodus_opj::{GraphAxis, ProjectEdit, read_project};
use std::path::PathBuf;

fn corpus(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        });
    match dir.and_then(|d| std::fs::read(d.join(name)).ok()) {
        Some(b) => Some(b),
        None => {
            assert!(
                std::env::var("EXODUS_REQUIRE_CORPUS").map_or(true, |v| v != "1"),
                "EXODUS_REQUIRE_CORPUS=1 but {name} is absent"
            );
            eprintln!("corpus absent: skipping {name}");
            None
        }
    }
}

fn graph<'a>(f: &'a Folder, name: &str) -> Option<&'a Graph> {
    f.windows
        .iter()
        .find_map(|w| match w {
            Window::Graph(g) if g.name == name => Some(g),
            _ => None,
        })
        .or_else(|| f.folders.iter().find_map(|f| graph(f, name)))
}

fn read(bytes: &[u8], name: &str) -> (WindowId, Graph) {
    let d = read_project(bytes).unwrap();
    let g = graph(&d.project.root, name).unwrap();
    (g.id, g.clone())
}

#[test]
fn the_reverse_box_turns_the_axis_and_moves_the_other_one() {
    // file, graph, x from and to, y from and to, x side, y side
    for (file, name, x, y, xs, ys) in [
        (
            "21913898__Figure.opju",
            "Graph6",
            (205.0, 95.0),
            (2.15, 2.26),
            AxisSide::Bottom,
            AxisSide::Left,
        ),
        (
            "22010537__MOD_inks.opju",
            "Graph1",
            (973.0, 930.0),
            (6000.0, 28000.0),
            AxisSide::Bottom,
            AxisSide::Left,
        ),
        // From above To and ticked: the two cancel, and the y axis moved across by the whole
        // frame is back on the left.
        (
            "19550276__Figures_v19.opju",
            "Graph22",
            (1e-17, 2e-12),
            (0.048, 0.3),
            AxisSide::Bottom,
            AxisSide::Left,
        ),
        (
            "17878083__Fig.S8.opju",
            "Graph9",
            (10.0, 100000.0),
            (0.1, -1.2),
            AxisSide::Bottom,
            AxisSide::Left,
        ),
    ] {
        let Some(bytes) = corpus(file) else { continue };
        let l = &read(&bytes, name).1.layers[0];
        let near = |a: f64, b: f64| (a - b).abs() <= b.abs() * 1e-9;
        assert!(
            near(l.x.from, x.0) && near(l.x.to, x.1),
            "{file} x {}",
            l.x.from
        );
        assert!(
            near(l.y.from, y.0) && near(l.y.to, y.1),
            "{file} y {}",
            l.y.from
        );
        assert_eq!((l.x.side, l.y.side), (xs, ys), "{file}");
    }
}

#[test]
fn a_range_set_on_a_ticked_axis_reads_back_as_set() {
    for (file, name, axis) in [
        ("21913898__Figure.opju", "Graph6", GraphAxis::X),
        ("17878083__Fig.S8.opju", "Graph9", GraphAxis::Y),
        ("19550276__Figures_v19.opju", "Graph22", GraphAxis::X),
    ] {
        let Some(bytes) = corpus(file) else { continue };
        let (id, before) = read(&bytes, name);
        let old = &before.layers[0];
        let a = if axis == GraphAxis::X { &old.x } else { &old.y };
        // The other way round, which is what the app's "reversed" box does.
        let (from, to) = (a.to, a.from);
        let mut edit = ProjectEdit::open(bytes.clone()).unwrap();
        edit.set_axis_range(id, 0, axis, from, to).unwrap();
        let saved = edit.to_bytes().unwrap();
        let after = read(&saved, name).1;
        let new = &after.layers[0];
        let b = if axis == GraphAxis::X { &new.x } else { &new.y };
        assert_eq!((b.from, b.to), (from, to), "{file}");
        assert_eq!((new.x.side, new.y.side), (old.x.side, old.y.side), "{file}");
    }
}
