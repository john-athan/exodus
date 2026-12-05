//! `ordinate`: opens an Origin `.opj` project and shows its graphs.
//!
//!   ordinate <file.opj>                 window
//!   ordinate --svg <file.opj> <outdir>  every graph as SVG
//!   ordinate --png <file.opj> <outdir>  every graph as PNG at scale 2

#[cfg(target_os = "macos")]
mod export;
#[cfg(target_os = "macos")]
mod rows;
#[cfg(target_os = "macos")]
mod table;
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
        [file] if !file.starts_with("--") => view::open(file),
        _ => {
            eprintln!(
                "usage: ordinate <file.opj>\n       ordinate --svg <file.opj> <outdir>\n       ordinate --png <file.opj> <outdir>"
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
