//! Graph fidelity on real corpus files: axis factors, per-plot offsets, symbols, colours,
//! legends, axis sides. Each test skips with a notice when the corpus is absent and fails when
//! `EXODUS_REQUIRE_CORPUS=1`.

use exodus_model::{AxisPosition, AxisSide, Folder, Graph, Rgba, Symbol, Window};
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
    // Top-left corner of the legend as a fraction of the frame: in the right third, just
    // below the top (x 28 to 31 of 4..40, y 85000 to 90000 of -10000..90000).
    assert!(legend.x > 0.66 && legend.x < 0.75, "{}", legend.x);
    assert!(legend.y > 0.0 && legend.y < 0.05, "{}", legend.y);
    assert_eq!(legend.size, 22.0);
}

/// The per-plot X offset (0x1AA): five runs that all start at time 0, drawn one beside the
/// other. And the Y factor (0x1C2) with its offset (0x1CA) of the Urbach tails.
#[test]
fn plot_x_offsets_and_y_factors() {
    if let Some(d) = corpus_file("22131617__All plots.opju") {
        let got: Vec<f64> = graph(&d, "Graph2B").layers[0]
            .plots
            .iter()
            .map(|p| p.x_offset.round())
            .collect();
        assert_eq!(got, [31.0, 90.0, 0.0, 119.0, 62.0]);
    }
    if let Some(d) = corpus_file("19114867__Urbach.opju") {
        let p = &graph(&d, "Graph11").layers[0].plots[0];
        assert!(
            p.y_factor
                .is_some_and(|f| (f - 0.013174601685).abs() < 1e-9)
        );
        assert!((p.y_offset - 0.013712612141).abs() < 1e-9);
    }
}

/// A layer that stores no curve record while its legend names nine says so, instead of
/// calling the nine deleted.
#[test]
fn a_layer_without_curve_records_says_so() {
    let name = "18551232__THx-CNx-paper_fsTAS_data_published_2026-02_ZENODO_v1.0.opju";
    let Some(d) = corpus_file(name) else {
        return;
    };
    assert!(graph(&d, "Graph8").layers[0].plots.is_empty());
    assert!(d.warnings.iter().any(|w| w.subject == "Graph8"
        && w.message.starts_with(
            "layer 1: the file stores no curve for this layer, though its legend names 9 plots"
        )));
}

/// A layer with every plot hidden says why it is empty, legend or not.
#[test]
fn a_layer_with_every_plot_hidden_says_so() {
    let Some(d) = corpus_file("18667820__HBC-Naph-Anth_repository.opju") else {
        return;
    };
    assert!(d.warnings.iter().any(|w| {
        w.subject == "AnHe1-8-An2He1-8VIS"
            && w.message
                .starts_with("layer 1: every plot of this layer is hidden")
    }));
}

/// A curve without an x column runs along its y dataset's sampling interval, not the row
/// numbers: the 1/B axis of the oscillations.
#[test]
fn a_curve_without_x_takes_the_sampling_interval() {
    let Some(d) = corpus_file("23333679__Bi2Se2Te.opju") else {
        return;
    };
    let p = &graph(&d, "xx_77K").layers[0].plots[0];
    assert!(p.x.is_none());
    let (first, step) = p.x_sampling.expect("sampling");
    assert!((first - 0.01628943).abs() < 1e-8 && (step - 4.938033e-6).abs() < 1e-11);
    assert_eq!(p.row_x(2), first + 2.0 * step);
}

/// A curve of a dataset no worksheet holds is drawn from its values along its sampling
/// interval: the ITC baseline under the raw trace.
#[test]
fn a_loose_dataset_curve_is_drawn() {
    let Some(d) = corpus_file("23820352__TBD2itcB.OPJ") else {
        return;
    };
    let p = &graph(&d, "RawITC").layers[0].plots[1];
    let f = p.function.as_ref().expect("stored points");
    assert_eq!(f.formula, "B8ITBD2CCBBASE");
    assert_eq!((f.x.len(), f.x[0], f.y.len()), (337, 5.0, 337));
}

/// A follower of a plot group names no x dataset and is read against the nearest X column left
/// of its y: the second curve of Graph15 has x from column P, not from the first curve's B.
#[test]
fn a_follower_of_a_plot_group_takes_the_x_column_left_of_it() {
    for (file, name, ys, xs) in [
        ("5082192__3._Figure_4_DSC.opju", "TgPEO", ["E", "H"], "A"),
        (
            "24685760__average_data_zenodo.opju",
            "Graph15",
            ["V", "V"],
            "P",
        ),
    ] {
        let Some(d) = corpus_file(file) else { return };
        let plots = &graph(&d, name).layers[0].plots;
        for y in ys {
            let p = plots.iter().find(|p| p.y.column == y).expect("plot");
            assert_eq!(
                p.x.as_ref().map(|x| x.column.as_str()),
                Some(xs),
                "{name} {y}"
            );
        }
    }
}

/// Columns that hold one row where the preview draws a spectrum: the empty frame is said.
#[test]
fn a_plot_whose_columns_hold_nothing_says_so() {
    let Some(d) = corpus_file("20339374__Figures 1-3 and 7+8 MALDI.opju") else {
        return;
    };
    assert!(d.warnings.iter().any(|w| {
        w.subject == "Graph3" && w.message.starts_with("plot of Book2_B: its columns hold")
    }));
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
    let Some(dir) = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir())
    else {
        if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("EXODUS_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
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

/// Every .opj of the corpus, decoded (top level and reader-tests); `None` when it is absent.
fn whole_corpus() -> Option<Vec<(PathBuf, Decoded)>> {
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
    let mut out = Vec::new();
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
            out.push((p, d));
        }
    }
    Some(out)
}

/// BBICS Graph3 is a double-Y graph whose two plots are both stored in layer 0 (liborigin
/// agrees: CURVE lines for layer 0 only); layer 1 holds no plot and the same y range, 0.2 to
/// 1.8, so the right axis labels the blue plot correctly with layer 0's range.
#[test]
fn bbics_double_y_plots_live_in_layer_0() {
    let Some(d) = corpus_file("7350396__BBICS_results.opj") else {
        return;
    };
    let g = graph(&d, "Graph3");
    assert_eq!(g.layers[0].plots.len(), 2);
    assert!(g.layers[1].plots.is_empty());
    assert_eq!(
        (g.layers[0].y.from, g.layers[0].y.to),
        (g.layers[1].y.from, g.layers[1].y.to)
    );
    assert_eq!((g.layers[1].y.from, g.layers[1].y.to), (0.2, 1.8));
}

/// The third y axis of 18163766 Fig.4 Graph2 (layer 2, "Dark current") is moved outward by 14 %
/// of the frame width (byte 0x25 of axis record 5 is 0xA1, i16 14 at 0x37); the other right
/// axis stays at the frame.
#[test]
fn third_y_axis_is_offset() {
    let Some(d) = corpus_file("18163766__Fig.4.opj") else {
        return;
    };
    let g = graph(&d, "Graph2");
    assert_eq!(g.layers[1].y.side, AxisSide::Right);
    assert_eq!(g.layers[1].y.position, AxisPosition::Frame);
    assert_eq!(g.layers[2].y.side, AxisSide::Right);
    assert_eq!(g.layers[2].y.position, AxisPosition::Offset(0.14));
    assert_eq!(g.layers[2].y.title, "Dark current (mA)");
    assert_eq!(g.layers[2].y.title_size, 22.0);
    // The x axes of 4998554 Graph1 layers 1 and 3 sit 11 % below and above the frame.
    let Some(d) = corpus_file("4998554__The_data_of_Figure_2.opj") else {
        return;
    };
    let g = graph(&d, "Graph1");
    assert_eq!(g.layers[1].x.position, AxisPosition::Offset(0.11));
    assert_eq!(g.layers[3].x.position, AxisPosition::Offset(0.11));
    // Layer 1's y axis is hidden: its stored 14 % offset is not applied.
    assert_eq!(g.layers[1].y.position, AxisPosition::Frame);
}

/// Legends and free text carry their size, rotation and frame-relative place from the file.
/// 5014790 Appendix Figure 26 has a 6 pt legend on a 283 pt page and free text in layer 0,
/// one line read upwards.
#[test]
fn legend_and_text_sizes_and_places() {
    let Some(d) = corpus_file("5014790__Appendix_Figure_26.opj") else {
        return;
    };
    let g = graph(&d, "Graph3");
    let legend = g.layers[1].legend.as_ref().expect("legend");
    assert_eq!(legend.size, 6.0);
    // Stored at x 1423 of a frame from 1417 to 2315 page units, top 32 above its top 47.
    assert!((legend.x - 6.0 / 898.0).abs() < 1e-9, "{}", legend.x);
    assert!(legend.y < 0.0, "{}", legend.y);
    let texts = &g.layers[0].texts;
    let moving = texts
        .iter()
        .find(|t| t.text == "Moving point-object")
        .expect("free text");
    assert_eq!((moving.size, moving.rotation), (6.0, 0.0));
    let up = texts
        .iter()
        .find(|t| t.text == "Instantaneous intracellular voltage")
        .expect("rotated text");
    assert_eq!(up.rotation, 90.0);
    // A text read upwards starts at the bottom of its rectangle.
    let moving_y = moving.y;
    assert!(up.y > moving_y);
    // Page buttons (attachment 0x11, hidden) are no text of the graph.
    let Some(d) = corpus_file("16814276__JIP4pepiTMEMa_process3.OPJ") else {
        return;
    };
    let g = graph(&d, "DeltaH");
    let names: Vec<&str> = g.layers[0].texts.iter().map(|t| t.text.as_str()).collect();
    assert!(!names.contains(&"New Concentration"), "{names:?}");
}

