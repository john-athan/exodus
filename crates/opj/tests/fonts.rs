//! The fonts a file names, read and written on real corpus files. Each test skips with a notice
//! when the corpus is absent and fails when `EXODUS_REQUIRE_CORPUS=1`.

use exodus_model::{Folder, Font, Graph, Rgba, TextLabel, Window};
use exodus_opj::{ProjectEdit, read_project};
use std::path::PathBuf;

fn corpus_file(name: &str) -> Option<Vec<u8>> {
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
    Some(std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")))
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

fn graph(bytes: &[u8], name: &str) -> Graph {
    let d = read_project(bytes).expect("reads");
    find(&d.project.root, name)
        .unwrap_or_else(|| panic!("no graph {name}"))
        .clone()
}

/// The fonts of the first layer: x title and labels, y title and labels, legend.
fn fonts(g: &Graph) -> [Option<Font>; 5] {
    let l = &g.layers[0];
    [
        l.x.title_font,
        l.x.label_font,
        l.y.title_font,
        l.y.label_font,
        l.legend.as_ref().and_then(|t| t.font),
    ]
}

const TIMES: Option<Font> = Some(Font::TimesNewRoman);
const ARIAL: Option<Font> = Some(Font::Arial);

/// Records on real files. `22077956__layout4.opju` Graph16 sets its y title, legend and texts
/// in Times New Roman and Origin's preview draws them so; `23762278` sets Arial by name.
#[test]
fn texts_titles_and_tick_labels_read_their_font() {
    for (file, name, want) in [
        (
            "22077956__layout4.opju",
            "Graph16",
            [None, None, TIMES, None, TIMES],
        ),
        (
            "8350600__Fig_11.opj",
            "Graph2",
            [TIMES, TIMES, TIMES, TIMES, None],
        ),
        ("23762278__1. From UC-1 to OC-3.opju", "Graph1", [ARIAL; 5]),
    ] {
        let Some(b) = corpus_file(file) else { return };
        assert_eq!(fonts(&graph(&b, name)), want, "{file} {name}");
    }
}

/// A text the writer adds reads back in the font asked for, whatever the copied object has.
#[test]
fn an_added_text_keeps_its_font() {
    for (file, name) in [
        ("22077956__layout4.opju", "Graph16"),
        ("8350600__Fig_11.opj", "Graph2"),
    ] {
        let Some(mut b) = corpus_file(file) else {
            return;
        };
        for font in [TIMES, ARIAL, None] {
            let g = graph(&b, name);
            let mut edit = ProjectEdit::open(b).expect("opens");
            let label = TextLabel {
                text: "font".into(),
                x: 0.3,
                y: 0.2,
                size: 12.0,
                rotation: 0.0,
                color: Rgba(0, 0, 0, 255),
                font,
                frame: None,
                sample_length: 0.0,
                sample_width: 0.0,
            };
            let at = edit.add_text(g.id, 0, &label).expect("adds");
            b = edit.to_bytes().expect("writes");
            assert_eq!(graph(&b, name).layers[0].texts[at].font, font, "{file}");
        }
    }
}
