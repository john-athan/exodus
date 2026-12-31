//! `.opju` as a whole project: the record grammar walked over the corpus, and the project
//! assembled from it. Read only; skipped when the corpus is absent.

use exodus_model::{Folder, Window};
use exodus_opj::Opju;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn corpus_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })
        .filter(|d| d.is_dir());
    if dir.is_none() {
        if std::env::var("EXODUS_REQUIRE_CORPUS").is_ok_and(|v| v == "1") {
            panic!("EXODUS_REQUIRE_CORPUS=1 but the corpus is absent");
        }
        eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
    }
    dir
}

fn opju_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in [dir.to_path_buf(), dir.join("reader-tests")] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("opju"))
                {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    v
}

/// The stop reason with its numbers taken out, for a tally.
fn shape(s: &str) -> String {
    let mut out = String::new();
    let mut digits = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('N');
            }
            digits = true;
        } else {
            digits = false;
            out.push(c);
        }
    }
    out
}

/// `EXODUS_DUMP=<part of a file name>`: lists the datasets and windows the walk found.
#[test]
fn dump_one_file() {
    let Some(dir) = corpus_dir() else { return };
    let Ok(want) = std::env::var("EXODUS_DUMP") else {
        return;
    };
    for p in opju_files(&dir) {
        if !p.to_string_lossy().contains(&want) {
            continue;
        }
        let b = std::fs::read(&p).unwrap();
        let o = Opju::parse(&b).unwrap();
        let t = o.tree();
        let name = |h: &[u8], at: usize| -> String {
            let f = h.get(at..at + 25).unwrap_or_default();
            String::from_utf8_lossy(&f[..f.iter().position(|&b| b == 0).unwrap_or(f.len())])
                .into_owned()
        };
        for (i, d) in t.datasets.iter().enumerate() {
            eprintln!(
                "ds {:4} @{:#x} {:?} blob {:#x}+{}",
                i + 1,
                d.header.offset,
                name(&d.header.payload, 0x58),
                d.blob.0,
                d.blob.1
            );
        }
        if let Ok(dsn) = std::env::var("EXODUS_DUMP_DS") {
            for d in &t.datasets {
                if name(&d.header.payload, 0x58) != dsn {
                    continue;
                }
                let blob = &b[d.blob.0..d.blob.0 + d.blob.1];
                eprintln!("blob {:02x?}", &blob[..blob.len().min(160)]);
                for (k, x) in d.extras.iter().enumerate() {
                    eprintln!(
                        "extra {k} {:?} {}: {:?}",
                        x.frame,
                        x.payload.len(),
                        String::from_utf8_lossy(&x.payload[..x.payload.len().min(600)])
                    );
                    eprintln!("   {:02x?}", &x.payload[..x.payload.len().min(200)]);
                }
            }
        }
        if std::env::var_os("EXODUS_DUMP_WHDR").is_some() {
            for n in &t.notes {
                eprintln!(
                    "nhdr {:20} {}",
                    String::from_utf8_lossy(&n.label),
                    n.header
                        .payload
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            for w in &t.windows {
                let h = &w.header.payload;
                eprintln!(
                    "whdr {:14} {}",
                    name(h, 2),
                    h[0x18..0x80.min(h.len())]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
        for (i, w) in t.windows.iter().enumerate() {
            let ids: Vec<u16> = w
                .layers
                .iter()
                .flat_map(|l| &l.curves)
                .map(|c| u16::from_le_bytes([c.header.payload[4], c.header.payload[5]]))
                .collect();
            eprintln!(
                "win {i} @{:#x} {:?} label {:?} layers {} hdr {} curves {ids:?}",
                w.header.offset,
                name(&w.header.payload, 2),
                String::from_utf8_lossy(&w.label),
                w.layers.len(),
                w.header.payload.len()
            );
        }
        fn leaves(f: &exodus_opj::opju_tree::FolderNode, depth: usize) {
            let ids: Vec<String> = f
                .leaves
                .iter()
                .map(|l| format!("{:02x?}", l.payload))
                .collect();
            eprintln!(
                "{:depth$}folder {:?}: {ids:?}",
                "",
                String::from_utf8_lossy(&f.name)
            );
            for s in &f.folders {
                leaves(s, depth + 2);
            }
        }
        if let Some(r) = &t.root {
            leaves(r, 0);
        }
        let d = exodus_opj::read_project(&b).unwrap();
        show(&d.project.root, 0);
        for w in &d.warnings {
            eprintln!("warning @{:#x} {}: {}", w.offset, w.subject, w.message);
        }
    }
}

fn show(f: &Folder, depth: usize) {
    eprintln!("{:depth$}[{}]", "", f.name);
    for w in &f.windows {
        match w {
            Window::Workbook(b) => {
                eprintln!("{:depth$}  book {} {:?}", "", b.name, b.label);
                for s in &b.sheets {
                    for c in &s.columns {
                        let n = match &c.data {
                            exodus_model::ColumnData::Numeric(v) => {
                                format!(
                                    "{} numbers {:?}",
                                    v.len(),
                                    v.iter().take(2).collect::<Vec<_>>()
                                )
                            }
                            exodus_model::ColumnData::Text(v) => {
                                format!("{} texts {:?}", v.len(), &v[..v.len().min(8)])
                            }
                            exodus_model::ColumnData::Mixed(v) => format!("{} mixed", v.len()),
                        };
                        eprintln!(
                            "{:depth$}    {}!{} {:?} {:?} {:?} {:?} {n}",
                            "", s.name, c.name, c.designation, c.long_name, c.units, c.comments
                        );
                    }
                }
            }
            Window::Matrix(m) => {
                eprintln!("{:depth$}  matrix {} {} sheets", "", m.name, m.sheets.len())
            }
            Window::Graph(g) => {
                eprintln!(
                    "{:depth$}  graph {} {:?} {}x{} {} layers",
                    "",
                    g.name,
                    g.label,
                    g.width,
                    g.height,
                    g.layers.len()
                );
                for l in &g.layers {
                    eprintln!(
                        "{:depth$}    x {}..{} {:?} y {}..{} {:?}; plots {:?}; texts {:?}",
                        "",
                        l.x.from,
                        l.x.to,
                        l.x.title,
                        l.y.from,
                        l.y.to,
                        l.y.title,
                        l.plots.iter().map(|p| &p.name).collect::<Vec<_>>(),
                        l.texts.iter().map(|t| &t.text).collect::<Vec<_>>()
                    );
                }
            }
            Window::Note(n) => eprintln!(
                "{:depth$}  note {} {:?}",
                "",
                n.name,
                n.text.chars().take(60).collect::<String>()
            ),
        }
    }
    for s in &f.folders {
        show(s, depth + 2);
    }
}

#[test]
fn the_grammar_walks_the_corpus() {
    let Some(dir) = corpus_dir() else { return };
    let files = opju_files(&dir);
    let (mut whole, mut windows, mut layers, mut curves, mut notes, mut datasets) =
        (0, 0, 0, 0, 0, 0);
    let mut stops: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for p in &files {
        let b = std::fs::read(p).unwrap();
        let o = Opju::parse(&b).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let t = o.tree();
        datasets += t.datasets.len();
        windows += t.windows.len();
        for w in &t.windows {
            layers += w.layers.len();
            curves += w.layers.iter().map(|l| l.curves.len()).sum::<usize>();
        }
        notes += t.notes.len();
        match &t.stopped {
            None => whole += 1,
            Some(e) => {
                let k = shape(&e.to_string());
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                if std::env::var_os("EXODUS_SHOW_STOPS").is_some() {
                    let last = t.datasets.last().map(|d| (d.header.offset, d.blob));
                    let next: Vec<usize> = o
                        .columns()
                        .iter()
                        .map(|c| c.offset)
                        .filter(|&c| c > e.offset)
                        .take(2)
                        .collect();
                    eprintln!("STOP {name}: {e}; last dataset {last:x?}; next columns {next:x?}");
                }
                let entry = stops.entry(k).or_insert((0, name));
                entry.0 += 1;
            }
        }
    }
    eprintln!(
        "{whole} of {} files walk to the end of the project tree: {datasets} datasets, \
         {windows} windows, {layers} layers, {curves} curves, {notes} notes",
        files.len()
    );
    for (k, (n, f)) in &stops {
        eprintln!("  {n:4} {k}  (e.g. {f})");
    }
}

fn count(f: &Folder, c: &mut BTreeMap<&'static str, usize>) {
    *c.entry("folders").or_default() += 1;
    for w in &f.windows {
        match w {
            Window::Workbook(b) => {
                *c.entry("workbooks").or_default() += 1;
                *c.entry("sheets").or_default() += b.sheets.len();
                *c.entry("columns").or_default() +=
                    b.sheets.iter().map(|s| s.columns.len()).sum::<usize>();
            }
            Window::Matrix(_) => *c.entry("matrices").or_default() += 1,
            Window::Graph(g) => {
                *c.entry("graphs").or_default() += 1;
                *c.entry("graph layers").or_default() += g.layers.len();
                *c.entry("plots").or_default() +=
                    g.layers.iter().map(|l| l.plots.len()).sum::<usize>();
            }
            Window::Note(_) => *c.entry("notes").or_default() += 1,
        }
    }
    for s in &f.folders {
        count(s, c);
    }
}

#[test]
fn the_corpus_opens_as_projects() {
    let Some(dir) = corpus_dir() else { return };
    let files = opju_files(&dir);
    let mut opened = 0;
    let mut c = BTreeMap::new();
    let mut warn: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for p in &files {
        let b = std::fs::read(p).unwrap();
        let d = match exodus_opj::read_project(&b) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("FAIL {}: {e}", p.file_name().unwrap().to_string_lossy());
                continue;
            }
        };
        opened += 1;
        count(&d.project.root, &mut c);
        let file = p.file_name().unwrap().to_string_lossy().to_string();
        for w in &d.warnings {
            warn.entry(shape(&w.message)).or_insert((0, file.clone())).0 += 1;
        }
    }
    eprintln!(
        "{opened} of {} .opju files open as a project: {c:?}",
        files.len()
    );
    let mut w: Vec<_> = warn.into_iter().collect();
    w.sort_by_key(|x| std::cmp::Reverse(x.1.0));
    for (m, (n, f)) in w.iter().take(30) {
        eprintln!("  {n:6} {m}  (e.g. {f})");
    }
    assert_eq!(opened, files.len());
}

/// A file outside the corpus, named by `EXODUS_PRIVATE_OPJU`, must open too. Nothing of it
/// is printed.
#[test]
fn the_private_file_opens_when_given() {
    let Some(p) = std::env::var_os("EXODUS_PRIVATE_OPJU") else {
        return;
    };
    let b = std::fs::read(p).expect("EXODUS_PRIVATE_OPJU names a readable file");
    assert!(exodus_opj::read_project(&b).is_ok());
}

/// `EXODUS_SURVEY_04=1`: what the first record after each codec 04 blob holds.
#[test]
fn survey_codec_04() {
    let Some(dir) = corpus_dir() else { return };
    if std::env::var_os("EXODUS_SURVEY_04").is_none() {
        return;
    }
    let mut kinds: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for p in opju_files(&dir) {
        let b = std::fs::read(&p).unwrap();
        let o = Opju::parse(&b).unwrap();
        for d in &o.tree().datasets {
            if d.blob.1 == 0 || b[d.blob.0] != 4 {
                continue;
            }
            let x = &d.extras[0].payload;
            let mut marks: Vec<&str> = [
                "_MSER_STRINGS_PSET",
                "_Storage_Cell_Ref_Data_",
                "SYSTEM",
                "FitCurve",
            ]
            .into_iter()
            .filter(|m| x.windows(m.len()).any(|w| w == m.as_bytes()))
            .collect();
            if marks.is_empty() {
                marks.push("none");
            }
            let n = p.file_name().unwrap().to_string_lossy().to_string();
            if let Ok(f) = std::env::var("EXODUS_SURVEY_FILE")
                && n.contains(&f)
            {
                let m = b"_MSER_STRINGS_PSET";
                let at = x
                    .windows(m.len())
                    .position(|w| w == m)
                    .map_or(0, |i| i + m.len());
                let blob = &b[d.blob.0..d.blob.0 + d.blob.1];
                eprintln!(
                    "{:?}\n  blob {:02x?}\n  set {:02x?}\n  {:?}",
                    String::from_utf8_lossy(&d.header.payload[0x58..0x58 + 25]),
                    &blob[..blob.len().min(48)],
                    &x[at..x.len().min(at + 48)],
                    String::from_utf8_lossy(&x[at..x.len().min(at + 200)])
                );
            }
            kinds.entry(marks.join("+")).or_insert((0, n)).0 += 1;
        }
    }
    for (k, (n, f)) in kinds {
        eprintln!("{n:6} {k}  (e.g. {f})");
    }
}

fn all_columns(f: &Folder, out: &mut Vec<(String, String, exodus_model::Column)>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            for s in &b.sheets {
                for c in &s.columns {
                    out.push((b.name.clone(), s.name.clone(), c.clone()));
                }
            }
        }
    }
    for s in &f.folders {
        all_columns(s, out);
    }
}

fn open(dir: &std::path::Path, name: &str) -> exodus_opj::Decoded {
    let b = std::fs::read(dir.join(name)).unwrap();
    exodus_opj::read_project(&b).unwrap()
}

fn texts(c: &exodus_model::Column) -> Vec<String> {
    match &c.data {
        exodus_model::ColumnData::Text(v) => v.clone(),
        other => panic!("{}: not text: {other:?}", c.name),
    }
}

/// The structures of `docs/format/opju.md`, each on the file that proves it.
#[test]
fn proving_files_decode_as_documented() {
    let Some(dir) = corpus_dir() else { return };
    // UTF-8 column labels: "2θ" in degrees.
    let d = open(&dir, "23931668__Scherrer_Analysis_Default_Template.opju");
    let mut cols = Vec::new();
    all_columns(&d.project.root, &mut cols);
    let (_, _, a) = &cols[0];
    assert_eq!(
        (a.long_name.as_str(), a.units.as_str()),
        ("2\u{3b8}", "\\f:m(\u{b0})")
    );
    assert_eq!(d.project.root.folders[0].name, "Folder1");

    // Codec 04 with one string: `Bigaussian`, then 15 empty cells.
    let d = open(
        &dir,
        "10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_truncated_and_fit.opju",
    );
    let mut cols = Vec::new();
    all_columns(&d.project.root, &mut cols);
    let big: Vec<_> = cols
        .iter()
        .filter(|(_, _, c)| matches!(&c.data, exodus_model::ColumnData::Text(v) if v.first().is_some_and(|s| s == "Bigaussian")))
        .collect();
    let shapes: Vec<(usize, usize)> = big
        .iter()
        .map(|(_, _, c)| {
            let t = texts(c);
            (t.len(), t.iter().filter(|s| !s.is_empty()).count())
        })
        .collect();
    assert!(shapes.contains(&(16, 1)), "{shapes:?}");

    // Codec 04 with five strings at byte offsets 0, 6, 13, 20, 27.
    let d = open(&dir, "11043571__Figure_3.opju");
    let mut cols = Vec::new();
    all_columns(&d.project.root, &mut cols);
    let want = ["1 min", "27 min", "35 min", "60 min", "24 hrs"];
    assert!(cols.iter().any(|(_, _, c)| matches!(&c.data,
        exodus_model::ColumnData::Text(v) if v.len() == 32 && v[..5] == want && v[5..].iter().all(String::is_empty))));

    // Graphs come through graph.rs: the layer, its axis titles and three plots.
    let d = open(&dir, "10715905__Fig2b.opju");
    let mut graphs = Vec::new();
    fn find(f: &Folder, g: &mut Vec<exodus_model::Graph>) {
        for w in &f.windows {
            if let Window::Graph(x) = w {
                g.push(x.clone());
            }
        }
        for s in &f.folders {
            find(s, g);
        }
    }
    find(&d.project.root, &mut graphs);
    assert_eq!(graphs.len(), 1);
    let l = &graphs[0].layers[0];
    assert_eq!(l.plots.len(), 3);
    assert_eq!((l.x.from, l.x.to), (0.01, 2.25));
    assert!(l.y.title.contains("Apparent Permselecitivity"));

    // Notes: the CIF files kept as notes, with their names.
    let d = open(&dir, "13959907__NF_GapRadDam_Data.opju");
    let mut c = BTreeMap::new();
    count(&d.project.root, &mut c);
    assert!(c.get("notes").copied().unwrap_or(0) >= 7, "{c:?}");
}

/// `EXODUS_SURVEY_WIN=<hex offsets>`: the values of window header bytes across the corpus.
#[test]
fn survey_window_bytes() {
    let Some(dir) = corpus_dir() else { return };
    let Ok(offs) = std::env::var("EXODUS_SURVEY_WIN") else {
        return;
    };
    let offs: Vec<usize> = offs
        .split(',')
        .map(|s| usize::from_str_radix(s.trim_start_matches("0x"), 16).unwrap())
        .collect();
    let mut tally: BTreeMap<(usize, u8), (usize, String)> = BTreeMap::new();
    for p in opju_files(&dir) {
        let b = std::fs::read(&p).unwrap();
        let o = Opju::parse(&b).unwrap();
        let f = p.file_name().unwrap().to_string_lossy().to_string();
        for w in &o.tree().windows {
            let h = &w.header.payload;
            let n: String = String::from_utf8_lossy(&h[2..27])
                .split('\0')
                .next()
                .unwrap_or("")
                .to_string();
            for &at in &offs {
                if let Some(&v) = h.get(at) {
                    tally.entry((at, v)).or_insert((0, format!("{f} {n}"))).0 += 1;
                }
            }
        }
    }
    for ((at, v), (n, e)) in tally {
        eprintln!("{at:#x} = {v:02x}: {n:5}  (e.g. {e})");
    }
}

fn all_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in [dir.to_path_buf(), dir.join("reader-tests")] {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opju") || x.eq_ignore_ascii_case("opj")
                }) {
                    v.push(p);
                }
            }
        }
    }
    v.sort();
    v
}