/// No .opj declares a code page. 4998554 writes the unit of a title in GBK (bytes A1 E6, the
/// degree Celsius sign); it is decoded as Windows-1252 and a warning names the doubt.
#[test]
fn double_byte_text_is_flagged() {
    let Some(d) = corpus_file("4998554__The_data_of_Figure_2.opj") else {
        return;
    };
    let g = graph(&d, "Graph1");
    assert!(
        g.layers[2].x.title.contains("(\u{a1}\u{e6})"),
        "{}",
        g.layers[2].x.title
    );
    assert!(
        d.warnings
            .iter()
            .any(|w| w.subject == "Graph1" && w.message.contains("double-byte code page"))
    );
}

/// Dash styles and switched-off axis breaks decode without a warning anywhere in the corpus;
/// breaks with flag 0x10 are not shown (16144462 Fig-7 layer 1 keeps one break, 0 to 15).
/// Ternary graphs (4299024) are not decoded: they stay as empty placeholders, Unsupported.
#[test]
fn dashes_breaks_and_ternary_across_the_corpus() {
    let Some(all) = whole_corpus() else {
        return;
    };
    for (p, d) in &all {
        for w in &d.warnings {
            assert!(
                !w.message.contains("line style") && !w.message.contains("axis break"),
                "{}: {}: {}",
                p.display(),
                w.subject,
                w.message
            );
        }
    }
    let Some(d) = corpus_file("16144462__Nonlinear_AC_response-revised_figures.opj") else {
        return;
    };
    let l = &graph(&d, "Fig-7").layers[1];
    assert_eq!(l.y.breaks.len(), 1);
    assert_eq!((l.y.breaks[0].from, l.y.breaks[0].to), (0.0, 15.0));
    assert_eq!(l.y.breaks[0].position, 0.25);
    let Some(d) = corpus_file("5014790__Appendix_Figure_26.opj") else {
        return;
    };
    // Layer 0's model curve is dash-dot (style 3): dash 4, gap 2, dot 1, gap 2 line widths.
    let dash = &graph(&d, "Graph3").layers[0].plots[0].style.dash;
    assert_eq!(dash.len(), 4, "{dash:?}");
    assert!(dash[0] > dash[2]);
    let Some(d) = corpus_file("4299024__HyCARE_WP02_20201130_CNRS_Dematteis-TiFeMn_paper.opj")
    else {
        return;
    };
    for name in ["Graph5", "Graph7", "Graph20", "Graph27"] {
        // Kept as a placeholder without layers, so the tree can show Origin's thumbnail.
        let g = graph(&d, name);
        assert!(g.layers.is_empty(), "{name}");
        let messages: Vec<&str> = d
            .warnings
            .iter()
            .filter(|w| w.subject == name)
            .map(|w| w.message.as_str())
            .collect();
        assert!(messages.iter().any(|m| m.contains("ternary")), "{name}");
        assert_eq!(
            exodus_opj::fidelity::classify(g, &messages).level,
            exodus_opj::fidelity::Fidelity::Unsupported,
            "{name}"
        );
    }
}

/// 16144462 Fig-7 scales its layers' elements by 0.26 (f64 at 0x8B of the layer header): the
/// stored 60 pt titles are drawn at 15.6 pt. fig6 (factor 0.2) has page-attached titles that
/// keep their stored size.
#[test]
fn layer_element_scale_factor() {
    let Some(d) = corpus_file("16144462__Nonlinear_AC_response-revised_figures.opj") else {
        return;
    };
    let l = &graph(&d, "Fig-7").layers[0];
    assert!((l.x.title_size - 15.6).abs() < 1e-9, "{}", l.x.title_size);
    assert!((l.y.title_size - 15.6).abs() < 1e-9, "{}", l.y.title_size);
    let g = graph(&d, "fig6-simulation-comparis");
    let sizes: Vec<f64> = g.layers[3].texts.iter().map(|t| t.size).collect();
    assert!(sizes.contains(&48.0), "{sizes:?}");
    assert!(sizes.iter().any(|s| (s - 7.2).abs() < 1e-9), "{sizes:?}");
}

/// 16144462 keeps most of its worksheets without a window. Their sheets used to be all named "",
/// so a plot of Book2's second sheet resolved to its first (fig3) and fig6's lower panels drew
/// the upper panels' data: every plot must name a sheet that exists and holds its column.
#[test]
fn loose_sheets_have_distinct_names_and_every_plot_resolves() {
    let Some(d) = corpus_file("16144462__Nonlinear_AC_response-revised_figures.opj") else {
        return;
    };
    fn books<'a>(f: &'a Folder, out: &mut Vec<&'a exodus_model::Workbook>) {
        for w in &f.windows {
            if let Window::Workbook(b) = w {
                out.push(b);
            }
        }
        for s in &f.folders {
            books(s, out);
        }
    }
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
    let (mut bs, mut gs) = (Vec::new(), Vec::new());
    books(&d.project.root, &mut bs);
    graphs(&d.project.root, &mut gs);
    for b in &bs {
        let mut names: Vec<&str> = b.sheets.iter().map(|s| s.name.as_str()).collect();
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), n, "{}", b.name);
    }
    let resolves = |r: &exodus_model::ColumnRef| {
        bs.iter().any(|b| {
            b.name == r.book
                && b.sheets
                    .iter()
                    .any(|s| s.name == r.sheet && s.columns.iter().any(|c| c.name == r.column))
        })
    };
    let mut plots = 0;
    for g in &gs {
        for l in &g.layers {
            for p in &l.plots {
                plots += 1;
                assert!(resolves(&p.y), "{}: {:?}", g.name, p.y);
            }
        }
    }
    assert!(plots > 20);
    // fig6: the lower panels plot other columns than the upper ones.
    let g = graph(&d, "fig6-simulation-comparis");
    assert_ne!(g.layers[0].plots[0].y, g.layers[2].plots[0].y);
}

/// 17477093 stores the plus-minus sign of its fit labels as UTF-8 inside an .opj.
#[test]
fn utf8_annotation_text_in_an_opj() {
    let Some(d) = corpus_file("17477093__Fig_4a.opj") else {
        return;
    };
    let g = &d.project.root.windows.iter().find_map(|w| match w {
        Window::Graph(g) => Some(g),
        _ => None,
    });
    let g = g.expect("a graph");
    let text: String = g
        .layers
        .iter()
        .flat_map(|l| l.texts.iter().map(|t| t.text.clone()))
        .collect();
    assert!(text.contains("0.101\u{b1}0.003"), "{text}");
    assert!(!text.contains('\u{c2}'));
}

/// The stored title boxes give the distance of each title from its frame: 4950197 Graph3 hides
/// its x tick labels, and its title lies 504 units of 1/600 inch (60.5 pt) below the frame;
/// 4998554 Figure_2's second layer moves its x axis out and its title 72 pt.
#[test]
fn axis_title_offsets_come_from_the_stored_title_boxes() {
    let Some(d) = corpus_file("4950197__ISI_25_uM_DEX_washing-on-GABAergic_neurons_13Cells.opj")
    else {
        return;
    };
    let g = graph(&d, "Graph3");
    let off = g.layers[0].x.title_offset.expect("x title offset");
    assert!((off - 60.48).abs() < 0.1, "{off}");
    let Some(d) = corpus_file("4998554__The_data_of_Figure_2.opj") else {
        return;
    };
    let g = graph(&d, "Graph1");
    let off = g.layers[1].x.title_offset.expect("x title offset");
    assert!((off - 71.9).abs() < 0.2, "{off}");
}

/// The axis line records (r3 near, r5 far): 15275780 jCOvsE shows its bottom and left axis
/// lines with ticks out and hides the top and right ones (Origin's thumbnail has no box).
#[test]
fn axis_lines_and_tick_directions() {
    let Some(d) = corpus_file("15275780__23_11_21_Exp_3_CO_Ead_400mV.opju") else {
        return;
    };
    let l = &graph(&d, "jCOvsE").layers[0];
    for a in [&l.x, &l.y] {
        assert!(a.line.shown);
        assert_eq!(a.line.major, exodus_model::TickDir::Out);
        assert!(!a.opposite.shown);
    }
}

/// Fixed decimals of tick labels: ALD Graph1 stores b0 42 at 0x25 of its y label record and
/// Origin writes 0.00; 15300633 Graph8 stores 00 41 (count kept, not set) and Origin writes 100.
#[test]
fn tick_label_decimals() {
    if let Some(d) = corpus_file("17948755__ALD_Growth_rate.opju") {
        assert_eq!(graph(&d, "Graph1").layers[0].y.format.decimals, Some(2));
    }
    if let Some(d) = corpus_file("15300633__Carbon_Trends_Paper_Data.opju") {
        let g = graph(&d, "Graph8");
        assert!(g.layers.iter().all(|l| l.y.format.decimals.is_none()));
    }
}

