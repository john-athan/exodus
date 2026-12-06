//! QA probe: every graph of a file with the book each plot reads (by id and name), so a
//! file with two books of one name shows which one a graph plots. A plot on a categorical x
//! axis whose x column has no value inside the axis range is flagged `OFF-AXIS` (it would
//! draw nothing). Usage: qa3_plots FILE...
use ordinate_model::{ColumnData, ColumnRef, Folder, Window};
use ordinate_opj::read_project;

fn numbers(root: &Folder, r: &ColumnRef) -> Vec<f64> {
    let Some(Window::Workbook(b)) = root.window(r.book_id) else {
        return Vec::new();
    };
    let Some(c) = b
        .sheets
        .iter()
        .find(|s| s.name == r.sheet)
        .and_then(|s| s.columns.iter().find(|c| c.name == r.column))
    else {
        return Vec::new();
    };
    match &c.data {
        ColumnData::Numeric(v) => v.iter().copied().filter(|x| x.is_finite()).collect(),
        _ => Vec::new(),
    }
}

fn walk(f: &Folder, path: &str, root: &Folder, file: &str) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            println!("{path}/{}#{}", g.name, g.id.0);
            for (li, l) in g.layers.iter().enumerate() {
                let (lo, hi) = (l.x.from.min(l.x.to), l.x.from.max(l.x.to));
                for p in &l.plots {
                    let found = root.window(p.y.book_id).map(|b| b.name().to_string());
                    println!(
                        "  L{li} {:?} {:?} dash {:?} y={}#{}!{}!{} resolves {:?}",
                        p.kind,
                        p.style.connect,
                        p.style.dash,
                        p.y.book,
                        p.y.book_id.0,
                        p.y.sheet,
                        p.y.column,
                        found
                    );
                    if l.x.categories.is_some()
                        && let Some(x) = &p.x
                    {
                        let v = numbers(root, x);
                        if !v.is_empty() && v.iter().all(|&t| t < lo || t > hi) {
                            println!(
                                "OFF-AXIS\t{file}\t{path}/{}\tL{li}\t{}\tx {lo}..{hi}, values {}..{}",
                                g.name,
                                p.y.column,
                                v.iter().copied().fold(f64::INFINITY, f64::min),
                                v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                            );
                        }
                    }
                }
            }
        }
    }
    for s in &f.folders {
        walk(s, &format!("{path}/{}", s.name), root, file);
    }
}

fn main() {
    for p in std::env::args().skip(1) {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{p}: {e}");
                continue;
            }
        };
        let name = std::path::Path::new(&p)
            .file_name()
            .map_or(p.clone(), |n| n.to_string_lossy().into_owned());
        match read_project(&bytes) {
            Ok(d) => walk(&d.project.root, "", &d.project.root, &name),
            Err(e) => eprintln!("{p}: {e}"),
        }
    }
}