/// Window placement over both formats: the state bits, the hidden flag against the project
/// tree, the rectangles and the dates.
#[test]
fn window_placement_over_the_corpus() {
    use exodus_opj::{PlacedKind, WindowState};
    let Some(dir) = corpus_dir() else { return };
    let mut t: BTreeMap<String, usize> = BTreeMap::new();
    let mut example: BTreeMap<String, String> = BTreeMap::new();
    let show = std::env::var("EXODUS_SHOW_PLACEMENT").ok();
    for p in all_files(&dir) {
        let b = std::fs::read(&p).unwrap();
        let f = p.file_name().unwrap().to_string_lossy().to_string();
        let ext = if f.ends_with(".opju") { "opju" } else { "opj" };
        let Ok(pl) = exodus_opj::read_placements(&b) else {
            *t.entry(format!("{ext} unreadable")).or_default() += 1;
            continue;
        };
        let has_tree = pl.iter().any(|x| !x.folder.is_empty());
        for x in &pl {
            if show.as_deref().is_some_and(|s| f.contains(s)) {
                eprintln!("{f}: {x:?}");
            }
            let mut add = |k: String| {
                example
                    .entry(k.clone())
                    .or_insert_with(|| format!("{f} {}", x.name));
                *t.entry(k).or_default() += 1;
            };
            let kind = if x.kind == PlacedKind::Note {
                "note"
            } else {
                "window"
            };
            add(format!("{ext} {kind} {:?}", x.state));
            if x.kind == PlacedKind::Window && has_tree {
                add(format!(
                    "{ext} hidden={} in_tree={}",
                    x.hidden,
                    !x.folder.is_empty()
                ));
            }
            let r = x.rect;
            if x.kind == PlacedKind::Window && (r.right <= r.left || r.bottom <= r.top) {
                add(format!("{ext} empty rect {:?}", x.state));
            }
            match (x.created, x.modified) {
                (Some(c), Some(m)) if c <= m + 1e-6 => {
                    add(format!("{ext} {kind} created <= modified"))
                }
                (Some(_), Some(_)) => add(format!("{ext} {kind} created > modified")),
                _ => add(format!("{ext} {kind} no dates")),
            }
            if x.state == WindowState::Maximized {
                assert!(x.kind == PlacedKind::Window);
            }
            if x.kind == PlacedKind::Window {
                let (c, m) = (
                    x.created.expect("window date"),
                    x.modified.expect("window date"),
                );
                assert!(c <= m + 1e-6, "{f} {}", x.name);
            }
        }
    }
    for (k, n) in &t {
        eprintln!(
            "{n:6} {k}  (e.g. {})",
            example.get(k).map_or("", String::as_str)
        );
    }
}