/// Text x columns become categorical axes (24713672 Graph1 names its columns C20 .. C35), and
/// 19055200 Graph1 labels its top axis from a tick-indexed dataset: positions from column L,
/// labels from column I of EcoliNB10uM1.
#[test]
fn categorical_axes() {
    if let Some(d) = corpus_file("24713672__C-Yield.opju") {
        let l = &graph(&d, "Graph1").layers[0];
        assert!(
            matches!(l.x.categories, Some(exodus_model::Categories::Column(_))),
            "{:?}",
            l.x.categories
        );
    }
    if let Some(d) = corpus_file("19055200__SEC_Data_Figure_6_.opju") {
        let g = graph(&d, "Graph1");
        let at = g.layers.iter().find_map(|l| match &l.x.categories {
            Some(exodus_model::Categories::AtValues { at, labels }) => Some((at, labels)),
            _ => None,
        });
        let (at, labels) = at.expect("a tick-indexed top axis");
        assert_eq!(
            (at.book.as_str(), at.column.as_str()),
            ("EcoliNB10uM1", "L")
        );
        assert_eq!(labels.column, "I");
    }
}

/// `$(vline5.x, x)` in 13959907 Fig6b resolves to the stored x of the vertical line object
/// (four significant digits), as in Origin's thumbnail.
#[test]
fn label_variables_of_line_objects() {
    let Some(d) = corpus_file("13959907__NF_GapRadDam_Data.opju") else {
        return;
    };
    let g = graph(&d, "Fig6b_Rh_Rh3d");
    let all: Vec<&str> = g
        .layers
        .iter()
        .flat_map(|l| l.texts.iter().map(|t| t.text.as_str()))
        .collect();
    assert!(all.iter().any(|t| t.contains("312.8 eV")), "{all:?}");
    assert!(!all.iter().any(|t| t.contains("$(")), "{all:?}");
}

/// Line connection (0x11), box charts (206) with their symbol colour, stacked columns (213)
/// with their fill (0xC2).
#[test]
fn connections_boxes_and_stacks() {
    use exodus_model::{Connect, PlotKind};
    if let Some(d) = corpus_file("10715905__FigureS6.opju") {
        let l = &graph(&d, "Graph1").layers[0];
        assert!(l.plots.iter().any(|p| p.style.connect == Connect::BSpline));
    }
    if let Some(d) = corpus_file("11234499__Figure_3_ALL_Parameters.opju.opju") {
        let l = &graph(&d, "Graph1").layers[0];
        assert!(l.plots.iter().all(|p| p.kind == PlotKind::Box));
        let colours: Vec<Rgba> = l.plots.iter().map(|p| p.style.color).collect();
        assert_eq!(colours[1], Rgba(255, 0, 0, 255));
        assert_eq!(colours[3], Rgba(0, 0, 0, 255));
    }
    if let Some(d) = corpus_file("19818494__Hydrogenolysis-PG_Data.opju") {
        let l = &graph(&d, "Pd_Mo_160C_190C").layers[0];
        let stacked: Vec<_> = l
            .plots
            .iter()
            .filter(|p| p.kind == PlotKind::StackedColumn)
            .collect();
        assert!(stacked.len() >= 6);
        assert_eq!(stacked[0].style.fill, Some(Rgba(0x24, 0x35, 0x72, 255)));
    }
}

/// Tick label display (byte 0x25 bits 4 to 6 of the label record), each against Origin's
/// thumbnail: log axes in decimals (Graph6) and as powers of ten (Graph16) of 19055200, the
/// scientific "5.0×10⁻³" of 18551232 Graph2, the engineering "60.0k" of 21496582 Graph14 and the
/// thousands "-250,000" of 20995634 Graph2.
#[test]
fn tick_label_notation() {
    use exodus_model::{Notation, Scale};
    let cases: [(&str, &str, usize, bool, Notation); 5] = [
        (
            "19055200__All_Other_Data_All_Other_Figures_.opju",
            "Graph6",
            0,
            true,
            Notation::Decimal,
        ),
        (
            "19055200__All_Other_Data_All_Other_Figures_.opju",
            "Graph16",
            1,
            true,
            Notation::Scientific,
        ),
        (
            "18551232__THx-CNx-paper_fsTAS_data_published_2026-02_ZENODO_v1.0.opju",
            "Graph2",
            0,
            false,
            Notation::Scientific,
        ),
        (
            "21496582__Fig._3h.opju",
            "Graph14",
            0,
            false,
            Notation::Engineering,
        ),
        (
            "20995634__Fig2.opju",
            "Graph2",
            0,
            false,
            Notation::DecimalThousands,
        ),
    ];
    for (file, name, li, x_log, want) in cases {
        let Some(d) = corpus_file(file) else {
            return;
        };
        let l = &graph(&d, name).layers[li];
        let axis = if x_log { &l.x } else { &l.y };
        if x_log {
            assert_eq!(axis.scale, Scale::Log10, "{file} {name}");
        }
        assert_eq!(axis.format.notation, want, "{file} {name}");
    }
}

/// Drawn objects, each where Origin's thumbnail has it: the dashed 1.5 pt line at y = 0 of
/// 22643708 figure3a (on the axis scales), the bars at both ends of the lines of 22106814 Graph24,
/// the light yellow integration range of 13959907 Graph21, the page and frame lines over the
/// columns of 22937353 Graph33 and the filled circles of 19342723 Graph4.
#[test]
fn drawn_objects() {
    use exodus_model::{Anchor, ArrowHead, ShapeKind};
    let Some(d) = corpus_file("22643708__AlGaAs_data.opju") else {
        return;
    };
    let l = &graph(&d, "figure3a").layers[0];
    let dashed: Vec<_> = l
        .shapes
        .iter()
        .filter(|s| s.anchor == Anchor::Data && s.from.1 == 0.0 && s.to.1 == 0.0)
        .collect();
    assert_eq!(dashed.len(), 1, "{:?}", l.shapes);
    let s = dashed[0];
    assert_eq!(s.kind, ShapeKind::Line);
    assert!((s.from.0 - 109.02).abs() < 0.01 && (s.to.0 - 151.04).abs() < 0.01);
    assert_eq!(
        (s.width, s.dash.len(), s.color),
        (1.5, 2, Some(Rgba(0, 0, 0, 255)))
    );
    let arrows: Vec<_> = graph(&d, "figure4a")
        .layers
        .iter()
        .flat_map(|l| &l.shapes)
        .collect();
    assert!(
        arrows
            .iter()
            .any(|s| matches!(s.end, ArrowHead::Filled { .. })
                && s.color == Some(Rgba(0, 0, 255, 255))),
        "{arrows:?}"
    );

    let Some(d) = corpus_file("22106814__All_Data_and_Graphs.opju") else {
        return;
    };
    let bars = &graph(&d, "Graph24").layers[0].shapes;
    assert_eq!(bars.len(), 3);
    assert!(bars.iter().all(|s| matches!(
        (s.begin, s.end),
        (ArrowHead::Bar { .. }, ArrowHead::Bar { .. })
    )));

    let Some(d) = corpus_file("13959907__NF_GapRadDam_Data.opju") else {
        return;
    };
    let range = &graph(&d, "Graph21").layers[0].shapes;
    let r = range
        .iter()
        .find(|s| s.kind == ShapeKind::Rectangle)
        .expect("integration range");
    assert_eq!(r.fill, Some(Rgba(255, 255, 128, 255)));
    // The full height of the frame, from about 0.3 to 0.8 of its width.
    assert!(
        r.from.1.abs() < 0.01 && (r.to.1 - 1.0).abs() < 0.01,
        "{r:?}"
    );

    let Some(d) = corpus_file("22937353__AchE_docking.opju") else {
        return;
    };
    let lines: Vec<_> = graph(&d, "Graph33")
        .layers
        .iter()
        .flat_map(|l| l.shapes.iter())
        .collect();
    let anchors: Vec<Anchor> = lines.iter().map(|s| s.anchor).collect();
    assert_eq!(
        anchors,
        [Anchor::Data, Anchor::Data, Anchor::Page, Anchor::Frame]
    );
    assert!((lines[2].from.0 - 0.3724).abs() < 1e-4 && (lines[3].to.0 - 0.8616).abs() < 1e-4);

    let Some(d) = corpus_file("19342723___Supplementary_Material_Origin.opju") else {
        return;
    };
    let marks = &graph(&d, "Graph4").layers[0].shapes;
    let circles = marks
        .iter()
        .filter(|s| s.kind == ShapeKind::Ellipse)
        .count();
    let rects = marks
        .iter()
        .filter(|s| s.kind == ShapeKind::Rectangle)
        .count();
    assert!(circles > 5 && rects > 5, "{circles} {rects}");
    assert!(
        marks
            .iter()
            .any(|s| s.kind == ShapeKind::Ellipse && s.fill == Some(Rgba(0, 147, 0, 255)))
    );
}

