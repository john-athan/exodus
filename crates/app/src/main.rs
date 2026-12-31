//! `exodus`: opens an Origin `.opj` project and shows its graphs.
//!
//!   Exodus <file.opj> [more.opju ...]  a window for each file
//!   Exodus                            open the welcome screen
//!   exodus --svg <file.opj> <outdir>  every graph as SVG
//!   exodus --png <file.opj> <outdir>  every graph as PNG at scale 2
//!   exodus --compare <file.opju> <outdir> [--pictures]
//!                                       every graph beside Origin's thumbnail, scored
//!   exodus --csv <file.opj> <outdir>  every worksheet and matrix sheet as CSV
//!   exodus --ui <file.opj> <outdir>   the window in fixed states, as PNG (for checking),
//!                                       and the menu bar as text
//!   exodus --script <file.opj|example:|synth:RxC> <script.txt> <outdir>
//!                                       events replayed from a script, PNGs at its shots
//!   exodus --selftest-window <file.opj|synth:RxC> <outdir>
//!                                       (Windows) checks the real window from inside: sends it
//!                                       real messages, saves what it shows, exits 1 on a step
//!                                       without its effect
//!   exodus --icon <dir.iconset>       the application icon at every size, for iconutil
//!   exodus --windows-icon <file.ico>   the application icon as a Windows resource
//!   exodus --web-icons <dir>           icons for the web app
//!   exodus --register-file-types      (Windows) opens .opj and .opju with this program, for the
//!                                       current user; --unregister-file-types takes it back

// The command-line checks (script, preview, export) are not in the web build, and what only
// they use is dead there.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]
#![cfg_attr(all(windows, feature = "windows-gui"), windows_subsystem = "windows")]

mod accessibility;
mod analysis;
mod analysisview;
mod animate;
mod animview;
mod axisformat;
mod bandzoom;
mod bracketon;
mod brand;
mod colcalc;
mod coldrop;
mod colformview;
mod colname;
mod colwidth;
mod compare;
mod ctxmenu;
#[cfg(test)]
mod curves_recovery_tests;
mod customfit;
mod dates;
mod desk;
mod deskview;
mod draw;
mod edit;
#[cfg(not(target_arch = "wasm32"))]
mod export;
mod exportview;
mod figexport;
mod figfit;
mod figsave;
mod figure;
mod finish;
mod fitbook;
mod fitcustom;
mod fitlib;
mod fitmodel;
mod fitsave;
mod fitting;
mod fitview;
mod folders;
mod folderview;
mod formula;
mod graphstore;
mod gridscroll;
mod gridsel;
mod heatgraph;
#[cfg(all(test, target_os = "macos"))]
mod heatseams_tests;
mod heatview;
mod hidden;
#[cfg(not(target_arch = "wasm32"))]
mod icon;
mod imageimport;
mod imagepanel;
mod imageview;
mod importsheet;
mod importview;
mod ink;
mod inspector;
mod interact;
mod job;
mod labels;
mod layout;
mod layoutfile;
mod layoutpage;
mod links;
mod matrixstore;
mod menus;
#[allow(dead_code)]
mod motion;
mod navigation;
mod newgraph;
mod numfmt;
mod objects;
mod originview;
mod overlay;
mod pagecache;
mod paint;
mod panels;
mod panelview;
mod peaks;
mod peaksview;
mod platform;
mod plotstrip;
mod plotstyle;
mod plotstyleview;
#[cfg(not(target_arch = "wasm32"))]
mod preview;
mod probe;
mod process;
mod processview;
mod projectreport;
mod quality;
mod qualityview;
mod recovery;
mod refline;
mod reimport;
mod rows;
mod save;
mod savegraph;
mod saveview;
#[cfg(not(target_arch = "wasm32"))]
mod script;
mod search;
mod searchview;
mod selection;
#[cfg(windows)]
mod selftest;
mod session;
mod shapes;
mod sheetedit;
mod sheetexport;
mod sheetfill;
mod sheetfind;
mod sheetlive;
mod sheetmask;
mod sheetnew;
mod sheetreshape;
mod sheets;
mod sheetsort;
mod sheettabs;
mod sheettools;
mod sheetview;
mod sidebar;
mod sourcedock;
mod split;
mod statgraph;
mod stats;
mod studio;
mod symbols;
mod table;
mod textedit;
mod theme;
#[cfg(not(target_arch = "wasm32"))]
mod thumbcheck;
mod toolbar;
mod trace;
mod transitions;
mod transparency;
mod treeedit;
mod treejob;
mod turn3d;
mod valuesview;
mod view;
mod web;
mod welcome;

fn main() {
    // On the web the page drives the application; there is no command line and no exit.
    #[cfg(target_arch = "wasm32")]
    {
        web::start();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        native_main();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--svg", file, dir] => export::run(file, dir, export::Format::Svg),
        ["--png", file, dir] => export::run(file, dir, export::Format::Png),
        ["--csv", file, dir] => sheetexport::run(file, dir),
        ["--compare", file, dir] => thumbcheck::run(file, dir, false),
        ["--compare", file, dir, "--pictures"] => thumbcheck::run(file, dir, true),
        ["--ui", file, dir] => preview::run(file, dir),
        ["--script", file, script, dir] => script::run(file, script, dir),
        ["--icon", dir] => icon::run(dir),
        ["--windows-icon", path] => icon::windows(path),
        ["--web-icons", dir] => icon::web(dir),
        #[cfg(windows)]
        ["--selftest-window", file, dir] => selftest::run(file, dir),
        #[cfg(windows)]
        ["--register-file-types"] => view::register_file_types(true),
        #[cfg(windows)]
        ["--unregister-file-types"] => view::register_file_types(false),
        [] => view::open_files(&[]),
        files if !files.is_empty() && files.iter().all(|f| !f.starts_with("--")) => {
            view::open_files(files)
        }
        _ => {
            eprintln!(
                "usage: exodus <file.opj> [more.opj ...]\n       exodus --svg <file.opj> <outdir>\n       exodus --png <file.opj> <outdir>\n       exodus --csv <file.opj> <outdir>\n       exodus --ui <file.opj> <outdir>\n       exodus --script <file.opj|example:|synth:RxC> <script.txt> <outdir>\n       exodus --selftest-window <file.opj|synth:RxC> <outdir>   (Windows)\n       exodus --icon <dir.iconset>\n       exodus --windows-icon <file.ico>\n       exodus --web-icons <dir>\n       exodus --register-file-types | --unregister-file-types   (Windows, per user)"
            );
            2
        }
    };
    std::process::exit(code);
}
