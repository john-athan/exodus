//! `ordinate`: opens an Origin `.opj` project and shows its graphs.
//!
//!   ordinate <file.opj>                 window
//!   ordinate --svg <file.opj> <outdir>  every graph as SVG
//!   ordinate --png <file.opj> <outdir>  every graph as PNG at scale 2
//!   ordinate --ui <file.opj> <outdir>   the window in fixed states, as PNG (for checking)

#[cfg(target_os = "macos")]
mod draw;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod edit;
#[cfg(target_os = "macos")]
mod export;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod figure;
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
#[cfg(target_os = "macos")]
mod interact;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod layout;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod layoutfile;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod numfmt;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod paint;
#[cfg(target_os = "macos")]
mod preview;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod rows;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod selection;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod split;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod table;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod textedit;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod theme;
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
        [file] if !file.starts_with("--") => view::open(file),
        _ => {
            eprintln!(
                "usage: ordinate <file.opj>\n       ordinate --svg <file.opj> <outdir>\n       ordinate --png <file.opj> <outdir>\n       ordinate --ui <file.opj> <outdir>"
            );
            2
        }
    };
    std::process::exit(code);
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("ordinate runs on macOS only so far");
    std::process::exit(1);
}