/// The file lists windows from the back of the stack to the front. Only the active window of
/// Origin's MDI area can be maximized, so wherever the current folder shows a maximized window
/// beside others, it must be the last one listed.
#[test]
fn file_order_is_the_window_stack_over_the_corpus() {
    use exodus_opj::{PlacedKind, WindowState};
    let Some(dir) = corpus_dir() else { return };
    let (mut folders, mut chance) = (0usize, 0.0);
    for p in all_files(&dir) {
        let Ok(f) = exodus_opj::read_project_file(&std::fs::read(&p).unwrap()) else {
            continue;
        };
        let Some(path) = &f.current_folder else {
            continue;
        };
        let mut at = &f.decoded.project.root;
        for &i in path {
            at = &at.folders[i];
        }
        let shown: Vec<_> = f
            .placements
            .iter()
            .filter(|w| w.kind == PlacedKind::Window && !w.hidden)
            .filter(|w| w.state != WindowState::Minimized)
            .filter(|w| at.windows.iter().any(|m| m.id() == w.id))
            .collect();
        let maximized = shown
            .iter()
            .filter(|w| w.state == WindowState::Maximized)
            .count();
        if shown.len() < 2 || maximized == 0 {
            continue;
        }
        let front = shown.last().expect("two or more");
        assert_eq!(
            front.state,
            WindowState::Maximized,
            "{}: {} is listed last",
            p.display(),
            front.name
        );
        folders += 1;
        chance += maximized as f64 / shown.len() as f64;
    }
    eprintln!("{folders} folders, {chance:.0} expected by chance");
}

