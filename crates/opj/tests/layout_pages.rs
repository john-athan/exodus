//! The corpus's layout pages (`docs/format/layout.md`). Skips when the corpus is not there.

use exodus_model::{Folder, Graph, Window};

fn graphs<'a>(f: &'a Folder, out: &mut Vec<&'a Graph>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            out.push(g);
        }
    }
    for s in &f.folders {
        graphs(s, out);
    }
}

/// File, layout pages, objects placed on them, objects resolved to a graph, pictures.
const FILES: &[(&str, usize, usize, usize, usize)] = &[
    ("17598552__Figure S3 + Figure 4.opju", 2, 6, 2, 0),
    ("18746519__source data.opju", 5, 16, 16, 21),
    ("19114867__PL.opju", 3, 22, 22, 0),
    ("20412964__FIGURE 1.opju", 1, 4, 4, 0),
    ("21914369__KPFM Data (Figure 6).opj", 1, 3, 3, 0),
    ("22077956__layout4.opju", 1, 3, 3, 0),
    ("22077956__layoutS3.opju", 1, 4, 4, 0),
    (
        "22304099__20260901_SULTs_amyloid-tracers_dataset.opju",
        3,
        19,
        19,
        6,
    ),
    ("22937353__AchE_docking.opju", 3, 13, 10, 1),
    ("23059953__STObare_PLV399_Fig6.opju", 2, 4, 4, 0),
    (
        "23059953__Trilayer-withPZT_PLV406-set2_FigS7.opju",
        1,
        8,
        8,
        0,
    ),
    ("23953876__Single  body comparison.opju", 1, 6, 6, 0),
    ("24104431__Agg-SSDPRollout_Fig7.opju", 1, 6, 6, 0),
];

#[test]
fn every_layout_page_of_the_corpus_is_read() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(std::path::PathBuf::from) else {
        assert!(std::env::var_os("EXODUS_REQUIRE_CORPUS").is_none());
        return;
    };
    for &(file, pages, placed, to_graphs, pictures) in FILES {
        let bytes = std::fs::read(dir.join(file)).expect(file);
        let d = exodus_opj::read_project(&bytes).expect(file);
        let mut all = Vec::new();
        graphs(&d.project.root, &mut all);
        let layouts: Vec<&&Graph> = all.iter().filter(|g| g.layout.is_some()).collect();
        let objects: Vec<_> = layouts
            .iter()
            .flat_map(|g| g.layout.iter().flatten())
            .collect();
        let resolved = objects
            .iter()
            .filter(|p| {
                all.iter()
                    .any(|g| Some(g.id) == p.window && g.layout.is_none())
            })
            .count();
        let drawn: usize = layouts
            .iter()
            .flat_map(|g| &g.layers)
            .map(|l| l.pictures.len())
            .sum();
        assert_eq!(
            (layouts.len(), objects.len(), resolved, drawn),
            (pages, placed, to_graphs, pictures),
            "{file}"
        );
        for p in objects {
            assert!(
                p.frame.width > 0.0 && p.frame.height > 0.0,
                "{file} {}",
                p.name
            );
        }
    }
}
