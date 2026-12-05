//! Graph fidelity on real corpus files: axis factors, per-plot offsets, symbols, colours,
//! legends, axis sides. Each test skips with a notice when the corpus is absent and fails when
//! `ORDINATE_REQUIRE_CORPUS=1`.

use ordinate_model::{AxisSide, Folder, Graph, Rgba, Symbol, Window};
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

/// The stacked XRD patterns of 6194713 Figure 5: each plot has its own offset (0x1CA of the
/// curve header), the y labels are divided by 10000 ("Intensity x10^4"), and the legend lists
/// the plots in its own order, top right inside the frame.
#[test]
fn xrd_hyd_offsets_factor_and_legend() {
    let Some(d) = corpus_file("6194713__Figure_5_spectra.opj") else {
        return;
    };
    let g = graph(&d, "XRD_hyd");
    let l = &g.layers[0];
    let offsets: Vec<f64> = l.plots.iter().map(|p| p.y_offset).collect();
    assert_eq!(offsets, [0.0, 9573.5, 31632.0]);
    let names: Vec<&str> = l.plots.iter().map(|p| p.name.as_str()).collect();
    // The plots as liborigin lists them (tools/oracle.sh: CURVE lines B, D, F).
    assert_eq!(names, ["XRDhyd_B", "XRDhyd_D", "XRDhyd_F"]);
    assert_eq!(l.y.factor, Some(10000.0));
    assert_eq!(l.x.factor, None);
    assert_eq!(
        (l.x.from, l.x.to, l.y.from, l.y.to),
        (4.0, 40.0, -10000.0, 90000.0)
    );
    let legend = l.legend.as_ref().expect("legend");
    assert_eq!(legend.text, "\\l(3) %(3)\r\n\\l(2) %(2)\r\n\\l(1) %(1)");
    // Top-left corner of the legend: right part of the x range, near the top of y.
    assert!(legend.x > 28.0 && legend.x < 31.0, "{}", legend.x);
    assert!(legend.y > 85000.0 && legend.y < 90000.0, "{}", legend.y);
}

/// BBICS results: pulse widths are stored in seconds and labelled in ns through the OL factor
/// `1e-9`; the legend has a header line (`LET_th`) before its plot lines.
#[test]
fn bbics_factor_and_legend_header() {
    let Some(d) = corpus_file("7350396__BBICS_results.opj") else {
        return;
    };
    let l = &graph(&d, "Graph2").layers[0];
    assert_eq!(l.y.factor, Some(1e-9));
    assert_eq!(l.y.title, "\\b(SET pulse width (ns))");
    let legend = l.legend.as_ref().expect("legend");
    assert!(legend.text.starts_with("\\b(LET)\\-(\\b(th))"));
    assert_eq!(legend.text.matches("\\l(").count(), 5);
    // Double-Y: the second layer draws its y axis at the right and its x axis at the top
    // with the tick labels hidden.
    let l1 = &graph(&d, "Graph3").layers[1];
    assert_eq!((l1.x.side, l1.y.side), (AxisSide::Top, AxisSide::Right));
    assert!(l1.x.tick_labels_hidden && !l1.y.tick_labels_hidden);
    // This layer has no factor annotation; its column already holds ns.
    assert_eq!(l1.y.factor, None);
    let l0 = &graph(&d, "Graph3").layers[0];
    assert_eq!((l0.x.side, l0.y.side), (AxisSide::Bottom, AxisSide::Left));
    assert!(!l0.x.tick_labels_hidden && !l0.y.tick_labels_hidden);
}

/// Origin's default symbol and colour increments, as stored for the 16 plots of ARCHIFLUO
/// Figure 2b: shape indices 1 to 10 and 15 to 19, colour indices 0 to 15.
#[test]
fn symbol_and_colour_increments() {
    let Some(d) = corpus_file(
        "6559355__ANR__ARCHIFLUO_ICMCB_Article_Micromachines_Figure2b_opj_datas_2020-10-21_V01.opj",
    ) else {
        return;
    };
    let l = &graph(&d, "Graph1").layers[0];
    let symbols: Vec<Symbol> = l.plots.iter().take(10).map(|p| p.style.symbol).collect();
    assert_eq!(
        symbols,
        [
            Symbol::Square,
            Symbol::Circle,
            Symbol::TriangleUp,
            Symbol::TriangleDown,
            Symbol::Diamond,
            Symbol::TriangleLeft,
            Symbol::TriangleRight,
            Symbol::Hexagon,
            Symbol::FivePointStar,
            Symbol::Pentagon,
        ]
    );
    let colours: Vec<Rgba> = l.plots.iter().take(8).map(|p| p.style.color).collect();
    assert_eq!(
        colours,
        [
            Rgba(0, 0, 0, 255),
            Rgba(255, 0, 0, 255),
            Rgba(0, 0, 255, 255),
            Rgba(255, 0, 255, 255),
            Rgba(0, 128, 0, 255),
            Rgba(0, 0, 128, 255),
            Rgba(128, 0, 255, 255),
            Rgba(128, 0, 128, 255),
        ]
    );
    assert!(l.plots.iter().all(|p| !p.style.symbol_hollow));
    assert!(
        !d.warnings.iter().any(
            |w| w.message.contains("symbol shape") || w.message.contains("colour not resolved")
        ),
        "{:?}",
        d.warnings
    );
}

