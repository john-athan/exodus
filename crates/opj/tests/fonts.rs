//! The fonts a file names, read and written on real corpus files. Each test skips with a notice
//! when the corpus is absent and fails when `EXODUS_REQUIRE_CORPUS=1`.

use exodus_model::{Folder, Font, Graph, Rgba, TextLabel, Window};
use exodus_opj::{GraphAxis, ProjectEdit, read_project};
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

fn graphs<'a>(f: &'a Folder, out: &mut Vec<&'a Graph>) {
    out.extend(f.windows.iter().filter_map(|w| match w {
        Window::Graph(g) => Some(g),
        _ => None,
    }));
    for s in &f.folders {
        graphs(s, out);
    }
}

/// `g` with every font taken out: what a change of font must leave as it was.
fn without_fonts(g: &Graph) -> Graph {
    let mut g = g.clone();
    for l in &mut g.layers {
        for a in [&mut l.x, &mut l.y] {
            (a.title_font, a.label_font) = (None, None);
        }
        for t in l.texts.iter_mut().chain(l.legend.iter_mut()) {
            t.font = None;
        }
    }
    g
}

/// The font a test asks for: one the object does not have.
fn other(font: Option<Font>) -> Option<Font> {
    if font == TIMES { ARIAL } else { TIMES }
}

/// Every corpus file: the title and label fonts of both axes, the first text and the legend of
/// the first layer of every graph are changed, saved and read back. What the writer refuses is
/// counted; what it writes reads back as asked, with nothing else of the graph changed.
#[test]
fn corpus_fonts_read_back_as_set() {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("lists the corpus")
        .map(|e| e.expect("an entry").path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
        })
        .collect();
    files.sort();
    let (mut set, mut refused, mut unsaved, mut wrong) = (0usize, 0usize, 0usize, Vec::new());
    for path in files {
        let bytes = std::fs::read(&path).expect("reads the file");
        let Ok(before) = read_project(&bytes) else {
            continue;
        };
        let Ok(mut edit) = ProjectEdit::open(bytes) else {
            continue;
        };
        let mut all = Vec::new();
        graphs(&before.project.root, &mut all);
        let mut want: Vec<Graph> = Vec::new();
        let mut here = 0usize;
        for g in all {
            let Some(l) = g.layers.first() else { continue };
            if g.id.is_none() {
                continue;
            }
            let mut w = g.clone();
            let mut note = |r: Result<(), exodus_opj::Error>| match r {
                Ok(()) => {
                    here += 1;
                    true
                }
                Err(_) => {
                    refused += 1;
                    false
                }
            };
            for (axis, a) in [(GraphAxis::X, &l.x), (GraphAxis::Y, &l.y)] {
                let (title, label) = (other(a.title_font), other(a.label_font));
                let t = note(edit.set_axis_title_font(g.id, 0, axis, title));
                let n = note(edit.set_axis_label_font(g.id, 0, axis, label));
                let wa = if axis == GraphAxis::X {
                    &mut w.layers[0].x
                } else {
                    &mut w.layers[0].y
                };
                if t {
                    wa.title_font = title;
                }
                if n {
                    wa.label_font = label;
                }
            }
            if let Some(t) = l.texts.first() {
                let f = other(t.font);
                if note(edit.set_text_font(g.id, 0, Some(0), f)) {
                    w.layers[0].texts[0].font = f;
                }
            }
            if let Some(t) = &l.legend {
                let f = other(t.font);
                if note(edit.set_text_font(g.id, 0, None, f))
                    && let Some(wl) = &mut w.layers[0].legend
                {
                    wl.font = f;
                }
            }
            want.push(w);
        }
        if here == 0 {
            continue;
        }
        let Ok(written) = edit.to_bytes() else {
            unsaved += here;
            continue;
        };
        set += here;
        let after = read_project(&written).expect("reads what it wrote");
        let mut got = Vec::new();
        graphs(&after.project.root, &mut got);
        for w in want {
            let name = format!("{} {}", path.display(), w.name);
            let Some(g) = got.iter().find(|g| g.id == w.id) else {
                wrong.push(format!("{name}: gone"));
                continue;
            };
            if fonts_of(g) != fonts_of(&w) {
                wrong.push(format!("{name}: {:?} not {:?}", fonts_of(g), fonts_of(&w)));
            } else if format!("{:?}", without_fonts(g)) != format!("{:?}", without_fonts(&w)) {
                wrong.push(format!("{name}: something else changed"));
            }
        }
    }
    eprintln!(
        "fonts: {set} set and read back, {refused} refused, {unsaved} in files that would not write, wrong {}",
        wrong.len()
    );
    assert!(wrong.is_empty(), "{:#?}", &wrong[..wrong.len().min(20)]);
}

/// The fonts of the objects the sweep changes.
fn fonts_of(g: &Graph) -> ([Option<Font>; 4], Option<Font>, Option<Font>) {
    let l = &g.layers[0];
    (
        [
            l.x.title_font,
            l.x.label_font,
            l.y.title_font,
            l.y.label_font,
        ],
        l.texts.first().and_then(|t| t.font),
        l.legend.as_ref().and_then(|t| t.font),
    )
}
