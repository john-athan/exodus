//! The colours of a colour-mapped plot written into the file (`ProjectEdit::set_plot_color_map`,
//! `docs/saving.md`).
//!
//! Every colour map of the corpus files up to [`MAX_BYTES`] gets its bands reversed on a fresh
//! session. The written file is read back by a fresh reader. Counts: written, refused with a
//! reason (grouped), wrong (must be 0). Skips when the corpus is absent. Run in release under
//! `tools/re/memcap.sh 8000`.

use exodus_model::{ColorMap, Folder, Window};
use exodus_opj::{ProjectEdit, read_project};
use std::collections::BTreeMap;
use std::path::PathBuf;

const MAX_BYTES: u64 = 40_000_000;

fn corpus_files() -> Vec<PathBuf> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("EXODUS_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping");
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let p = e.path();
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju"))
                && e.metadata().is_ok_and(|m| m.len() <= MAX_BYTES)
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

fn maps(f: &Folder, out: &mut Vec<(exodus_model::WindowId, usize, usize, ColorMap)>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            for (l, layer) in g.layers.iter().enumerate() {
                for (k, p) in layer.plots.iter().enumerate() {
                    if let Some(m) = &p.style.color_map {
                        out.push((g.id, l, k, m.clone()));
                    }
                }
            }
        }
    }
    for s in &f.folders {
        maps(s, out);
    }
}

#[test]
fn colour_maps_of_the_corpus_take_new_colours_or_say_why_not() {
    let (mut written, mut wrong) = (BTreeMap::<&str, usize>::new(), Vec::new());
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    for path in corpus_files() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let format = if name.to_ascii_lowercase().ends_with("opj") {
            "opj"
        } else {
            "opju"
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(project) = read_project(&bytes) else {
            continue;
        };
        let mut all = Vec::new();
        maps(&project.project.root, &mut all);
        if all.is_empty() {
            continue;
        }
        let Ok(mut edit) = ProjectEdit::open(bytes) else {
            continue;
        };
        let mut done = Vec::new();
        for (graph, layer, plot, map) in all.into_iter().take(12) {
            let mut want = map.clone();
            want.fills.reverse();
            if want == map {
                continue;
            }
            match edit.set_plot_color_map(graph, layer, plot, &want) {
                Ok(()) => done.push((graph, layer, plot, want)),
                Err(e) => *refused.entry(format!("{format}: {e}")).or_default() += 1,
            }
        }
        if done.is_empty() {
            continue;
        }
        let out = match edit.to_bytes().and_then(|o| edit.verify(&o).map(|()| o)) {
            Ok(o) => o,
            Err(e) => {
                wrong.push(format!("{name}: {e}"));
                continue;
            }
        };
        let back = read_project(&out).unwrap();
        let mut now = Vec::new();
        maps(&back.project.root, &mut now);
        for d in done {
            if now.contains(&d) {
                *written.entry(format).or_default() += 1;
            } else {
                wrong.push(format!(
                    "{name}: {:?} layer {} does not read back",
                    d.0, d.1
                ));
            }
        }
    }
    eprintln!("written {written:?}");
    for (why, n) in &refused {
        eprintln!("refused {n}: {why}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
