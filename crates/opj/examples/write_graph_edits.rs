//! Writes a copy of each `.opj` or `.opju` given with graph edits, for checks outside this
//! crate: the renderer draws the edits (`ordinate --png` on the copy), liborigin reads the
//! written `.opj` files (`docs/saving.md`, "Graphs").
//!
//!   cargo run --release -p ordinate-opj --example write_graph_edits -- OUT_DIR FILE...
//!
//! In every graph, each edit the writer takes: the first layer's x range cut to its middle
//! half, its x title followed by " (edited)", the first plot red with a 3 pt dashed line, the
//! first free text followed by " (edited)". Edits the writer refuses are left out and counted.
//! Copies keep the file name; the inputs are only read.

use ordinate_model::{Folder, Graph, Rgba, Window};
use ordinate_opj::{GraphAxis, ProjectEdit};
use std::path::PathBuf;

fn graphs(f: &Folder, out: &mut Vec<Graph>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            out.push(g.clone());
        }
    }
    for s in &f.folders {
        graphs(s, out);
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(out) = args.next().map(PathBuf::from) else {
        eprintln!("usage: write_graph_edits OUT_DIR FILE...");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&out).expect("output folder");
    for file in args {
        let p = PathBuf::from(&file);
        let Ok(bytes) = std::fs::read(&p) else {
            eprintln!("{file}: cannot read");
            continue;
        };
        let Ok(mut e) = ProjectEdit::open(bytes) else {
            eprintln!("{file}: not opened for editing");
            continue;
        };
        let mut gs = Vec::new();
        graphs(&e.project().root, &mut gs);
        let (mut done, mut refused) = (0, 0);
        for g in &gs {
            let Some(l) = g.layers.first() else { continue };
            let (a, b) = (l.x.from, l.x.to);
            let tries = [
                e.set_axis_range(g.id, 0, GraphAxis::X, a + (b - a) / 4.0, b - (b - a) / 4.0),
                e.set_axis_title(g.id, 0, GraphAxis::X, &format!("{} (edited)", l.x.title)),
                e.set_plot_color(g.id, 0, 0, Rgba(255, 0, 0, 255)),
                e.set_plot_line_width(g.id, 0, 0, 3.0),
                e.set_plot_line_style(g.id, 0, 0, 1),
                match l.texts.first() {
                    Some(t) => e.set_text(g.id, 0, 0, &format!("{} (edited)", t.text)),
                    None => Ok(()),
                },
            ];
            for t in tries {
                match t {
                    Ok(()) => done += 1,
                    Err(_) => refused += 1,
                }
            }
        }
        match e.to_bytes() {
            Ok(b) => {
                let name = p.file_name().expect("a file name");
                std::fs::write(out.join(name), b).expect("write the copy");
                println!("{file}: {done} edits written, {refused} refused");
            }
            Err(err) => println!("{file}: not written: {err}"),
        }
    }
}
