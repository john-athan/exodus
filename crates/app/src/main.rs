//! `exodus`: opens an Origin `.opj` project and shows its graphs.
//!
//!   Exodus <file.opj> [more.opju ...]  a window for each file
//!   Exodus                            (in exodus.app only) the open panel
//!   exodus --svg <file.opj> <outdir>  every graph as SVG
//!   exodus --png <file.opj> <outdir>  every graph as PNG at scale 2
//!   exodus --ui <file.opj> <outdir>   the window in fixed states, as PNG (for checking),
//!                                       and the menu bar as text
//!   exodus --script <file.opj|synth:RxC> <script.txt> <outdir>
//!                                       events replayed from a script, PNGs at its shots
//!   exodus --icon <dir.iconset>       the application icon at every size, for iconutil

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod animate;
#[cfg(target_os = "macos")]
mod animview;
#[cfg(target_os = "macos")]
mod axisformat;
#[cfg(target_os = "macos")]
mod bandzoom;
#[cfg(target_os = "macos")]
mod coldrop;
#[cfg(target_os = "macos")]
mod ctxmenu;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod customfit;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod dates;
#[cfg(target_os = "macos")]
mod draw;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod edit;
#[cfg(target_os = "macos")]
mod export;
#[cfg(target_os = "macos")]
mod exportview;
#[cfg(target_os = "macos")]
mod figexport;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod figure;
#[cfg(target_os = "macos")]
mod fitcustom;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod fitmodel;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod fitting;
#[cfg(target_os = "macos")]
mod fitview;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod folders;
#[cfg(target_os = "macos")]
mod folderview;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod formula;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod graphstore;
#[cfg(target_os = "macos")]
mod gridscroll;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod gridsel;
#[cfg(target_os = "macos")]
mod icon;
#[cfg(target_os = "macos")]
mod importview;
#[cfg(target_os = "macos")]
mod interact;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod layout;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod layoutfile;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod links;
#[cfg(target_os = "macos")]
mod menus;
#[allow(dead_code)]
mod motion;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod newgraph;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod numfmt;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod objects;
mod originview;
#[cfg(target_os = "macos")]
mod overlay;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod paint;
#[cfg(target_os = "macos")]
mod plotstrip;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod plotstyle;
#[cfg(target_os = "macos")]
mod plotstyleview;
#[cfg(target_os = "macos")]
mod preview;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod rows;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod save;
#[cfg(target_os = "macos")]
mod saveview;
#[cfg(target_os = "macos")]
mod script;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod search;
#[cfg(target_os = "macos")]
mod searchview;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod selection;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod sheetedit;
#[cfg(target_os = "macos")]
mod sheettabs;
#[cfg(target_os = "macos")]
mod sheetview;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod split;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod stats;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod table;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod textedit;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod theme;
#[cfg(target_os = "macos")]
mod valuesview;
#[cfg(target_os = "macos")]
mod view;

#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--svg", file, dir] => export::run(file, dir, export::Format::Svg),
        ["--png", file, dir] => export::run(file, dir, export::Format::Png),
        ["--ui", file, dir] => preview::run(file, dir),
        ["--script", file, script, dir] => script::run(file, script, dir),
        ["--icon", dir] => icon::run(dir),
        [] if view::bundled() => view::open_files(&[]),
        files if !files.is_empty() && files.iter().all(|f| !f.starts_with("--")) => {
            view::open_files(files)
        }
        _ => {
            eprintln!(
                "usage: exodus <file.opj> [more.opj ...]\n       exodus --svg <file.opj> <outdir>\n       exodus --png <file.opj> <outdir>\n       exodus --ui <file.opj> <outdir>\n       exodus --script <file.opj|synth:RxC> <script.txt> <outdir>\n       exodus --icon <dir.iconset>"
            );
            2
        }
    };
    std::process::exit(code);
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("exodus runs on macOS only so far");
    std::process::exit(1);
}