/// Placement facts of `docs/format/opju.md`, on the files that show them.
#[test]
fn window_placement_on_proving_files() {
    use exodus_opj::{PixelRect, PlacedKind, WindowState};
    let Some(dir) = corpus_dir() else { return };
    let read = |n: &str| exodus_opj::read_placements(&std::fs::read(dir.join(n)).unwrap()).unwrap();
    let pl = read("10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_truncated_and_fit.opju");
    let get = |n: &str| pl.iter().find(|p| p.name == n).unwrap();
    let g2 = get("Graph2");
    assert_eq!(g2.state, WindowState::Maximized);
    assert!(g2.hidden);
    assert_eq!(
        g2.rect,
        PixelRect {
            left: 144,
            top: 144,
            right: 1160,
            bottom: 842
        }
    );
    assert_eq!(get("Graph1").state, WindowState::Minimized);
    let b1 = get("Book1");
    assert_eq!((b1.state, b1.hidden), (WindowState::Normal, false));
    assert_eq!(
        b1.rect,
        PixelRect {
            left: 40,
            top: -528,
            right: 846,
            bottom: 126
        }
    );
    assert_eq!(
        b1.folder,
        ["Gtf2b Pdpr Prpf19-2 Tm data truncated and fit", "Gtf2b"]
    );
    // 2023-07-07 in Julian days, created before modified.
    let (c, m) = (b1.created.unwrap(), b1.modified.unwrap());
    assert!((2_460_132.5..2_460_133.5).contains(&m), "{m}");
    assert!(c <= m);
    // A hidden window the project tree does not list.
    let pl = read("11181663__LocakThickness.opju");
    let t1 = pl.iter().find(|p| p.name == "Table1").unwrap();
    assert!(t1.hidden && t1.folder.is_empty());
    // Notes: their own header layout.
    let pl = read("13959907__NF_GapRadDam_Data.opju");
    let n = pl
        .iter()
        .find(|p| p.kind == PlacedKind::Note && p.name.starts_with("Ir_3s_89MGy"))
        .unwrap();
    assert_eq!(
        n.rect,
        PixelRect {
            left: 168,
            top: 168,
            right: 408,
            bottom: 368
        }
    );
    assert!(n.created.is_some());
    // An .opj through the same function.
    let pl = read("reader-tests/labplot__origin8_test_tree_import.opj");
    assert!(pl.iter().any(|p| p.folder.len() > 1), "{pl:?}");
}