/// Axis, tick label and title colours: byte 0x0F of the axis line and tick label records, `f7`
/// the automatic colour (the line takes the layer's first plot colour, the labels and the title
/// the line's), as Origin's thumbnails draw them.
#[test]
fn axis_colours() {
    let blue = Rgba(0, 0, 255, 255);
    let orange = Rgba(255, 128, 0, 255);
    let red = Rgba(255, 0, 0, 255);
    let black = Rgba(0, 0, 0, 255);
    if let Some(d) = corpus_file("22643708__AlGaAs_data.opju") {
        // figure4a: explicit blue (3) left axis, orange (0x0e) right labels on an automatic
        // line that follows the orange plot.
        let g = graph(&d, "figure4a");
        let (l0, l1) = (&g.layers[0], &g.layers[1]);
        assert_eq!(
            (l0.y.color, l0.y.label_color, l0.y.title_color),
            (blue, blue, blue)
        );
        assert_eq!(
            (l0.x.color, l0.x.label_color, l0.x.title_color),
            (black, black, black)
        );
        assert_eq!(l1.y.side, AxisSide::Right);
        assert_eq!(l1.plots[0].style.color, orange);
        assert_eq!(
            (l1.y.color, l1.y.label_color, l1.y.title_color),
            (orange, orange, orange)
        );
        // figures2a: everything automatic on the left, drawn in the blue of the line plot.
        let l0 = &graph(&d, "figures2a").layers[0];
        assert_eq!(l0.plots[0].style.color, blue);
        assert_eq!(
            (l0.y.color, l0.y.label_color, l0.y.title_color),
            (blue, blue, blue)
        );
    }
    if let Some(d) = corpus_file("21346161__UNTITLED.opju") {
        // Graph1 layer 2: a red (1) right axis line with automatic labels.
        let l1 = &graph(&d, "Graph1").layers[1];
        assert_eq!((l1.y.color, l1.y.label_color), (red, red));
    }
}

/// Plot ranges (curve header u32 0x07 and 0x0B) and single points in their own colours
/// (annotation kind 0x47): one pair of columns plotted as three series, columns filled one by
/// one, and scatter points coloured one by one.
#[test]
fn plot_ranges_and_point_colours() {
    if let Some(d) = corpus_file("22106814__All_Data_and_Graphs.opju") {
        let rows: Vec<_> = graph(&d, "Graph8").layers[0]
            .plots
            .iter()
            .map(|p| p.rows)
            .collect();
        assert_eq!(rows, [Some((0, 11)), Some((11, 22)), Some((22, 33))]);
    }
    if let Some(d) = corpus_file("24713672__C-Yield.opju") {
        let p = &graph(&d, "Graph1").layers[0].plots[0];
        let fills: Vec<_> = p.style.points.iter().map(|s| (s.row, s.fill)).collect();
        assert_eq!(
            fills,
            [
                (0, Some(Rgba(0xc0, 0xdb, 0xbb, 255))),
                (1, Some(Rgba(0xe7, 0xe3, 0xb0, 255))),
                (2, Some(Rgba(0xc4, 0xa8, 0x67, 255))),
                (3, Some(Rgba(0x87, 0x50, 0x24, 255))),
            ]
        );
    }
    if let Some(d) = corpus_file("15300633__Carbon_Trends_Paper_Data.opju") {
        let l = &graph(&d, "Graph9").layers[0];
        assert_eq!(l.plots[0].rows, Some((8, 13)));
        let colours: Vec<_> = l.plots[1]
            .style
            .points
            .iter()
            .map(|s| (s.row, s.color))
            .collect();
        assert_eq!(colours[0], (8, Some(Rgba(64, 64, 64, 255))));
        assert_eq!(colours[1], (9, Some(Rgba(0x32, 0x32, 0xff, 255))));
        assert_eq!(colours.len(), 5);
    }
}

/// Colour-mapped matrices (curve types 220 and 226): the matrix sheet, the levels and fills from
/// the curve's data record, and the colour scale's box.
#[test]
fn colour_maps_of_matrices() {
    use exodus_model::PlotKind;
    if let Some(d) = corpus_file("22643708__AlGaAs_data.opju") {
        let l = &graph(&d, "figure4c1").layers[0];
        let p = &l.plots[0];
        assert_eq!(p.kind, PlotKind::ColorMap);
        assert!(p.y.column.is_empty() && !p.y.book.is_empty());
        let m = p.style.color_map.as_ref().expect("levels");
        assert_eq!((m.levels.len(), m.fills.len()), (31, 30));
        assert_eq!((m.levels[0], m.levels[30]), (0.0, 1.0));
        assert_eq!(m.fills[0], Some(Rgba(0, 0, 255, 255)));
        assert_eq!(m.fills[29], Some(Rgba(255, 0, 0, 255)));
        assert_eq!((m.below, m.above), (None, None));
        let s = l.color_scale.as_ref().expect("a colour scale");
        assert_eq!(s.plot, 0);
        // Right of the frame, about as high as it.
        assert!(s.x > 1.0 && s.height > 0.8 && s.height < 1.2, "{s:?}");
    }
    if let Some(d) = corpus_file("4012308__data.opju") {
        let ends = |g: &str| {
            let m = graph(&d, g).layers[0].plots[0]
                .style
                .color_map
                .clone()
                .expect("levels");
            (m.levels[0], *m.levels.last().expect("a level"))
        };
        assert_eq!(ends("Fig4b"), (-0.059000000000000004, 0.194));
        assert_eq!(ends("Graph1"), (0.0, 2.14e-9));
    }
}

/// Heatmaps of worksheet cells (curve type 105 over a virtual matrix): the block of cells, what
/// stands along its sides, the titles, the axis names and the colour scale.
#[test]
fn heatmaps_of_worksheet_cells() {
    use exodus_model::{Across, Categories, PlotKind};
    if let Some(d) = corpus_file("21819240__Raman_data.opju") {
        let l = &graph(&d, "Graph5").layers[0];
        let c = l.plots[0].cells.as_ref().expect("cells");
        assert_eq!(l.plots[0].kind, PlotKind::ColorMap);
        assert_eq!((c.columns.len(), c.rows), (70, (0, 401)));
        assert_eq!(c.across, Across::Comments);
        assert!(c.down.is_some());
        assert_eq!(c.titles.0, "Raman Shift / cm\\+(-1)");
        assert_eq!(c.titles.1, "Time / min");
        let s = l.color_scale.as_ref().expect("a colour scale");
        assert!(s.horizontal && !s.title_beside);
        assert_eq!(
            (s.title.as_str(), s.title_size),
            ("Raman Intensity / a.u.", 22.0)
        );
        let texts: Vec<&str> = s.labels.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(texts.first(), Some(&"-0.4850"));
        assert_eq!(texts.last(), Some(&"1.005"));
        // The same file's shaded regions are 80 % transparent.
        let g = graph(&d, "Graph1");
        let bands = &g.layers[0].shapes;
        assert!(
            bands.iter().any(|s| s.fill == Some(Rgba(0, 0, 255, 51))),
            "{bands:?}"
        );
    }
    if let Some(d) = corpus_file("20405232__original data.opju") {
        let l = &graph(&d, "Graph24").layers[0];
        let c = l.plots[0].cells.as_ref().expect("cells");
        assert_eq!((c.columns.len(), c.across), (8, Across::LongName));
        assert_eq!(l.x.categories, Some(Categories::Cells));
        assert_eq!(l.y.categories, Some(Categories::Cells));
        let s = l.color_scale.as_ref().expect("a colour scale");
        assert_eq!(s.title, "");
        assert_eq!(s.labels.first().map(|l| l.1.as_str()), Some("-0.77"));
        assert_eq!(s.labels.last().map(|l| l.1.as_str()), Some("1.00"));
    }
    if let Some(d) =
        corpus_file("20121878__Fig 4 + Fig S4 -  PCR 2D ipsc vs D0 1 after CHIR 15 jun.opju")
    {
        let l = &graph(&d, "Graph6").layers[0];
        let s = l.color_scale.as_ref().expect("a colour scale");
        let texts: Vec<&str> = s.labels.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(
            texts,
            ["0.1000", "1.750", "7.200", "16.67", "26.13", "35.60"]
        );
    }
}

/// Curves whose header byte 0x26 lacks bit 0x40 are kept in the layer but not drawn: the five
/// fitted peaks of a fit graph, the second trace of a pair.
#[test]
fn hidden_curves_are_not_drawn() {
    if let Some(d) = corpus_file("10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_truncated_and_fit.opju") {
        assert_eq!(graph(&d, "Graph3").layers[0].plots.len(), 2);
    }
    if let Some(d) = corpus_file("22106814__All_Data_and_Graphs.opju") {
        assert_eq!(graph(&d, "Graph12").layers[0].plots.len(), 2);
    }
    if let Some(d) = corpus_file("19055200__SEC_Data_Figure_6_.opju") {
        let n: Vec<usize> = graph(&d, "Graph3")
            .layers
            .iter()
            .map(|l| l.plots.len())
            .collect();
        assert_eq!(n.iter().sum::<usize>(), 2, "{n:?}");
    }
}

