//! Lists the corpus files that hold two windows of one name, and for each the dataset names
//! the file holds more than once.
use ordinate_model::{Folder, Window};
use ordinate_opj::{CodePage, read_project, read_records};
use std::collections::HashMap;

fn walk(f: &Folder, path: &str, out: &mut Vec<(String, String, &'static str)>) {
    for w in &f.windows {
        let k = match w {
            Window::Workbook(_) => "book",
            Window::Matrix(_) => "matrix",
            Window::Graph(_) => "graph",
            Window::Note(_) => "note",
        };
        let n = w.name();
        out.push((n.to_lowercase(), format!("{path}/{n}#{}", w.id().0), k));
    }
    for s in &f.folders {
        walk(s, &format!("{path}/{}", s.name), out);
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    for p in files {
        let Some(ext) = p
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
        else {
            continue;
        };
        if ext != "opj" && ext != "opju" {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else {
            continue;
        };
        let Ok(d) = read_project(&bytes) else {
            continue;
        };
        let mut v = Vec::new();
        walk(&d.project.root, "", &mut v);
        let mut m: HashMap<&str, Vec<String>> = HashMap::new();
        for (k, full, kind) in &v {
            m.entry(k.as_str())
                .or_default()
                .push(format!("{full}({kind})"));
        }
        let mut d: Vec<_> = m.into_iter().filter(|(_, v)| v.len() > 1).collect();
        d.sort();
        if d.is_empty() {
            continue;
        }
        let mut names: HashMap<String, usize> = HashMap::new();
        if let Ok(rf) = read_records(&bytes) {
            for ds in &rf.datasets {
                let h = &ds.header.payload;
                let n = CodePage::Utf8.decode_cstr(h.get(0x58..0x58 + 25).unwrap_or_default());
                *names.entry(n).or_default() += 1;
            }
        }
        let mut twice: Vec<_> = names.into_iter().filter(|(_, n)| *n > 1).collect();
        twice.sort();
        println!(
            "{}\t{:?}\tdatasets named twice: {:?}",
            p.file_name().unwrap().to_string_lossy(),
            d.iter().map(|(_, v)| v.join(" ")).collect::<Vec<_>>(),
            twice
        );
    }
}
