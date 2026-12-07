//! Counts the graphs of project files by how faithfully ordinate draws them (`fidelity`) and
//! whether the file holds Origin's thumbnail of them. Prints one line per graph that is not
//! faithful with `--list`, then the totals. Usage: fidelity [--list] <file | @listfile>...
use ordinate_opj::fidelity::{Fidelity, png_size};

fn main() {
    let mut list = false;
    // [faithful, approximate, incomplete, unsupported] each as (with thumbnail, without)
    let mut n = [[0usize; 2]; 4];
    let (mut files, mut failed) = (0, 0);
    let mut biggest = (0u32, 0u32, String::new());
    let mut args: Vec<String> = Vec::new();
    for a in std::env::args().skip(1) {
        match a.strip_prefix('@') {
            Some(l) => args.extend(
                std::fs::read_to_string(l)
                    .unwrap_or_default()
                    .lines()
                    .map(String::from),
            ),
            None => args.push(a),
        }
    }
    for arg in args {
        if arg == "--list" {
            list = true;
            continue;
        }
        let Ok(bytes) = std::fs::read(&arg) else {
            continue;
        };
        let name = std::path::Path::new(&arg)
            .file_name()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let Ok(f) = ordinate_opj::read_project_file(&bytes) else {
            failed += 1;
            continue;
        };
        files += 1;
        for p in &f.previews {
            let k = p.assessment.level as usize;
            n[k][usize::from(p.png.is_none())] += 1;
            if let Some((w, h)) = p.png.as_deref().and_then(png_size)
                && u64::from(w) * u64::from(h) > u64::from(biggest.0) * u64::from(biggest.1)
            {
                biggest = (w, h, format!("{name} {}", p.name));
            }
            if list && p.assessment.level != Fidelity::Faithful {
                println!(
                    "{name}\t{}\t{:?}\t{}\t{}",
                    p.name,
                    p.assessment.level,
                    if p.png.is_some() { "thumb" } else { "none" },
                    p.assessment.reason()
                );
            }
        }
    }
    println!("files {files} unreadable {failed}");
    for (k, l) in ["faithful", "approximate", "incomplete", "unsupported"]
        .iter()
        .enumerate()
    {
        println!("{l}: {} with a thumbnail, {} without", n[k][0], n[k][1]);
    }
    println!(
        "largest thumbnail {}x{} {}",
        biggest.0, biggest.1, biggest.2
    );
}