/// Breaks at Origin's default 50 % keep one scale across the axis; breaks moved elsewhere keep
/// their place and the step stored for the segment after them. Each checked against the
/// thumbnails (docs/format/opju.md, "Axis breaks and loose columns").
#[test]
fn axis_breaks_place_and_step() {
    let Some(d) = corpus_file("19114867__PL.opju") else {
        return;
    };
    let b = &graph(&d, "Graph187").layers[0].y.breaks;
    assert_eq!(b.len(), 1);
    assert!((b[0].position - 0.06 / 0.11).abs() < 1e-9, "{b:?}");
    assert_eq!((b[0].step_after, b[0].minor_after), (None, None));
    let Some(d) = corpus_file("24349047__SCBO_Figs_and_data.opju") else {
        return;
    };
    let b = &graph(&d, "Graph1").layers[3].x.breaks;
    assert!((b[0].position - 160.0 / 280.0).abs() < 1e-9, "{b:?}");
    let Some(d) = corpus_file("6623361__6623361_Dataset_2022.165847.opju") else {
        return;
    };
    let y = &graph(&d, "Graph7b").layers[0].y;
    assert_eq!(y.major_step, Some(1.0));
    assert_eq!(y.breaks[0].position, 0.3);
    assert_eq!(y.breaks[0].step_after, Some(25.0));
    assert_eq!(y.breaks[0].minor_after, Some(1));
}

/// The title of a colour scale, from its `SPECTRUM` block.
#[test]
fn colour_scale_titles() {
    let Some(d) = corpus_file("22643708__AlGaAs_data.opju") else {
        return;
    };
    for name in [
        "figure4c1",
        "figure4c2",
        "figure4c3",
        "figures2c1",
        "figures2c2",
        "figures2c3",
    ] {
        let cs = graph(&d, name).layers[0].color_scale.as_ref().expect(name);
        assert_eq!(cs.title, "\\b(Intensity (a.u.))", "{name}");
    }
    let Some(d) = corpus_file("4012308__data.opju") else {
        return;
    };
    let cs = graph(&d, "Graph1").layers[0].color_scale.as_ref().unwrap();
    assert_eq!(cs.title, "power (W)");
}

/// A tick label formula that multiplies x is a factor (Origin's "Formula" display, the `F?`
/// annotations).
#[test]
fn tick_label_formulas() {
    let Some(d) = corpus_file("17948755__Data_and_Graphs.opju") else {
        return;
    };
    for name in ["Figure7c", "Figure7d"] {
        assert_eq!(graph(&d, name).layers[0].y.factor, Some(1000.0), "{name}");
    }
    let Some(d) = corpus_file("22106814__All_Data_and_Graphs.opju") else {
        return;
    };
    let f = graph(&d, "Graph7").layers[0].y.factor.unwrap();
    assert!((f - 0.006).abs() < 1e-12, "{f}");
    let Some(d) = corpus_file("24349047__SCBO_Figs_and_data.opju") else {
        return;
    };
    let f = graph(&d, "Graph3").layers[0].y.factor.unwrap();
    assert!((f - 1.0 / 3.0).abs() < 1e-12, "{f}");
    // Any other formula is kept as one.
    let Some(d) = corpus_file("18667820__HBC-Naph-Anth_repository.opju") else {
        return;
    };
    let g = graph(&d, "Graph12");
    let formulas: Vec<&str> = g
        .layers
        .iter()
        .filter_map(|l| l.x.label_formula.as_deref())
        .collect();
    assert_eq!(formulas, ["(10^7)/x"]);
}

/// A text's stored box: outline width and colour and fill from its block 1.
#[test]
fn text_frames() {
    use exodus_model::{Rgba, TextFrame};
    let Some(d) = corpus_file("13959907__NF_GapRadDam_Data.opju") else {
        return;
    };
    let g = graph(&d, "Graph33");
    let results = g.layers[0]
        .texts
        .iter()
        .find(|t| t.text.starts_with("Results"))
        .expect("the Results box");
    assert!(results.text.contains("Max Height\t119.248"));
    assert_eq!(
        results.frame,
        Some(TextFrame {
            border: Some(Rgba(0, 0, 0, 255)),
            width: 1.0,
            fill: Some(Rgba(255, 255, 255, 255)),
        })
    );
    let Some(d) = corpus_file("10715905__FigureS6.opju") else {
        return;
    };
    let legend = graph(&d, "Graph2").layers[0]
        .legend
        .clone()
        .expect("legend");
    assert_eq!(
        legend.frame,
        Some(TextFrame {
            border: None,
            width: 0.0,
            fill: None
        })
    );
}

/// The tables of `19114867__PL` under a renamed workbook are found (Graph76C names `Table96`,
/// the file holds `Table96C`).
#[test]
fn tables_of_a_renamed_workbook_are_found() {
    if let Some(d) = corpus_file("19114867__PL.opju") {
        let g = find(&d.project.root, "Graph76C").expect("Graph76C");
        assert!(g.layers.iter().any(|l| !l.tables.is_empty()));
    }
}

/// The integration tool's area is a light grey polygon in axis values under the curve.
#[test]
fn integration_areas() {
    use exodus_model::{Anchor, ShapeKind};
    let Some(d) = corpus_file("13959907__NF_GapRadDam_Data.opju") else {
        return;
    };
    let mut n = 0;
    for k in [21, 22, 23, 25]
        .into_iter()
        .chain(32..=61)
        .filter(|k| *k != 24 && *k != 26)
    {
        let name = format!("Graph{k}");
        let Some(g) = find(&d.project.root, &name) else {
            continue;
        };
        let area: Vec<_> = g.layers[0]
            .shapes
            .iter()
            .filter(|s| s.kind == ShapeKind::Polygon)
            .collect();
        assert_eq!(area.len(), 1, "{name}");
        assert_eq!(area[0].anchor, Anchor::Data);
        assert_eq!(area[0].fill, Some(Rgba(192, 192, 192, 255)), "{name}");
        assert!((240..=342).contains(&area[0].points.len()), "{name}");
        n += 1;
    }
    assert_eq!(n, 34);
    let g = graph(&d, "Graph33");
    let area = g.layers[0]
        .shapes
        .iter()
        .find(|s| s.kind == ShapeKind::Polygon)
        .unwrap();
    assert_eq!(area.points.len(), 250);
    assert!((area.points[0].0 - 193.20383).abs() < 1e-5);
}

/// A line-and-symbol plot keeps a symbol colour of its own.
#[test]
fn symbol_colours_of_their_own() {
    let Some(d) = corpus_file("19160428__ErSbTe-graphs.opju") else {
        return;
    };
    let p = &graph(&d, "C_T_H0").layers[0].plots[0];
    assert_eq!(p.style.color, Rgba(0, 0, 0, 255));
    assert_eq!(p.style.symbol_color, Some(Rgba(0, 0, 255, 255)));
}

fn find_book<'a>(f: &'a Folder, name: &str) -> Option<&'a exodus_model::Workbook> {
    f.windows
        .iter()
        .find_map(|w| match w {
            Window::Workbook(b) if b.name == name => Some(b),
            _ => None,
        })
        .or_else(|| f.folders.iter().find_map(|s| find_book(s, name)))
}

/// Datasets without a window keep a copy of their labels in the `SYSTEM` node of their
/// attribute record: Graph13 of the TGA project plots five such columns, and Origin titles it
/// "DTG [µV/mg]" over "Temperature [°C]" with the legend "P0 P10 P20 P40 P100", the comments.
#[test]
fn loose_columns_keep_their_labels() {
    let Some(d) = corpus_file("24688792__TGA_DTG_with_KOH.opju") else {
        return;
    };
    let b = find_book(&d.project.root, "Book5A").expect("Book5A");
    let c = &b.sheets[0].columns[1];
    assert_eq!(
        (
            c.name.as_str(),
            c.long_name.as_str(),
            c.units.as_str(),
            c.comments.as_str()
        ),
        ("C", "DTG", "[\\g(m)V/mg]", "P0")
    );
    let a = &b.sheets[0].columns[0];
    assert_eq!(
        (a.long_name.as_str(), a.units.as_str()),
        ("Temperature", "[°C]")
    );
    let l = &graph(&d, "Graph13").layers[0];
    let comments: Vec<String> = l
        .plots
        .iter()
        .map(|p| {
            let b = find_book(&d.project.root, &p.y.book).expect("book");
            let c = b.sheets[0].columns.iter().find(|c| c.name == p.y.column);
            c.expect("column").comments.clone()
        })
        .collect();
    assert_eq!(comments, ["P0", "P10", "P20", "P40", "P100"]);
}

/// Texts linked to a data point (`Connectors` in the window storage): `$(x)` and `$(y)` are
/// the point's values, and the leader line is drawn.
#[test]
fn point_labels_show_their_values() {
    let Some(d) = corpus_file("17598552__Figure S3 + Figure 4.opju") else {
        return;
    };
    let l = &graph(&d, "Graph41").layers[0];
    let texts: Vec<&str> = l.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "(3010, 527.24557)",
            "(4065.46, 68423.01474)",
            "(5074.77, 103645.49901)"
        ]
    );
    assert_eq!(l.shapes.len(), 3);
    let Some(d) = corpus_file("20443906__Figure 6 _ DSC.opju") else {
        return;
    };
    let l = &graph(&d, "Graph2").layers[0];
    assert!(l.texts.iter().any(|t| t.text == "180.5"));
    assert!(!d.warnings.iter().any(|w| w.message.contains("$(x)")));
    // Their labels (`$(vline.x1, x)`) are hidden, as the preview shows none; the value of
    // `.x1` is covered by the reader's own test.
    let Some(d) = corpus_file("21372558__电荷分布Z-q.opju") else {
        return;
    };
    let l = &graph(&d, "Graph2").layers[0];
    let texts: Vec<&str> = l.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(!texts.contains(&"5.5"), "{texts:?}");
}