/// Every window tail holds Origin's thumbnail: a PNG 200 px wide, one per window.
#[test]
fn window_thumbnails_come_from_the_walk() {
    let Some(dir) = corpus_dir() else { return };
    let b = std::fs::read(dir.join("13959907__NF_GapRadDam_Data.opju")).unwrap();
    let t = exodus_opj::read_thumbnails(&b).unwrap();
    assert_eq!(t.len(), 97);
    assert!(t.iter().any(|(n, _)| n == "Fig6b_Rh_Rh3d"));
    for (n, png) in &t {
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "{n}");
        assert!(
            png.ends_with(&[0xAE, 0x42, 0x60, 0x82]),
            "{n}: IEND CRC last"
        );
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        assert_eq!(width, 200, "{n}");
    }
    // An .opj stores none.
    let opj = std::fs::read(dir.join("reader-tests/labplot__2graphs.opj")).unwrap();
    assert!(exodus_opj::read_thumbnails(&opj).unwrap().is_empty());
}

fn column<'a>(
    cols: &'a [(String, String, exodus_model::Column)],
    sheet: &str,
    name: &str,
) -> &'a exodus_model::ColumnData {
    &cols
        .iter()
        .find(|(_, s, c)| s == sheet && c.name == name)
        .unwrap_or_else(|| panic!("no column {sheet}!{name}"))
        .2
        .data
}

