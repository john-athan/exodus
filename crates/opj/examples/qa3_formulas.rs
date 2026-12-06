//! QA probe: the cells a file stores as cell formulas or links, with the text stored and the
//! value the reader computes, so a script can edit a source cell and look at its dependents.
use ordinate_model::{Cell, ColumnData, Folder, Window};
use ordinate_opj::{read_project, read_project_stored};

fn text(d: &ColumnData, r: usize) -> String {
    match d {
        ColumnData::Numeric(v) => v.get(r).map_or("-".into(), |x| format!("{x}")),
        ColumnData::Text(v) => v.get(r).cloned().unwrap_or_default(),
        ColumnData::Mixed(v) => match v.get(r) {
            Some(Cell::Number(x)) => format!("{x}"),
            Some(Cell::Text(t)) => t.clone(),
            Some(Cell::Empty) => "(empty)".into(),
            None => "-".into(),
        },
    }
}

fn computed(d: &ColumnData) -> Vec<usize> {
    let is = |s: &str| s.starts_with('=') || s.starts_with("cell://");
    match d {
        ColumnData::Numeric(_) => Vec::new(),
        ColumnData::Text(v) => (0..v.len()).filter(|&r| is(&v[r])).collect(),
        ColumnData::Mixed(v) => (0..v.len())
            .filter(|&r| matches!(&v[r], Cell::Text(t) if is(t)))
            .collect(),
    }
}

fn walk(stored: &Folder, shown: &Folder, limit: usize) {
    for w in stored.all_windows() {
        let Window::Workbook(b) = w else { continue };
        let Some(Window::Workbook(sb)) = shown.window(b.id) else {
            continue;
        };
        for (si, s) in b.sheets.iter().enumerate() {
            for (ci, c) in s.columns.iter().enumerate() {
                let rows = computed(&c.data);
                if rows.is_empty() {
                    continue;
                }
                println!(
                    "{}#{} sheet {si} {} col {ci} {}: {} computed cells",
                    b.name,
                    b.id.0,
                    s.name,
                    c.name,
                    rows.len()
                );
                for &r in rows.iter().take(limit) {
                    let v = sb
                        .sheets
                        .get(si)
                        .and_then(|x| x.columns.get(ci))
                        .map_or("?".into(), |x| text(&x.data, r));
                    println!("  row {r}: {:?} -> {v}", text(&c.data, r));
                }
            }
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(p) = args.next() else {
        eprintln!("usage: qa3_formulas FILE [ROWS]");
        return;
    };
    let limit: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);
    let bytes = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{p}: {e}");
            return;
        }
    };
    match (read_project_stored(&bytes), read_project(&bytes)) {
        (Ok(s), Ok(d)) => {
            for w in &d.warnings {
                println!("warning: {}", w.message);
            }
            walk(&s.project.root, &d.project.root, limit);
        }
        (Err(e), _) | (_, Err(e)) => eprintln!("{p}: {e}"),
    }
}