/// Tick label display 4 is `1.14E+9`; a version line with a decimal comma gives the labels
/// one.
#[test]
fn tick_label_notations_and_separator() {
    use exodus_model::Notation;
    let Some(d) = corpus_file("24104431__Agg-SSDPRollout_Fig7.opju") else {
        return;
    };
    let l = &graph(&d, "Graph3").layers[0];
    for a in [&l.x, &l.y] {
        assert_eq!(
            (a.format.notation, a.format.decimals),
            (Notation::ScientificE, Some(2))
        );
        assert!(!a.format.decimal_comma);
    }
    let Some(d) = corpus_file("18746519__source data.opju") else {
        return;
    };
    assert!(graph(&d, "Graph29").layers[0].x.format.decimal_comma);
}

/// Round ten. A plot on a categorical x axis stands at the row numbers whichever column its x
/// names: `17272468__all_statistics.opju` Graph4 categorises by `SI19Replicate` A and plots
/// against `A3SI1material` A (25 to 40), which put its points off the 0.5 to 7.5 axis.
#[test]
fn plots_on_a_categorical_axis_lose_their_x() {
    let Some(d) = corpus_file("17272468__all_statistics.opju") else {
        return;
    };
    for name in ["Graph4", "Material", "Graph1", "Graph2", "SI2_9R_bars"] {
        let l = &graph(&d, name).layers[0];
        assert!(l.x.categories.is_some(), "{name}");
        assert!(l.plots.iter().all(|p| p.x.is_none()), "{name}");
    }
}

/// Function plots: `20114138__2026_Nidoped_figures.opju` Graph4 draws F1 `x/2` and F2 `x`
/// over their stored range (10 points from -25 in steps of 38.9); `17568142__Fig1.2.S1.S2`
/// FIG2 stores Origin's "span the axis" mark and spans its x axis 4 to 6.
#[test]
fn function_plots_are_computed_from_their_formula() {
    if let Some(d) = corpus_file("20114138__2026_Nidoped_figures.opju") {
        let l = &graph(&d, "Graph4").layers[0];
        let f: Vec<_> = l.plots.iter().filter_map(|p| p.function.as_ref()).collect();
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].formula, "x/2");
        assert_eq!((f[0].x.len(), f[0].x[0]), (10, -25.0));
        assert_eq!(f[0].y[0], -12.5);
    }
    if let Some(d) = corpus_file("17568142__Fig1.2.S1.S2.opju") {
        let l = &graph(&d, "FIG2").layers[0];
        let f: Vec<_> = l.plots.iter().filter_map(|p| p.function.as_ref()).collect();
        assert_eq!(f.len(), 3);
        assert_eq!(f[1].formula, "1.1*x");
        assert_eq!((f[1].x[0], *f[1].x.last().unwrap()), (l.x.from, l.x.to));
    }
}

/// Open symbols: the edge width of 0x136 (`19228511__Fig3 bias_...` Graph34: 40 % of half
/// the 40 pt triangles) and the open points of `Style` annotations (rows 2 and 3 of the blue
/// squares).
#[test]
fn open_symbol_edges_and_open_points() {
    let Some(d) = corpus_file("19228511__Fig3 bias_contact_resistance_re_0.5Vonly.opju") else {
        return;
    };
    let l = &graph(&d, "Graph34").layers[0];
    assert_eq!(l.plots[1].style.symbol_edge, Some(8.0));
    assert_eq!(l.plots[0].style.symbol_edge, None);
    let open: Vec<usize> = l.plots[0]
        .style
        .points
        .iter()
        .filter(|p| p.hollow == Some(true))
        .map(|p| p.row)
        .collect();
    assert_eq!(open, [2, 3]);
}

/// A top axis: both lines shown, only the far side's labels shown (`18667820` Fig5_Anth_HBC_IR
/// layer 0), so the axis and its title are drawn on top.
#[test]
fn labels_on_the_far_side_put_the_axis_there() {
    let Some(d) = corpus_file("18667820__HBC-Naph-Anth_repository.opju") else {
        return;
    };
    let g = graph(&d, "Fig5_Anth_HBC_IR");
    assert_eq!(g.layers[0].x.side, AxisSide::Top);
    assert_eq!(g.layers[2].x.side, AxisSide::Bottom);
}

/// Polar layers (layer header 0xAA bit 0x01) are decoded as polar: the x axis the angle in
/// degrees, the y axis the radius; the cartesian graphs of the same file stay cartesian.
#[test]
fn polar_graphs_are_marked_polar() {
    let Some(d) = corpus_file("19567069__Original_Project.opju") else {
        return;
    };
    let l = &graph(&d, "REV_E_Z").layers[0];
    assert_eq!(l.polar, Some(exodus_model::Polar::default()));
    assert_eq!((l.x.from, l.x.to, l.x.major_step), (0.0, 360.0, Some(15.0)));
    assert_eq!((l.y.from, l.y.to, l.y.major_step), (0.0, 12.0, Some(2.0)));
    assert!(graph(&d, "EZ").layers[0].polar.is_none());
    assert!(!d.warnings.iter().any(|w| w.message.contains("polar graph")));
}

/// Russian titles written in a `CYR` font are Windows-1251 in a Windows-1252 file.
#[test]
fn cyrillic_font_text_reads_windows_1251() {
    let Some(d) = corpus_file("23555251__LACOSAMIDE_new_2026.opj") else {
        return;
    };
    let g = graph(&d, "80min");
    assert!(
        g.layers[0].texts.iter().any(|t| t
            .text
            .contains("Распределение частиц по размеру в образце Lcs_80 min MA")),
        "{:?}",
        g.layers[0].texts
    );
}

/// Box chart types: a column type shows means with standard deviation whiskers, the data type
/// shows values, and a box can have whiskers by standard deviation.
#[test]
fn box_chart_types() {
    use exodus_model::BoxForm;
    let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(std::path::PathBuf::from) else {
        return;
    };
    for (file, graph, form) in [
        (
            "15300633__Carbon_Trends_Paper_Data.opju",
            "Figure5a",
            BoxForm::Column,
        ),
        ("22937353__AchE_docking.opju", "Graph27", BoxForm::Data),
        ("22937353__AchE_docking.opju", "Graph34", BoxForm::Data),
        (
            "23946069__Electrical_parameters.opju",
            "Graph1",
            BoxForm::BoxSd,
        ),
        ("17948755__ALD_Growth_rate.opju", "Graph1", BoxForm::Mean),
        (
            "17948755__Data_and_Graphs.opju",
            "Figure7e",
            BoxForm::MeanSd,
        ),
        ("20412964__FIGURE 1.opju", "Graph1A", BoxForm::Box),
        (
            "17853876__Figure_4_IOP_origin_flie.opju",
            "IOPgraph",
            BoxForm::Plain,
        ),
    ] {
        let Ok(bytes) = std::fs::read(dir.join(file)) else {
            continue;
        };
        let d = exodus_opj::read_project(&bytes).expect("reads");
        let g = d
            .project
            .root
            .all_windows()
            .into_iter()
            .find_map(|w| match w {
                exodus_model::Window::Graph(g) if g.name == graph => Some(g.clone()),
                _ => None,
            })
            .expect(graph);
        let got: Vec<BoxForm> = g
            .layers
            .iter()
            .flat_map(|l| &l.plots)
            .filter(|p| p.kind == exodus_model::PlotKind::Box)
            .map(|p| p.style.box_form)
            .collect();
        assert!(
            !got.is_empty() && got.iter().all(|f| *f == form),
            "{file} {graph} {got:?}"
        );
    }
}

