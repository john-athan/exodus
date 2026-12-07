//! Graph fidelity, round eleven: opposite-side tick labels, fills, contours, polar graphs and
//! embedded pictures, each against Origin's thumbnails. Each test skips with a notice when the
//! corpus is absent and fails when
//! `ORDINATE_REQUIRE_CORPUS=1`.

use ordinate_model::{Folder, Graph, Window};
use ordinate_opj::{Decoded, read_project};
use std::path::PathBuf;

fn corpus_file(name: &str) -> Option<Decoded> {
    let dir = std::env::var_os("ORDINATE_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    let Some(dir) = dir else {
        if std::env::var("ORDINATE_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("ORDINATE_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set ORDINATE_CORPUS)");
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

/// Labels on both sides of an axis, the far ones through the tick label formula `FT`: the
/// wavenumbers above the wavelength axis of `18667820` Graph44 (thumbnail: "23529 22222 21053
/// 20000 19048" under "Wavenumber (cm-1)"). Without a formula nothing is drawn there:
/// `19550276__Figures_v19` Graph4A shows no top labels, and `15300633` Graph1 hides the far
/// line, so its far labels are not shown either.
#[test]
fn far_labels_through_the_tick_label_formula() {
    let Some(d) = corpus_file("18667820__HBC-Naph-Anth_repository.opju") else {
        return;
    };
    let g = graph(&d, "Graph44");
    for l in &g.layers {
        let ol = l.x.opposite_labels.as_ref().expect("top labels");
        assert_eq!(ol.formula, "(10^7)/x");
        assert!(ol.title.starts_with("Wavenumber"), "{}", ol.title);
        assert!(l.y.opposite_labels.is_none());
    }
    let Some(d) = corpus_file("19550276__Figures_v19.opju") else {
        return;
    };
    let l = &graph(&d, "Graph4A").layers[0];
    assert!(l.x.opposite_labels.is_none() && l.y.opposite_labels.is_none());
    let Some(d) = corpus_file("15300633__Carbon_Trends_Paper_Data.opju") else {
        return;
    };
    assert!(graph(&d, "Graph1").layers[0].x.opposite_labels.is_none());
    // The near side borrowed the far title only for want of its own: with the far labels it
    // goes back to the top (`21128824` Graph21, top-left panel).
    let Some(d) = corpus_file("21128824__Phen_Anth_VIS_repository.opju") else {
        return;
    };
    let l = &graph(&d, "Graph21").layers[0];
    assert!(l.x.title.is_empty());
    assert!(
        l.x.opposite_labels
            .as_ref()
            .is_some_and(|o| o.title.starts_with("Wavenumber"))
    );
}

/// A picture pasted into a graph: `CVIMG` objects hold a PNG in a `6e 11 11 11` record.
/// `19114867__PL` Graph143 has two of them, side by side in the thumbnail.
#[test]
fn embedded_png_pictures_are_decoded() {
    let Some(d) = corpus_file("19114867__PL.opju") else {
        return;
    };
    let g = graph(&d, "Graph143");
    let pics: Vec<_> = g.layers.iter().flat_map(|l| &l.pictures).collect();
    assert_eq!(pics.len(), 2);
    for p in &pics {
        assert!(p.width > 0 && p.height > 0);
        assert_eq!(p.rgba.len(), 4 * p.width as usize * p.height as usize);
        assert!(p.to.0 > p.from.0 && p.to.1 > p.from.1);
    }
    assert!(
        !d.warnings
            .iter()
            .any(|w| w.subject == "Graph143" && w.message.contains("CVIMG"))
    );
}

/// Polar layers (header 0xAA bit 0x01) turn by bits 0x20 and 0x40: `19151575__Fig4` Graph7
/// (0x21) has 0 at the top and 90 at the right, a quarter circle; `21872405__Figure3abc` Graph3
/// (0x41) takes the radius from x (10 to 35 pm) and the angle from y (240 to 320 degrees), the
/// cloud low and right of the centre in its thumbnail.
#[test]
fn polar_layers_turn_as_their_header_says() {
    use ordinate_model::Polar;
    let Some(d) = corpus_file("19151575__Fig4.opju") else {
        return;
    };
    let l = &graph(&d, "Graph7").layers[0];
    assert_eq!(
        l.polar,
        Some(Polar {
            clockwise_from_top: true,
            radius_from_x: false
        })
    );
    assert_eq!((l.x.from, l.x.to), (0.0, 90.0));
    let Some(d) = corpus_file("21872405__Figure3abc.opju") else {
        return;
    };
    assert_eq!(
        graph(&d, "Graph3").layers[0].polar,
        Some(Polar {
            clockwise_from_top: false,
            radius_from_x: true
        })
    );
}

/// A column's fill pattern, curve header byte 0xCE: 3 draws rising lines (`22010537__MOD_inks`
/// Graph46, the "used" columns), 2 and 5 both diagonals (`20426478__Fig12-16` Fig16, the first
/// and third column of each group; the second is plain, 0).
#[test]
fn column_fill_patterns() {
    let Some(d) = corpus_file("20426478__Fig12-16.opju") else {
        return;
    };
    let plots = &graph(&d, "Fig16").layers[0].plots;
    let h: Vec<_> = plots
        .iter()
        .map(|p| p.style.hatch.map(|h| h.cross))
        .collect();
    assert_eq!(h, [Some(true), None, Some(true)]);
    let Some(d) = corpus_file("22010537__MOD_inks.opju") else {
        return;
    };
    let plots = &graph(&d, "Graph46").layers[0].plots;
    // Curves 2, 6 and 10 of six columns and their error bars.
    let h: Vec<_> = plots
        .iter()
        .map(|p| p.style.hatch.map(|h| h.cross))
        .collect();
    assert_eq!(h, [None, Some(false), None, Some(false), None, Some(false)]);
}