/// Line plots store shape 0 and draw no symbol; open symbols (interior 1) are hollow.
#[test]
fn line_plots_have_no_symbol_and_open_symbols_are_hollow() {
    let Some(d) = corpus_file("7393125__Fig2.opj") else {
        return;
    };
    let l = &graph(&d, "Graph7").layers[0];
    let hollow: Vec<(Symbol, bool)> = l
        .plots
        .iter()
        .filter(|p| p.style.symbol != Symbol::None)
        .map(|p| (p.style.symbol, p.style.symbol_hollow))
        .collect();
    assert!(!hollow.is_empty());
    assert!(hollow.iter().all(|(_, h)| *h), "{hollow:?}");
    let Some(d) = corpus_file("5149116__Fig_7a.opj") else {
        return;
    };
    let g = graph(&d, "comp_char");
    assert!(
        g.layers[0]
            .plots
            .iter()
            .all(|p| p.style.symbol == Symbol::None)
    );
    assert!(
        d.warnings
            .iter()
            .all(|w| !w.message.contains("symbol shape"))
    );
}

/// Every graph in the corpus: no plot colour is left unresolved because of the palette, and
/// every factor annotation the corpus holds evaluates.
#[test]
fn palette_and_factors_resolve_across_the_corpus() {
    let Some(dir) = std::env::var_os("ORDINATE_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir())
    else {
        if std::env::var("ORDINATE_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("ORDINATE_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set ORDINATE_CORPUS)");
        return;
    };
    let mut n = 0;
    for sub in [dir.clone(), dir.join("reader-tests")] {
        let Ok(rd) = std::fs::read_dir(&sub) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("opj")) {
                continue;
            }
            let d = read_project(&std::fs::read(&p).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            for w in &d.warnings {
                assert!(
                    !w.message.contains("palette") && !w.message.contains("axis factor"),
                    "{}: {}: {}",
                    p.display(),
                    w.subject,
                    w.message
                );
            }
            n += 1;
        }
    }
    assert!(n > 0);
}

/// Error bars name the y dataset of their plot (curve header 0x23) and may be stored before
/// their plots. Origin numbers legend plots counting the error bars, so `\l(5)` of the stored
/// legend is the model's first plot.
#[test]
fn error_bars_find_their_plot_and_legends_follow_the_model_numbering() {
    let Some(d) = corpus_file("5014790__Appendix_Figure_26.opj") else {
        return;
    };
    // Layer 2 holds four error bars, then their four plots.
    let l = &graph(&d, "Graph3").layers[1];
    assert_eq!(l.plots.len(), 4);
    assert!(l.plots.iter().all(|p| p.y_error.is_some()), "{:?}", l.plots);
    // Each error column sits right of its plot's y column in the same sheet.
    for p in &l.plots {
        let e = p.y_error.as_ref().unwrap();
        assert_eq!((&e.book, &e.sheet), (&p.y.book, &p.y.sheet));
    }
    let legend = l.legend.as_ref().expect("legend").text.clone();
    assert!(
        legend.starts_with("\\l(1) Wild-type Dim\r\n\\l(2) "),
        "{legend}"
    );
    assert!(legend.contains("\\l(4) \\i(hdc"), "{legend}");
    let Some(d) = corpus_file("4950197__ISI_25_uM_DEX_washing-on-GABAergic_neurons_13Cells.opj")
    else {
        return;
    };
    let l = &graph(&d, "Graph3").layers[0];
    assert_eq!(l.plots.len(), 8);
    assert!(l.plots.iter().all(|p| p.y_error.is_some()));
    assert!(d.warnings.iter().all(|w| !w.message.contains("error bar")));
}