/// The FitPeaks12 report of `19114867__PL` is tied to its sheet through a label stored with a
/// copy inside an LZ4 block: Graph95A shows its values.
#[test]
fn a_report_label_stored_with_a_copy_is_found() {
    let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(std::path::PathBuf::from) else {
        return;
    };
    let Ok(bytes) = std::fs::read(dir.join("19114867__PL.opju")) else {
        return;
    };
    let d = exodus_opj::read_project(&bytes).expect("reads");
    let text = d
        .project
        .root
        .all_windows()
        .into_iter()
        .find_map(|w| match w {
            exodus_model::Window::Graph(g) if g.name == "Graph95A" => Some(
                g.layers
                    .iter()
                    .flat_map(|l| &l.texts)
                    .map(|t| t.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            _ => None,
        })
        .expect("Graph95A");
    assert!(text.contains("# of Data Points=1262"), "{text}");
    assert!(!text.contains("%([Book6]"), "{text}");
}

/// The percentile rule a box chart stores: Origin's default in `20412964` Graph1A, "weighted
/// average right" in `20328786` Figr, as their previews show.
#[test]
fn box_percentile_rules() {
    use exodus_model::BoxQuartiles::{Averaging, WeightedRight};
    for (file, name, rule) in [
        ("20412964__FIGURE 1.opju", "Graph1A", Averaging),
        ("20328786__DATASET SOLMAT.opju", "Figr", WeightedRight),
    ] {
        let Some(d) = corpus_file(file) else {
            continue;
        };
        let g = graph(&d, name);
        let got: Vec<_> = g
            .layers
            .iter()
            .flat_map(|l| &l.plots)
            .map(|p| p.style.box_quartiles)
            .collect();
        assert!(
            !got.is_empty() && got.iter().all(|r| *r == rule),
            "{name}: {got:?}"
        );
    }
}

/// Line connections 7 and 10 are both curves through the points; arrow head 2 is a chevron.
#[test]
fn akima_lines_and_chevron_heads() {
    use exodus_model::Connect;
    if let Some(d) = corpus_file("20356360__DATA.opju") {
        let mut plots = graph(&d, "fig7").layers.iter().flat_map(|l| &l.plots);
        assert!(plots.any(|p| p.style.connect == Connect::Akima));
    }
    let name = "14919799__2025_02_25_Cr_Paper_Iwamatsu_Figures_Final.opju";
    if let Some(d) = corpus_file(name) {
        let g = format!("{:?}", graph(&d, "Graph2"));
        assert!(g.contains("Chevron {"));
    }
}

/// A text plot (curve type 232) labels the points of the plot it sits on.
#[test]
fn a_text_plot_labels_the_points_of_its_plot() {
    let Some(d) = corpus_file("21257118__Figure5_PWM_Airflow_Velocity.opju") else {
        return;
    };
    let g = graph(&d, "Graph1");
    assert!(
        g.layers
            .iter()
            .flat_map(|l| &l.plots)
            .any(|p| p.style.labels.is_some())
    );
}

/// The interval graphs of the older box form: the mean and its standard error, joined.
#[test]
fn older_box_settings_give_joined_intervals() {
    use exodus_model::BoxForm;
    let Some(d) = corpus_file("23487298__FA_AA_FIRST_SECOND.opju") else {
        return;
    };
    let found = d.project.root.all_windows().into_iter().any(|w| match w {
        Window::Graph(g) => g
            .layers
            .iter()
            .flat_map(|l| &l.plots)
            .any(|p| p.style.box_form == BoxForm::MeanSe && p.style.box_join),
        _ => false,
    });
    assert!(found);
}

/// A contour plot of three columns is read with the levels of its colour map.
#[test]
fn a_contour_of_xyz_columns() {
    let Some(d) = corpus_file("22685540__Hardness 210,211,212 .opju") else {
        return;
    };
    let p = &graph(&d, "210-1").layers[0].plots[0];
    assert!(p.heat.as_ref().is_some_and(|h| h.xyz.is_some()));
    assert_eq!(p.style.color_map.as_ref().map(|m| m.fills.len()), Some(30));
}

/// Fat bands: the symbol size comes from the column beside y, kept as that column.
#[test]
fn symbol_sizes_from_a_column() {
    let Some(d) = corpus_file("19228511__Fig2 metal_MoS2_fatband.opju") else {
        return;
    };
    let mut plots = graph(&d, "Graph3").layers.iter().flat_map(|l| &l.plots);
    assert!(plots.any(|p| p.style.by_column.as_ref().is_some_and(|b| b.size.is_some())));
}

/// The three series of a grouped chart of means keep one colour each.
#[test]
fn grouped_means_take_their_series_colour() {
    let Some(d) = corpus_file("17948755__Data_and_Graphs.opju") else {
        return;
    };
    for layer in &graph(&d, "Figure7a").layers {
        let first = layer.plots[0].style.color;
        assert!(layer.plots.iter().all(|p| p.style.color == first));
    }
}

/// The legend `\l(n)` of such a chart names series n: the sample is drawn in the fill of the
/// legend layer's plot n, which must be the colour of series n (one series a layer).
#[test]
fn grouped_means_legend_names_the_series_colours() {
    for (file, name) in [
        ("17948755__Data_and_Graphs.opju", "Figure7a"),
        ("17948755__Data_and_Graphs.opju", "Figure7b"),
        ("17948755__Data_and_Graphs.opju", "Figure7e"),
        ("17948755__ALD_Growth_rate.opju", "Graph1"),
        ("17948755__Material_characterization.opju", "Figure3b"),
    ] {
        let Some(d) = corpus_file(file) else {
            return;
        };
        let layers = &graph(&d, name).layers;
        let legend = layers
            .iter()
            .find(|l| l.legend.is_some())
            .expect("a legend");
        let series = layers.iter().filter(|l| !l.plots.is_empty());
        for (n, layer) in series.enumerate() {
            assert_eq!(
                legend.plots[n].style.fill,
                Some(layer.plots[0].style.color),
                "{name} series {n}"
            );
        }
    }
}

/// Reference lines with shading (0 to 30 red, 30 to 100 blue) and a dashed line of its own.
#[test]
fn reference_lines_shade_and_show() {
    use exodus_model::ShapeKind;
    let Some(d) = corpus_file("22004599__hydrualic_gradient.opju") else {
        return;
    };
    let shaded: Vec<_> = graph(&d, "Graph2").layers[0]
        .shapes
        .iter()
        .filter(|s| s.kind == ShapeKind::Rectangle)
        .map(|s| (s.from.0, s.to.0, s.fill))
        .collect();
    assert_eq!(
        shaded,
        [
            // 0 and 100 are the axis's own ends: on the frame, whatever the range.
            (30.0, f64::NEG_INFINITY, Some(Rgba(255, 0, 0, 25))),
            (30.0, f64::INFINITY, Some(Rgba(0, 0, 255, 25))),
        ]
    );
    let Some(d) = corpus_file("17864264__carrier_Zenodo.opju") else {
        return;
    };
    let lines: Vec<_> = graph(&d, "Graph68").layers[0]
        .shapes
        .iter()
        .filter(|s| s.kind == ShapeKind::Line)
        .map(|s| (s.from.0, s.color, s.dash.len()))
        .collect();
    assert_eq!(lines, [(15.8, Some(Rgba(0, 0, 255, 255)), 2)]);
}

/// Area fill to the next curve, error bar curves drawn as a band, and 100 % stacked columns.
#[test]
fn area_fill_bands_and_percent_stacks() {
    use exodus_model::{AreaTo, PlotKind};
    let Some(d) = corpus_file("20812208__Figure_2.opju") else {
        return;
    };
    let mut plots = graph(&d, "Graph8").layers.iter().flat_map(|l| &l.plots);
    assert!(plots.any(|p| p.style.area.is_some_and(|a| a.to == AreaTo::Next)));
    let Some(d) = corpus_file("24685760__average_data_zenodo.opju") else {
        return;
    };
    let mut plots = graph(&d, "Graph2").layers.iter().flat_map(|l| &l.plots);
    assert!(plots.any(|p| {
        p.style
            .error_bar
            .is_some_and(|e| e.band.is_some() && e.width == 0.0)
    }));
    let Some(d) = corpus_file("17853876__Figure_6_Keratinization_origin_file.opju") else {
        return;
    };
    let layer = &graph(&d, "cornealkeratinizationsco").layers[0];
    assert!(
        layer
            .plots
            .iter()
            .all(|p| p.kind == PlotKind::StackedColumn && p.style.percent)
    );
}

/// Vertical drop lines in their own width and colour, the automatic colour left to the plot.
#[test]
fn drop_lines_with_their_own_width_and_colour() {
    let Some(d) = corpus_file("20907345__edx_nano Cu.opju") else {
        return;
    };
    let mut plots = graph(&d, "Graph1").layers.iter().flat_map(|l| &l.plots);
    assert!(plots.any(|p| {
        p.style
            .drop_lines
            .as_ref()
            .is_some_and(|l| l.color.is_some() && l.dash.is_empty() && l.width > 0.0)
    }));
    let Some(d) = corpus_file("24349047__SCBO_Figs_and_data.opju") else {
        return;
    };
    let mut plots = graph(&d, "Graph1").layers.iter().flat_map(|l| &l.plots);
    assert!(plots.any(|p| {
        p.style
            .drop_lines
            .as_ref()
            .is_some_and(|l| l.color.is_none())
    }));
}

/// The line through the means of these box charts is dotted, as their previews show it.
#[test]
fn joined_means_are_dotted() {
    let Some(d) = corpus_file("17948755__Data_and_Graphs.opju") else {
        return;
    };
    let plots = &graph(&d, "Figure7a").layers[0].plots;
    assert!(
        plots
            .iter()
            .all(|p| p.style.box_join && !p.style.dash.is_empty())
    );
}

/// Columns filled white with a fine pattern keep their series' colour as rising lines.
#[test]
fn a_pattern_on_white_is_hatched_in_its_colour() {
    let Some(d) = corpus_file("19549171__Small_Science_Paper.opju") else {
        return;
    };
    let layers = &graph(&d, "Fig6a").layers;
    let hatched = layers
        .iter()
        .flat_map(|l| &l.plots)
        .filter(|p| p.style.hatch.is_some_and(|h| !h.cross && h.color.is_some()));
    assert_eq!(hatched.count(), 5);
}

/// Symbols coloured by a column show their levels on the layer's colour scale.
#[test]
fn a_column_coloured_scatter_has_its_colour_scale() {
    let Some(d) = corpus_file("22219801__fig2.opju") else {
        return;
    };
    let layers = &graph(&d, "Graph3").layers;
    assert!(layers.iter().any(|l| l.color_scale.is_some()));
}

/// Columns and boxes are seen through as their header says, the outline stays opaque.
#[test]
fn boxes_are_see_through() {
    let Some(d) = corpus_file("20328786__DATASET SOLMAT.opju") else {
        return;
    };
    let alphas: Vec<u8> = graph(&d, "Figr")
        .layers
        .iter()
        .flat_map(|l| &l.plots)
        .filter_map(|p| p.style.fill.map(|c| c.3))
        .collect();
    assert!(
        alphas.contains(&(255 - 204)) && alphas.contains(&(255 - 77)),
        "{alphas:?}"
    );
}

/// Cells a heat map leaves blank for want of a colour are said (`20121878`: one value below the
/// first level, whose colour code is not resolved).
#[test]
fn heat_map_cells_without_a_colour_say_so() {
    let Some(d) =
        corpus_file("20121878__Fig 4 + Fig S4 -  PCR 2D ipsc vs D0 1 after CHIR 15 jun.opju")
    else {
        return;
    };
    assert!(d.warnings.iter().any(|w| {
        w.subject == "Graph1" && w.message.contains("cells lie outside the colour levels")
    }));
}

/// The layer and the two corners of a shaded rectangle.
type Span = (usize, (f64, f64), (f64, f64));

/// A shaded range that ends at the axis ends still does after the range is changed, saved and
/// read back.
#[test]
fn shading_stays_on_the_frame_through_a_range_edit() {
    use exodus_model::{ShapeKind, Window};
    let dir = std::env::var_os("EXODUS_CORPUS").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join("Downloads/opju-corpus")
        },
        PathBuf::from,
    );
    let Ok(bytes) = std::fs::read(dir.join("22004599__hydrualic_gradient.opju")) else {
        return;
    };
    let mut e = exodus_opj::ProjectEdit::open(bytes).expect("opens");
    let spans = |g: &exodus_model::Graph| -> Vec<Span> {
        g.layers
            .iter()
            .enumerate()
            .flat_map(|(li, l)| l.shapes.iter().map(move |s| (li, s)))
            .filter(|(_, s)| s.kind == ShapeKind::Rectangle)
            .map(|(li, s)| (li, s.from, s.to))
            .collect()
    };
    let find = |p: &exodus_model::Project| {
        p.root
            .all_windows()
            .into_iter()
            .find_map(|w| match w {
                Window::Graph(g) if g.name == "Graph2" => Some(g.clone()),
                _ => None,
            })
            .expect("graph")
    };
    let g = find(e.project());
    let before = spans(&g);
    assert!(
        !before.is_empty()
            && before
                .iter()
                .all(|(_, a, b)| a.0.is_infinite() || a.1.is_infinite() || b.0.is_infinite()),
        "{before:?}"
    );
    let li = before[0].0;
    for k in [exodus_opj::GraphAxis::X, exodus_opj::GraphAxis::Y] {
        let a = if k == exodus_opj::GraphAxis::X {
            &g.layers[li].x
        } else {
            &g.layers[li].y
        };
        let span = a.to - a.from;
        e.set_axis_range(g.id, li, k, a.from - span * 0.1, a.to + span * 0.2)
            .expect("range");
    }
    let saved = e.to_bytes().expect("written");
    let back = exodus_opj::read_project(&saved).expect("read back").project;
    assert_eq!(spans(&find(&back)), before);
}