fn numbers(d: &exodus_model::ColumnData) -> &[f64] {
    match d {
        exodus_model::ColumnData::Numeric(v) => v,
        other => panic!("not numeric: {other:?}"),
    }
}

/// The layouts without items, UTF-8 texts, cell formulas and links, each on the file that
/// proves it (`docs/format/opju.md`, "Columns without items" and "Cell formulas").
#[test]
fn values_and_formulas_as_origin_shows_them() {
    let Some(dir) = corpus_dir() else { return };
    let books = |name: &str, book: &str| {
        let d = open(&dir, name);
        let mut out = Vec::new();
        fn go(f: &Folder, book: &str, out: &mut Vec<(String, String, exodus_model::Column)>) {
            for w in &f.windows {
                if let Window::Workbook(b) = w
                    && b.name == book
                {
                    for s in &b.sheets {
                        for c in &s.columns {
                            out.push((b.name.clone(), s.name.clone(), c.clone()));
                        }
                    }
                }
            }
            for s in &f.folders {
                go(s, book, out);
            }
        }
        go(&d.project.root, book, &mut out);
        (d, out)
    };

    // A text column without items: one `<len> <bytes>` per row.
    let (_, cols) = books("15300633__Carbon_Trends_Paper_Data.opju", "Book1");
    match column(&cols, "Average Values", "A") {
        exodus_model::ColumnData::Text(v) => {
            assert_eq!(v.len(), 32);
            assert_eq!(v[0], "For voltage window of 1.0 V");
            assert_eq!(&v[1..3], ["YP-80F", "AWC 2-700"]);
        }
        other => panic!("{other:?}"),
    }
    // A link to a cell of another sheet: `cell://"Performance Values, 1.0 V"!H[7]`, which is
    // itself `=mean(H1:H6)` over stored numbers.
    let h = numbers(column(&cols, "Performance Values, 1.0 V", "H"));
    let mean = h[..6].iter().sum::<f64>() / 6.0;
    assert!((h[6] - mean).abs() < 1e-12, "{} vs {mean}", h[6]);
    match column(&cols, "Average Values", "D") {
        exodus_model::ColumnData::Mixed(c) => {
            assert_eq!(c[1], exodus_model::Cell::Number(h[6]))
        }
        other => panic!("{other:?}"),
    }

    // Formulas of the same row: `=100*B1/0.0035`, the Figure 8a CV curves.
    let (_, cols) = books("17948755__Data_and_Graphs.opju", "Book1");
    let b = numbers(column(&cols, "TiYP60 Voltage", "B"));
    let c = numbers(column(&cols, "TiYP60 Voltage", "C"));
    assert_eq!(c.len(), 202);
    for (x, y) in b.iter().zip(c) {
        if *x == exodus_model::MISSING {
            assert_eq!(*y, exodus_model::MISSING, "a missing operand gives missing");
        } else {
            assert_eq!(*y, 100.0 * x / 0.0035);
        }
    }

    // `=mean(B2:F2)` and its error column `=stddev(B2:F2)`, the sample deviation.
    let (_, cols) = books("17864264__carrier_Zenodo.opju", "Book87");
    let row: Vec<f64> = ["B", "C", "D", "E", "F"]
        .iter()
        .map(|n| numbers(column(&cols, "cis", n))[1])
        .collect();
    let m = row.iter().sum::<f64>() / 5.0;
    let sd = (row.iter().map(|x| (x - m).powi(2)).sum::<f64>() / 4.0).sqrt();
    assert!((numbers(column(&cols, "cis", "G"))[1] - m).abs() < 1e-15);
    assert!((numbers(column(&cols, "cis", "H"))[1] - sd).abs() < 1e-15);

    // UTF-8 texts: a degree sign, and Korean in a codec 04 string set whose blob has no
    // length (the walk reads its length without the set).
    let (_, cols) = books("24147135__OB_data_for_Li_and_Mg_salts.opju", "Book1");
    assert!(matches!(column(&cols, "Sheet1", "B"),
        exodus_model::ColumnData::Text(v) if v[0] == "500 \u{b0}C"));
    let (_, cols) = books("24455445__Figure_3d_3rd_layer_retention.opju", "Book5");
    assert!(matches!(column(&cols, "Sheet1", "B"),
        exodus_model::ColumnData::Mixed(v) if v[1] == exodus_model::Cell::Text("\u{c624}\u{c804} 1:06:00".into())));

    // A matrix of doubles without items: 190 x 523 values of a normalized field.
    let d = open(&dir, "22643708__AlGaAs_data.opju");
    let mut found = None;
    fn mats(f: &Folder, out: &mut Option<exodus_model::MatrixSheet>) {
        for w in &f.windows {
            if let Window::Matrix(m) = w
                && m.name == "MBook31"
            {
                *out = m.sheets.first().cloned();
            }
        }
        for s in &f.folders {
            mats(s, out);
        }
    }
    mats(&d.project.root, &mut found);
    let s = found.expect("MBook31");
    assert_eq!((s.rows, s.columns, s.values.len()), (190, 523, 190 * 523));
    let max = s.values.iter().copied().fold(f64::MIN, f64::max);
    assert_eq!(max, 1.0);
    assert!(
        !d.warnings
            .iter()
            .any(|w| w.message.contains("matrix values"))
    );

    // A function dataset is named as one, not as a row count mismatch.
    let d = open(&dir, "20767290__Origin_dataset_TbAl2Ge2.opju");
    assert!(
        d.warnings
            .iter()
            .any(|w| w.subject == "F1" && w.message.contains("a function or virtual dataset"))
    );
}

