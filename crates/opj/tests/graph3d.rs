//! 3D surface graphs of real files (`docs/format/graph3d.md`). Skips without the corpus.

use exodus_model::{Folder, Space, Window};
use exodus_opj::read_project;
use std::path::PathBuf;

fn collect(folder: &Folder, out: &mut Vec<(String, Space)>) {
    for w in &folder.windows {
        if let Window::Graph(g) = w {
            for l in &g.layers {
                if let Some(s) = &l.space {
                    out.push((g.name.clone(), (**s).clone()));
                }
            }
        }
    }
    for f in &folder.folders {
        collect(f, out);
    }
}

/// The 3D layers of a corpus file, by graph name; `None` without the corpus.
fn spaces(file: &str) -> Option<Vec<(String, Space)>> {
    let dir = std::env::var_os("EXODUS_CORPUS")?;
    let bytes = std::fs::read(PathBuf::from(dir).join(file)).ok()?;
    let p = read_project(&bytes).unwrap().project;
    let mut out = Vec::new();
    collect(&p.root, &mut out);
    Some(out)
}

#[test]
fn surfaces_of_the_two_corpus_files_are_read() {
    let Some(yang) = spaces("22065770__Yang_et_al_PRC_Source_Data_v1.opju") else {
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
        return;
    };
    assert_eq!(yang.len(), 8);
    for (name, s) in &yang {
        let v = s.view;
        assert!((v.azimuth - 307.0).abs() < 0.01, "{name}");
        assert!((v.elevation - 41.388).abs() < 0.001, "{name}");
        assert!((v.height - 0.797).abs() < 0.001, "{name}");
        assert_eq!(s.surfaces.len(), 1, "{name}");
        assert!(s.axes[2].shown == [false, false], "{name}");
    }
    let flat = yang.iter().filter(|(_, s)| s.surfaces[0].floor).count();
    assert_eq!(flat, 5);

    let fig7 = spaces("22932706__fig.7.opju").unwrap();
    assert_eq!(fig7.len(), 2);
    let s = &fig7[0].1;
    assert!((s.z.from - 0.081).abs() < 1e-9 && (s.z.to - 0.31).abs() < 1e-9);
    assert_eq!(s.z.major_step, Some(0.04));
    // The surface and its copy flat on the floor.
    let floors: Vec<bool> = s.surfaces.iter().map(|s| s.floor).collect();
    assert_eq!(floors, [false, true]);
}