/// Value labels and a label column, with the size and offset of the curve header.
#[test]
fn value_labels_and_label_columns() {
    let Some(d) = corpus_file("17948755__Data_and_Graphs.opju") else {
        return;
    };
    let labels: Vec<_> = graph(&d, "Figure7a")
        .layers
        .iter()
        .flat_map(|l| &l.plots)
        .filter_map(|p| p.style.labels.as_ref())
        .collect();
    assert!(!labels.is_empty());
    assert!(
        labels
            .iter()
            .all(|l| l.from == exodus_model::LabelFrom::Y && l.offset != (0, 0))
    );
    let Some(d) = corpus_file("17568142__Fig1.2.S1.S2.opju") else {
        return;
    };
    assert!(
        graph(&d, "FIG1")
            .layers
            .iter()
            .flat_map(|l| &l.plots)
            .any(|p| matches!(
                p.style.labels.as_ref().map(|l| &l.from),
                Some(exodus_model::LabelFrom::Column(_))
            ))
    );
}

/// Stacked columns whose gradient runs to a lighter colour, lightness from the curve header.
#[test]
fn column_gradients() {
    let Some(d) = corpus_file("24713672__XPS_AC_first_wash.opju") else {
        return;
    };
    let lightness: Vec<u8> = graph(&d, "Graph2")
        .layers
        .iter()
        .flat_map(|l| &l.plots)
        .filter_map(|p| p.style.gradient)
        .collect();
    assert!(!lightness.is_empty() && lightness.iter().all(|l| (70..90).contains(l)));
}

/// A contour with the fill switched off draws labelled lines (`23399263`, whose preview shows
/// them on white); a filled one carries lines and labels at the levels its entries say.
#[test]
fn contour_lines_and_labels_by_level() {
    let lines = |file: &str, name: &str| {
        let d = corpus_file(file)?;
        let map = graph(&d, name).layers[0].plots[0].style.color_map.clone();
        Some(map.expect("a colour map").lines)
    };
    let shown = |l: &exodus_model::ContourLines| l.strokes.iter().filter(|s| s.1 > 0.0).count();
    let labels = |l: &exodus_model::ContourLines| l.labelled.iter().filter(|&&x| x).count();
    if let Some(l) = lines("23399263__velocity distribution.opju", "h018_AW0") {
        let l = l.expect("lines only");
        assert!(!l.filled && labels(&l) > 1 && (l.strokes[1].1 - 0.932).abs() < 1e-9);
    }
    let hardness = "22685540__Hardness 210,211,212 .opju";
    if let Some(l) = lines(hardness, "Sample212") {
        let l = l.expect("every level");
        assert!(l.filled && shown(&l) + 2 > l.strokes.len() && labels(&l) < 6);
    }
    if let Some(l) = lines(hardness, "211-1") {
        let l = l.expect("major levels");
        assert!(shown(&l) < 8 && labels(&l) == 0);
    }
    if let Some(l) = lines("4012308__data.opju", "Fig4b") {
        assert!(l.is_none());
    }
}

/// Two datasets no worksheet shows, one drawn over the other (`Clipb1` over `Clipb2`), and a
/// legend entry that names an error bar's own curve.
#[test]
fn loose_pairs_and_error_bar_entries_are_drawn() {
    if let Some(d) = corpus_file("22131617__All plots.opju") {
        let plots = &graph(&d, "Graph1H").layers[0].plots;
        let loose = plots
            .iter()
            .find_map(|p| p.function.as_ref().filter(|f| f.formula == "Clipb1"));
        assert!(loose.is_some_and(|f| !f.x.is_empty() && f.x.len() == f.y.len()));
    }
    if let Some(d) = corpus_file("20767290__Origin_dataset_TbAl2Ge2.opju") {
        let l = &graph(&d, "Graph11").layers[2];
        assert!(l.legend.as_ref().is_some_and(|t| t.text.contains("Cp(T)")));
    }
}

/// The group's width from the f32 at 0x2F; the usual 0.4 is left unset.
#[test]
fn column_widths() {
    let Some(d) = corpus_file("20592622__TOC_TN_P_and_K_Analysis.opju") else {
        return;
    };
    let w = graph(&d, "Graph1").layers[0].plots[0].style.column_width;
    assert!(w.is_some_and(|w| (w - 0.2).abs() < 1e-6), "{w:?}");
}

/// A straight line's label is shown only where its block does not hide it.
#[test]
fn hidden_labels_of_straight_lines() {
    let Some(d) = corpus_file("22852285__Static_mechanical_tests.opju") else {
        return;
    };
    let texts = |d: &Decoded, name: &str| -> Vec<String> {
        graph(d, name)
            .layers
            .iter()
            .flat_map(|l| l.texts.iter().map(|t| t.text.clone()))
            .collect()
    };
    let hidden = texts(&d, "Graph_SEA_Stepped");
    assert!(
        !hidden.iter().any(|t| t == "3.5" || t == "7.5"),
        "{hidden:?}"
    );
    let Some(d) = corpus_file("19114867__Urbach.opju") else {
        return;
    };
    let shown = texts(&d, "Graph2");
    assert!(shown.iter().any(|t| t.starts_with("1.52")), "{shown:?}");
}

/// Drop lines that join two scatter series of the same x, not the points and the axis.
#[test]
fn drop_lines_to_the_next_curve() {
    let Some(d) = corpus_file("17568142__Fig1.2.S1.S2.opju") else {
        return;
    };
    let plots = &graph(&d, "FIG1").layers[0].plots;
    assert!(
        plots
            .iter()
            .all(|p| p.style.drop_lines.as_ref().is_some_and(|l| l.to_next))
    );
}