fn all_graphs(f: &Folder, out: &mut Vec<exodus_model::Graph>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            out.push(g.clone());
        }
    }
    for s in &f.folders {
        all_graphs(s, out);
    }
}

/// Every plot of every graph in the corpus names columns that exist and hold numbers: what
/// the layout needs. Before the layouts without items, cell formulas and text x columns, 55
/// plots in 13 files named text columns (`[PdMocompariso]Vergleich 160\u{b0}C_OhneWOx!A` in
/// 19818494). A plot of a matrix names its sheet with an empty column. A column of formulas
/// or links the reader cannot evaluate keeps their text with a warning (`if(...)` in a
/// 22828403 book): it counts, as the text stands for numbers Origin computes.
#[test]
fn every_plot_names_a_column_of_numbers() {
    let Some(dir) = corpus_dir() else { return };
    let mut bad = Vec::new();
    let mut plots = 0;
    for p in opju_files(&dir) {
        let d = exodus_opj::read_project(&std::fs::read(&p).unwrap()).unwrap();
        let mut cols = BTreeMap::new();
        fn go(f: &Folder, out: &mut BTreeMap<(String, String, String), bool>) {
            for w in &f.windows {
                if let Window::Workbook(b) = w {
                    for s in &b.sheets {
                        for c in &s.columns {
                            let numeric = match &c.data {
                                exodus_model::ColumnData::Text(t) => {
                                    t.iter()
                                        .filter(|x| !x.is_empty())
                                        .all(|x| x.starts_with('=') || x.starts_with("cell://"))
                                        && t.iter().any(|x| !x.is_empty())
                                }
                                _ => true,
                            };
                            out.insert((b.name.clone(), s.name.clone(), c.name.clone()), numeric);
                        }
                    }
                }
                if let Window::Matrix(m) = w {
                    for s in &m.sheets {
                        out.insert((m.name.clone(), s.name.clone(), String::new()), true);
                    }
                }
            }
            for s in &f.folders {
                go(s, out);
            }
        }
        go(&d.project.root, &mut cols);
        let mut gs = Vec::new();
        all_graphs(&d.project.root, &mut gs);
        for g in &gs {
            for l in &g.layers {
                for pl in &l.plots {
                    plots += 1;
                    // A function plot draws its formula, not a column (docs/format/opju.md).
                    if pl.function.is_some() {
                        continue;
                    }
                    // A heatmap of worksheet cells names the sheet in y and its columns apart.
                    let y = pl.cells.is_none().then_some(&pl.y);
                    let cells = pl.cells.iter().flat_map(|c| &c.columns);
                    for r in [y, pl.x.as_ref(), pl.x_error.as_ref(), pl.y_error.as_ref()]
                        .into_iter()
                        .flatten()
                        .chain(cells)
                    {
                        let key = (r.book.clone(), r.sheet.clone(), r.column.clone());
                        if cols.get(&key) != Some(&true) {
                            bad.push(format!(
                                "{} {}: [{}]{}!{}",
                                p.file_name().unwrap().to_string_lossy(),
                                g.name,
                                r.book,
                                r.sheet,
                                r.column
                            ));
                        }
                    }
                }
            }
        }
    }
    eprintln!("{plots} plots checked");
    assert!(
        bad.is_empty(),
        "{} plots name no column of numbers: {bad:#?}",
        bad.len()
    );
}

/// Legends number plots per layer by curve record, from 1 (the plots the model leaves out
/// included); `\l(p,i)` is point `i` of plot `p`, not layer and plot: 15300633 Graph8 has one
/// layer of two plots and names `\l(1,3)` .. `\l(2,6)`, rows 3 to 6 of the categories
/// (Graph9 names rows 10 to 13, the 1.2 V block of the same sheet). A legend line naming a
/// plot past the layer's curves is stale (Origin does not draw it: 13879849 Graph4 lists 17
/// entries for its 17 plots and stores an 18th).
#[test]
fn legend_numbers_as_origin_keeps_them() {
    let Some(dir) = corpus_dir() else { return };
    let d = open(&dir, "15300633__Carbon_Trends_Paper_Data.opju");
    let mut gs = Vec::new();
    all_graphs(&d.project.root, &mut gs);
    let g8 = gs.iter().find(|g| g.name == "Graph8").unwrap();
    assert_eq!((g8.layers.len(), g8.layers[0].plots.len()), (1, 2));
    let legend = &g8.layers[0].legend.as_ref().unwrap().text;
    assert!(legend.contains("\\l(2,3)AWC 2-700"), "{legend}");
    assert!(legend.contains("\\l(2,6)AWC 3-800"), "{legend}");

    let d = open(&dir, "13879849__ABDA_8.6.24.opju");
    let mut gs = Vec::new();
    all_graphs(&d.project.root, &mut gs);
    let g4 = gs.iter().find(|g| g.name == "Graph4").unwrap();
    assert_eq!(g4.layers[0].plots.len(), 17);
    let legend = &g4.layers[0].legend.as_ref().unwrap().text;
    assert_eq!(legend.matches("\\l(").count(), 17, "{legend}");
    assert!(d.warnings.iter().any(|w| {
        w.subject == "Graph4"
            && w.severity == exodus_model::Severity::Note
            && w.message
                .starts_with("layer 1: the legend still lists 1 deleted plot (18)")
    }));
}

fn graph(d: &exodus_opj::Decoded, name: &str) -> exodus_model::Graph {
    let mut gs = Vec::new();
    all_graphs(&d.project.root, &mut gs);
    gs.into_iter()
        .find(|g| g.name == name)
        .unwrap_or_else(|| panic!("no graph {name}"))
}

/// The graph rules of 2026-12-06, each on the file that proves it (`docs/format/opju.md`,
/// "Graphs"): user parameter rows in cell formulas, the page long name in texts, categorical
/// axes from a text column, stacked areas, date axes and their date column, and the inside of
/// open symbols.
#[test]
fn graphs_as_origin_draws_them() {
    let Some(dir) = corpus_dir() else { return };
    let col = |d: &exodus_opj::Decoded, book: &str, sheet: &str, name: &str| {
        let mut out = Vec::new();
        all_columns(&d.project.root, &mut out);
        out.into_iter()
            .find(|(b, s, c)| b == book && s == sheet && c.name == name)
            .unwrap_or_else(|| panic!("no column [{book}]{sheet}!{name}"))
            .2
            .data
    };

    // `=\"Calibration\"!col(B)[D2]`-style formulas read the user parameter rows (tag 0x132):
    // Calibration C is numbers, and Graph2AHN's text names the page, "PBI-G Calibration".
    let d = open(&dir, "22828403__Solubility Data.opju");
    let c = col(&d, "Book1BAAHZ", "Calibration", "C");
    assert_eq!(numbers(&c)[0], 0.2885278165);
    let g = graph(&d, "Graph2AHN");
    assert!(
        g.layers[0]
            .texts
            .iter()
            .any(|t| t.text == "PBI-G Calibration"),
        "{:?}",
        g.layers[0].texts
    );

    // Links to cells of other books: ErrorsFIGURE B holds the numbers.
    let d = open(&dir, "20426478__Fig12-16.opju");
    let b = col(&d, "ErrorsFIGURE", "Sheet1", "B");
    assert_eq!(numbers(&b)[0], 3.425470578260131);

    // Tick labels of type 1 name a text column: the x of Slitarea_figure is categorical, and
    // its plots then have no x column.
    let d = open(&dir, "17272468__all_statistics.opju");
    let g = graph(&d, "Slitarea_figure");
    let l = &g.layers[0];
    assert!(matches!(&l.x.categories,
        Some(exodus_model::Categories::Column(r)) if r.book == "Slitarea" && r.column == "A"));
    // An open symbol keeps the colour of its inside at 0x12E: blue circles in Graph21.
    let g = graph(&d, "Graph21");
    let s = &g.layers[0].plots[0].style;
    assert!(s.symbol_hollow);
    assert_eq!(
        s.symbol_fill,
        Some(exodus_model::Rgba(0x1e, 0x3c, 0xff, 255))
    );

    // Plot type 214 is a stacked area.
    let d = open(&dir, "20907345__EDX_nano CuO.opju");
    let g = graph(&d, "Graph4");
    assert!(
        g.layers
            .iter()
            .flat_map(|l| &l.plots)
            .any(|p| p.kind == exodus_model::PlotKind::StackedArea)
    );

    // A date column (segment kind 3) holds Origin's day numbers, and tick label type 3 shows
    // them as dates.
    let d = open(&dir, "24531040__09_doksuri.opju");
    let a = col(&d, "Book1", "Sheet1", "A");
    let a = numbers(&a);
    assert_eq!(a.len(), 4703);
    assert!((a[0] - 2460152.0).abs() < 0.01, "{}", a[0]);
    let g = graph(&d, "Graph1");
    assert_eq!(
        g.layers[0].x.format.notation,
        exodus_model::Notation::DateYearMonthDay
    );
    let d = open(&dir, "23487298__FA_AA_FIRST_SECOND.opju");
    let g = graph(&d, "TRHsummer");
    assert_eq!(
        g.layers[0].x.format.notation,
        exodus_model::Notation::DateMonthDay
    );
}
