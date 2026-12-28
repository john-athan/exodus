use super::*;
use crate::edit::{Field, with_field};
use crate::rows::Kind;
use crate::saveview::{Button, SaveSheet};
use crate::sheetedit::{self, Value};
use exodus_model::PlotKind;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn corpus_file(name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("EXODUS_CORPUS")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads/opju-corpus"))
        })?;
    Some(dir.join(name)).filter(|p| p.exists())
}

/// A writable copy in a folder of its own, and the journal folder beside it.
fn scratch(tag: &str, file: &Path) -> (PathBuf, PathBuf) {
    let d = std::env::temp_dir().join(format!("exodus-recovery-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let to = d.join(file.file_name().unwrap());
    std::fs::copy(file, &to).unwrap();
    (to, d.join("journals"))
}

fn open(file: &Path, journals: &Path) -> Viewer {
    let mut v = Viewer::open_with_layout(&file.to_string_lossy()).unwrap();
    v.motion.off = true;
    v.attach_recovery(journals.to_path_buf());
    v
}

/// The project as text: equal text is an equal project, a NaN included.
fn shot(v: &Viewer) -> String {
    format!("{:?}", v.project.root)
}

fn books(v: &Viewer) -> Vec<(usize, usize)> {
    (0..v.rows.len())
        .filter_map(|r| match v.window(r) {
            Some(Window::Workbook(b)) => Some((0..b.sheets.len()).map(move |s| (r, s))),
            _ => None,
        })
        .flatten()
        .filter(|&(r, s)| !v.worksheet(r, s).unwrap().columns.is_empty())
        .collect()
}

fn plots(v: &Viewer) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for r in (0..v.rows.len()).filter(|&r| v.rows[r].kind == Kind::Graph) {
        let Some(Window::Graph(g)) = v.window(r) else {
            continue;
        };
        for (li, l) in g.layers.iter().enumerate() {
            out.extend((0..l.plots.len()).map(|p| (r, li, p)));
        }
    }
    out
}

/// One edit of a kind chosen by `rng`, through the calls the window makes.
fn edit(v: &mut Viewer, rng: &mut Rng) {
    let sheets = books(v);
    let graphs = plots(v);
    let (book, sheet) = sheets[rng.below(sheets.len())];
    let ws = v.worksheet(book, sheet).unwrap().clone();
    let col = rng.below(ws.columns.len());
    let rows = sheetedit::rows(&ws);
    let number = rng.below(1000) as f64 / 8.0;
    match rng.below(14) {
        0 | 1 => {
            let values = vec![
                Value::Number(number),
                Value::Missing,
                Value::Number(-number),
            ];
            if let Ok(ops) = sheetedit::set_cells(&ws, col, rng.below(rows + 3), &values, true) {
                v.run_sheet(book, sheet, ops, "Edit cells");
            }
        }
        2 => {
            let ops = sheetedit::insert_rows(&ws, rng.below(rows + 1), 1 + rng.below(3));
            v.run_sheet(book, sheet, ops, "Insert rows");
        }
        3 if rows > 1 => {
            let at = rng.below(rows - 1);
            v.run_sheet(
                book,
                sheet,
                sheetedit::delete_rows(&ws, at..at + 1),
                "Delete row",
            );
        }
        4 => {
            let ops = sheetedit::insert_columns(col + 1, 1, &v.taken_names(book, sheet));
            v.run_sheet(book, sheet, ops, "Insert column");
        }
        5 if ws.columns.len() > 2 => {
            let ops = sheetedit::delete_columns(&ws, col..col + 1);
            v.run_sheet(book, sheet, ops, "Delete column");
        }
        6 => {
            let mut meta = sheetedit::meta(&ws.columns[col]);
            meta.long_name = format!("name \"{number}\"\nsecond line");
            v.run_sheet(book, sheet, sheetedit::set_meta(&ws, col, meta), "Label");
        }
        7 if !graphs.is_empty() => {
            let (graph, layer, _) = graphs[rng.below(graphs.len())];
            let id = AxisId {
                graph,
                layer,
                kind: if rng.below(2) == 0 {
                    AxisKind::X
                } else {
                    AxisKind::Y
                },
            };
            let axis = v.axis_of(id).unwrap().clone();
            if let Ok(after) = with_field(&axis, Field::Title, &format!("axis {number}")) {
                v.run_axis(id, after, "title", crate::layout::Slot::Field(Field::Title));
            }
        }
        8 if !graphs.is_empty() => {
            let (row, layer, plot) = graphs[rng.below(graphs.len())];
            let Some(Window::Graph(g)) = v.window(row) else {
                return;
            };
            let before = g.layers[layer].plots[plot].style.clone();
            let mut after = before.clone();
            after.line_width = 0.5 + rng.below(8) as f64;
            let edits = vec![PlotEdit::Style {
                plot,
                before: Box::new(before),
                after: Box::new(after),
            }];
            v.style_commit(row, layer, edits, "Line width", None);
        }
        9 if !graphs.is_empty() => {
            let (row, layer, plot) = graphs[rng.below(graphs.len())];
            let Some(Window::Graph(g)) = v.window(row) else {
                return;
            };
            let was = Box::new(g.layers[layer].plots[plot].clone());
            v.style_commit(row, layer, vec![PlotEdit::Hide { plot, was }], "Hide", None);
        }
        10 if !graphs.is_empty() => {
            let (row, layer, _) = graphs[rng.below(graphs.len())];
            let Some(Window::Graph(g)) = v.window(row) else {
                return;
            };
            let before = crate::objects::Objects::of(&g.layers[layer]);
            let mut after = before.clone();
            after.texts.push(exodus_model::TextLabel {
                text: format!("note {number}"),
                x: 0.5,
                y: 0.25,
                size: 12.0,
                ..after.texts.first().cloned().unwrap_or_else(label)
            });
            v.objects_commit(row, layer, before, after, "Add text");
        }
        11 => {
            let n = ws.columns.len();
            v.select_cells(
                book,
                sheet,
                crate::gridsel::GridSel::columns(col, (col + 1).min(n - 1)),
            );
            v.plot_as(PlotKind::Scatter);
            v.newgraph.strip = None;
        }
        12 if !graphs.is_empty() => {
            let (row, layer, plot) = graphs[rng.below(graphs.len())];
            let Some((graph_id, graph)) = v.graph_name_of(row) else {
                return;
            };
            let target = Target {
                graph,
                graph_id,
                layer,
                plot,
            };
            let spec = Spec::new(ModelKind::Linear, Weights::None, None);
            v.run_fit(target, spec, "Linear fit".into());
        }
        _ => {
            let redo = rng.below(3) == 0;
            v.undo(redo);
        }
    }
}

fn label() -> exodus_model::TextLabel {
    exodus_model::TextLabel {
        text: String::new(),
        x: 0.0,
        y: 0.0,
        size: 12.0,
        rotation: 0.0,
        color: exodus_model::Rgba(0, 0, 0, 255),
        font: None,
        frame: None,
        sample_length: 0.0,
        sample_width: 0.0,
    }
}

fn restore(v: &mut Viewer) {
    assert!(
        matches!(v.save.sheet, Some(SaveSheet::Recovery(Ask::Restore { .. }))),
        "{:?} {:?}",
        v.save.sheet,
        v.status_note
    );
    v.press_button(Button::Restore);
    assert_eq!(v.save.sheet, None, "{:?}", v.status_note);
}

/// The project after each number of undos, from none to all (redone again afterwards; none
/// of it journalled, as the journal is not flushed here).
fn unwound(v: &mut Viewer) -> Vec<String> {
    let n = v.history.done().count();
    let mut out = vec![shot(v)];
    for _ in 0..n {
        v.undo(false);
        out.push(shot(v));
    }
    for _ in 0..n {
        v.undo(true);
    }
    out
}

const FILES: [&str; 4] = [
    "10715905__Fig2b.opju",
    "20181598__I-V.opju",
    "5004700__3._Figure_4BC.opj",
    "17948755__Material_characterization.opju",
];

#[test]
fn random_edits_replay_to_the_same_project() {
    for (k, name) in FILES.iter().enumerate() {
        let Some(source) = corpus_file(name) else {
            eprintln!("corpus absent: skipping {name}");
            continue;
        };
        for seed in 1..=4u64 {
            let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (seed * 977 + k as u64));
            let (file, journals) = scratch(&format!("random-{k}-{seed}"), &source);
            let mut v = open(&file, &journals);
            for _ in 0..60 {
                edit(&mut v, &mut rng);
                v.recovery_flush();
            }
            let states = unwound(&mut v);
            // Whether closing would lose anything: if not, nothing needs to be offered.
            let lost = v.needs_asking();
            drop(v);
            let mut v = open(&file, &journals);
            if v.save.sheet.is_none() {
                assert!(!lost, "{name} seed {seed}: nothing offered");
                continue;
            }
            restore(&mut v);
            assert!(
                shot(&v) == states[0],
                "{name} seed {seed}: not the same project"
            );
            // Undo works across the restore, back to the last state that was safe on disk.
            for (k, state) in unwound(&mut v).iter().enumerate() {
                assert!(*state == states[k], "{name} seed {seed}: undo {k} differs");
            }
            std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        }
    }
}

/// Window ids are given anew by each reading of a file.
fn without_ids(s: &str) -> String {
    let mut parts = s.split("WindowId(");
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts {
        out.push_str("WindowId(");
        out.push_str(p.trim_start_matches(|c: char| c.is_ascii_digit()));
    }
    out
}

/// Saves in the middle: the journal then starts from the saved file, and steps from before
/// the save that are undone after it are kept too. A restore never gets another project: it
/// restores everything, or says which step it cannot.
#[test]
fn edits_around_a_save_replay_to_the_same_cells() {
    let (mut restored, mut saved) = (0, 0);
    for (k, name) in FILES.iter().enumerate() {
        let Some(source) = corpus_file(name) else {
            continue;
        };
        for seed in 1..=4u64 {
            let mut rng = Rng(0x2545_f491_4f6c_dd1d ^ (seed * 131 + k as u64));
            let (file, journals) = scratch(&format!("save-{k}-{seed}"), &source);
            let mut v = open(&file, &journals);
            for _ in 0..3 {
                // Cells, rows and labels of the file's own sheets: what Save writes.
                for _ in 0..6 {
                    let (book, sheet) = books(&v)[0];
                    let ws = v.worksheet(book, sheet).unwrap().clone();
                    let col = rng.below(ws.columns.len());
                    let row = rng.below(sheetedit::rows(&ws).max(1));
                    let values = [Value::Number(rng.below(1000) as f64)];
                    if let Ok(ops) = sheetedit::set_cells(&ws, col, row, &values, true) {
                        v.run_sheet(book, sheet, ops, "Edit cells");
                    }
                    if rng.below(4) == 0 {
                        v.undo(false);
                    }
                    v.recovery_flush();
                }
                v.save_document(false);
                if v.save.sheet.is_some() {
                    v.press_button(Button::Ok);
                } else {
                    saved += 1;
                }
                v.recovery_flush();
                for _ in 0..rng.below(5) {
                    v.undo(false);
                    v.recovery_flush();
                }
            }
            let now = without_ids(&shot(&v));
            drop(v);
            let mut v = open(&file, &journals);
            if v.save.sheet.is_some() {
                v.press_button(Button::Restore);
                assert_eq!(v.save.sheet, None, "{name} seed {seed}");
                restored += 1;
            }
            assert!(
                without_ids(&shot(&v)) == now,
                "{name} seed {seed}: not the same project"
            );
            std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        }
    }
    if corpus_file(FILES[0]).is_some() {
        assert!(restored > 0 && saved > 0, "{restored} {saved}");
    }
}

fn type_cell(v: &mut Viewer, x: f64) {
    let (book, sheet) = books(v)[0];
    let ws = v.worksheet(book, sheet).unwrap().clone();
    let ops = sheetedit::set_cells(&ws, 0, 0, &[Value::Number(x)], true).unwrap();
    assert!(v.run_sheet(book, sheet, ops, "Edit cell"));
    v.recovery_flush();
}

fn journal_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    out.sort();
    out
}

#[test]
fn a_half_written_record_is_dropped_and_the_rest_kept() {
    let Some(source) = corpus_file(FILES[0]) else {
        return;
    };
    let (file, journals) = scratch("tail", &source);
    let mut v = open(&file, &journals);
    type_cell(&mut v, 1.5);
    let after_one = shot(&v);
    type_cell(&mut v, 2.5);
    drop(v);
    let path = journal_files(&journals).remove(0);
    let full = std::fs::read(&path).unwrap();
    for cut in [1, 9, 40] {
        std::fs::write(&path, &full[..full.len() - cut]).unwrap();
        let mut v = open(&file, &journals);
        restore(&mut v);
        assert!(shot(&v) == after_one, "cut {cut}");
        // The damaged end is cut off, so what is typed next is read again.
        type_cell(&mut v, 3.5);
        let now = shot(&v);
        drop(v);
        let mut v = open(&file, &journals);
        restore(&mut v);
        assert!(shot(&v) == now, "cut {cut}");
    }
    // Flipped bits fail the checksum.
    let mut bad = full.clone();
    let at = bad.len() - 3;
    bad[at] ^= 0x10;
    std::fs::write(&path, &bad).unwrap();
    let mut v = open(&file, &journals);
    restore(&mut v);
    assert!(shot(&v) == after_one);
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn two_windows_of_one_file_have_journals_of_their_own() {
    let Some(source) = corpus_file(FILES[0]) else {
        return;
    };
    let (file, journals) = scratch("two", &source);
    let mut a = open(&file, &journals);
    let mut b = open(&file, &journals);
    type_cell(&mut a, 1.0);
    type_cell(&mut b, 2.0);
    type_cell(&mut b, 3.0);
    assert_eq!(journal_files(&journals).len(), 2);
    // A third window sees both held and asks about neither.
    assert_eq!(open(&file, &journals).save.sheet, None);
    drop((a, b));
    let mut c = open(&file, &journals);
    restore(&mut c);
    // The other one is offered to the next window.
    let mut d = open(&file, &journals);
    restore(&mut d);
    assert!(shot(&c) != shot(&d));
    // Closing without saving, by choice, leaves nothing.
    for v in [&mut c, &mut d] {
        assert!(!v.request_close());
        v.press_button(Button::DontSave);
    }
    assert!(journal_files(&journals).is_empty());
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn a_change_that_cannot_be_kept_is_named_and_the_journal_is_not_thrown_away() {
    let Some(source) = corpus_file(FILES[0]) else {
        return;
    };
    let (file, journals) = scratch("lost", &source);
    let mut v = open(&file, &journals);
    type_cell(&mut v, 1.5);
    let after_one = shot(&v);
    let record = Enc::record(LOST, "Something new").0;
    v.history.noted.push(Noted::Extra(record));
    v.recovery_flush();
    type_cell(&mut v, 2.5);
    drop(v);
    let mut v = open(&file, &journals);
    v.press_button(Button::Restore);
    let Some(SaveSheet::Recovery(Ask::Report { lines })) = &v.save.sheet else {
        panic!("no report: {:?}", v.save.sheet);
    };
    assert!(lines[0].contains("Something new"), "{lines:?}");
    assert!(shot(&v) == after_one);
    assert!(
        journal_files(&journals)
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "incomplete"))
    );
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

/// `cargo test --release -p exodus-app measured_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn measured_cost_per_edit_and_for_a_large_paste() {
    use std::time::Instant;
    let Some(source) = corpus_file(FILES[0]) else {
        return;
    };
    let (file, journals) = scratch("cost", &source);
    let mut v = open(&file, &journals);
    type_cell(&mut v, 0.5);
    let mut spent = Vec::new();
    for i in 0..1000 {
        let (book, sheet) = books(&v)[0];
        let ws = v.worksheet(book, sheet).unwrap();
        let ops =
            sheetedit::set_cells(ws, 0, 0, &[Value::Number(f64::from(i) + 0.25)], true).unwrap();
        v.run_sheet(book, sheet, ops, "Edit cell");
        let t = Instant::now();
        v.recovery_flush();
        spent.push(t.elapsed().as_secs_f64() * 1e6);
    }
    spent.sort_by(f64::total_cmp);
    println!(
        "one cell: median {:.1} us, 99th {:.1} us",
        spent[500], spent[990]
    );
    let (book, sheet) = books(&v)[0];
    let ws = v.worksheet(book, sheet).unwrap();
    let values: Vec<Value> = (0..1_000_000)
        .map(|i| Value::Number(f64::from(i)))
        .collect();
    let ops = sheetedit::set_cells(ws, 0, 0, &values, true).unwrap();
    let t = Instant::now();
    v.run_sheet(book, sheet, ops, "Paste");
    let run = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    v.recovery_flush();
    let flush = t.elapsed().as_secs_f64() * 1e3;
    let size = std::fs::metadata(&journal_files(&journals)[0])
        .unwrap()
        .len();
    println!(
        "paste of 1e6 cells: the edit {run:.1} ms, its journal {flush:.1} ms, journal {size} bytes"
    );
    drop(v);
    let t = Instant::now();
    let mut v = open(&file, &journals);
    let opened = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    restore(&mut v);
    println!(
        "open with that journal {opened:.0} ms, restore {:.0} ms",
        t.elapsed().as_secs_f64() * 1e3
    );
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

/// Save compares only the texts marked as changed; a restored text must be written too.
#[test]
fn a_restored_text_is_saved() {
    let Some(source) = corpus_file(FILES[3]) else {
        return;
    };
    let (file, journals) = scratch("text", &source);
    let mut v = open(&file, &journals);
    let (row, layer, _) = plots(&v)[0];
    let Some(Window::Graph(g)) = v.window(row) else {
        panic!("a graph");
    };
    let before = crate::objects::Objects::of(&g.layers[layer]);
    let mut after = before.clone();
    after.texts.push(exodus_model::TextLabel {
        text: "Restored".into(),
        x: 0.5,
        y: 0.25,
        ..label()
    });
    assert!(v.objects_commit(row, layer, before, after, "Add text"));
    v.recovery_flush();
    drop(v);
    // A new process has nothing marked.
    let saved = std::thread::spawn(move || {
        let mut v = open(&file, &journals);
        restore(&mut v);
        v.save_document(false);
        assert_eq!(v.save.sheet, None);
        drop(v);
        let v = Viewer::open_with_layout(&file.to_string_lossy()).unwrap();
        let found = shot(&v).contains("\"Restored\"");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        found
    });
    assert!(saved.join().unwrap());
}

/// Steps behind a damaged first record cannot be read, but they are not deleted either.
#[test]
fn an_unreadable_journal_is_kept_aside() {
    let Some(corpus) = corpus_file("10715905__Fig2b.opju") else {
        eprintln!("corpus absent: skipping");
        return;
    };
    let (file, journals) = scratch("aside", &corpus);
    let mut v = open(&file, &journals);
    type_cell(&mut v, 1.5);
    type_cell(&mut v, 2.5);
    drop(v);
    let path = journal_files(&journals).remove(0);
    let mut bad = std::fs::read(&path).unwrap();
    let first_step = records(&bad)[0].1 + 20;
    bad[first_step] ^= 1;
    std::fs::write(&path, &bad).unwrap();
    let v = open(&file, &journals);
    assert!(v.save.sheet.is_none());
    assert_eq!(
        std::fs::read(path.with_extension("unreadable")).unwrap(),
        bad
    );
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

/// A journal that could not be written any more is cleared by the next save, and edits after
/// it are kept again: the next open must not speak of changes that were saved.
#[test]
fn a_save_after_a_failed_journal_starts_a_new_one() {
    let Some(corpus) = corpus_file("10715905__Fig2b.opju") else {
        eprintln!("corpus absent: skipping");
        return;
    };
    let (file, journals) = scratch("failed", &corpus);
    let mut v = open(&file, &journals);
    type_cell(&mut v, 1.5);
    let path = journal_files(&journals).remove(0);
    // Read only from here on, as a full disk would refuse it.
    let j = v.recovery.as_mut().unwrap().journal.as_mut().unwrap();
    j.file = File::open(&path).unwrap();
    type_cell(&mut v, 2.5);
    assert!(v.recovery.as_ref().unwrap().off);
    v.history.mark_saved_at(crate::edit::Saved::Start);
    v.recovery_flush();
    assert!(!v.recovery.as_ref().unwrap().off);
    type_cell(&mut v, 3.5);
    assert!(!v.recovery.as_ref().unwrap().off);
    drop(v);
    assert_eq!(journal_files(&journals).len(), 1);
    let v = open(&file, &journals);
    assert!(matches!(
        v.save.sheet,
        Some(SaveSheet::Recovery(crate::recovery::Ask::Restore { .. }))
    ));
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

// -- fits -----------------------------------------------------------------------------------

use crate::fitmodel::ModelKind;
use crate::fitting::{self, Spec, Target, Weights};
use crate::fitview::UiTarget;

fn on_plot(v: &Viewer, (row, layer, plot): (usize, usize, usize)) -> UiTarget {
    let Some(Window::Graph(g)) = v.window(row) else {
        panic!("not a graph")
    };
    UiTarget {
        graph_row: row,
        target: Target {
            graph: g.name.clone(),
            graph_id: g.id,
            layer,
            plot,
        },
        rows: None,
    }
}

/// The first plot a straight line can be fitted to, on a graph of the file.
fn fittable(v: &Viewer) -> Option<(usize, usize, usize)> {
    plots(v).into_iter().find(|&p| {
        let t = on_plot(v, p);
        let Some(plot) = v.target_plot(&t) else {
            return false;
        };
        let spec = Spec::new(ModelKind::Linear, Weights::None, None);
        fitting::spec_points(&v.project, plot, &spec).is_ok_and(|p| p.x.len() > 4)
    })
}

/// Fits using every setting: range, bounds, a locked value, weights, bands, a change of model,
/// every plot of the layer, a global fit with a shared slope, an undo and a redo.
fn fit_steps(v: &mut Viewer, at: (usize, usize, usize)) {
    let t = on_plot(v, at);
    let plot = v.target_plot(&t).unwrap().clone();
    let pts = fitting::spec_points(
        &v.project,
        &plot,
        &Spec::new(ModelKind::Linear, Weights::None, None),
    )
    .unwrap();
    let lo = pts.x.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = pts.x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut spec = Spec::new(ModelKind::Linear, Weights::None, None);
    spec.x_range = (Some(lo), Some(hi));
    spec.bands = (true, true);
    spec.locked = vec![true, false];
    spec.starts = Some(vec![0.125, 1.0]);
    spec.bounds = vec![(None, None), (Some(-1e12), Some(1e12))];
    v.run_fit(t.target.clone(), spec, "Fit line".into());
    let quad = Spec::new(ModelKind::Poly(2), Weights::None, None);
    v.run_fit(t.target.clone(), quad, "Fit polynomial".into());
    if v.layer_targets(&t).len() > 1 {
        v.fit_all(&t);
        let targets = v.layer_targets(&t);
        let line = Spec::new(ModelKind::Linear, Weights::None, None);
        let specs = vec![line; targets.len()];
        if let Ok(swap) = fitting::apply_global(
            &mut v.project,
            &mut v.fits,
            &targets,
            specs,
            vec![false, true],
        ) {
            v.record_fit(swap, "Global fit".into());
        }
    }
    v.undo(false);
    v.undo(true);
}

fn save(v: &mut Viewer) -> bool {
    v.save_document(false);
    let ok = v.save.sheet.is_none() && !v.edited();
    v.save.sheet = None;
    ok
}

/// A session with fits, saved; the same one killed before the save, restored and saved.
/// `twice`: saved once, the last fit step taken back, then saved (or killed) again.
fn same_after_a_crash(name: &str, twice: bool) -> bool {
    let Some(file) = corpus_file(name) else {
        return false;
    };
    // Both sessions write the same creation times, so the files can be compared as they are
    // (`.opju` packs a window's header, so another time can change its size).
    exodus_model::host::set_wall_clock(|| 1_800_000_000.0);
    let tag = if twice { "fit-undo" } else { "fit" };
    let session = |v: &mut Viewer| {
        let at = fittable(v).expect("a plot to fit");
        fit_steps(v, at);
    };
    let (path, journals) = scratch(&format!("{tag}-whole-{name}"), &file);
    let mut v = open(&path, &journals);
    session(&mut v);
    v.recovery_flush();
    if !save(&mut v) {
        return false;
    }
    if twice {
        assert!(!v.needs_asking(), "{name}: nothing to ask after the save");
        v.undo(false);
        assert!(
            v.edited() && v.needs_asking(),
            "{name}: an undone fit is a change"
        );
        v.recovery_flush();
        assert!(save(&mut v), "{name}: {:?}", v.flash);
    }
    let whole = std::fs::read(&path).unwrap();

    let (path, journals) = scratch(&format!("{tag}-killed-{name}"), &file);
    let mut v = open(&path, &journals);
    session(&mut v);
    v.recovery_flush();
    if twice {
        assert!(save(&mut v));
        v.recovery_flush();
        v.undo(false);
        v.recovery_flush();
    }
    drop(v);
    let mut v = open(&path, &journals);
    restore(&mut v);
    assert!(v.edited(), "{name}");
    assert!(save(&mut v), "{name}: {:?}", v.flash);
    let again = std::fs::read(&path).unwrap();
    let differs = whole.iter().zip(&again).position(|(a, b)| a != b);
    assert_eq!((whole.len(), differs), (again.len(), None), "{name}");
    true
}

#[test]
fn fits_survive_a_crash_to_the_same_file() {
    let have = FILES.iter().filter(|n| corpus_file(n).is_some()).count();
    let saved = FILES
        .iter()
        .filter(|n| same_after_a_crash(n, false))
        .count();
    assert!(have == 0 || saved > 0, "no file took the fits");
    eprintln!("fits, crash: {saved} of {have} files compared");
}

#[test]
fn an_undone_fit_survives_a_crash() {
    let have = FILES.iter().filter(|n| corpus_file(n).is_some()).count();
    let saved = FILES.iter().filter(|n| same_after_a_crash(n, true)).count();
    assert!(have == 0 || saved > 0, "no file took the fits");
    eprintln!("fits, undo after save: {saved} of {have} files compared");
}

type Do = fn(&mut Viewer, &Path) -> bool;

fn structural(v: &mut Viewer, op: TreeEdit) -> bool {
    let ok = v.restructure(op, "Step");
    v.recovery_flush();
    ok
}

fn find(v: &Viewer, want: fn(&Window) -> bool) -> Option<WindowId> {
    let all = v.project.root.all_windows();
    all.into_iter().find(|w| want(w)).map(Window::id)
}

fn book_id(v: &Viewer) -> Option<WindowId> {
    find(v, |w| matches!(w, Window::Workbook(_)))
}

fn graph_id(v: &Viewer) -> Option<WindowId> {
    find(v, |w| matches!(w, Window::Graph(_)))
}

fn several_sheets(v: &Viewer) -> Option<WindowId> {
    find(
        v,
        |w| matches!(w, Window::Workbook(b) if b.sheets.len() > 1),
    )
}

/// Makes a folder and gives its path.
fn folder(v: &mut Viewer, name: &str) -> Option<Vec<usize>> {
    let parent = Vec::new();
    structural(
        v,
        TreeEdit::NewFolder {
            parent,
            name: name.into(),
        },
    )
    .then(|| {
        let at = v.project.root.folders.iter().position(|f| f.name == name);
        vec![at.expect("made")]
    })
}

fn note(v: &mut Viewer) -> Option<WindowId> {
    let op = TreeEdit::NewNote {
        folder: Vec::new(),
        name: "Zznote".into(),
        text: "a".into(),
    };
    let ok = structural(v, op);
    ok.then(|| {
        find(
            v,
            |w| matches!(w, Window::Note(n) if n.name.starts_with("Zz")),
        )
    })
    .flatten()
}

fn imported(v: &mut Viewer, dir: &Path, append: bool) -> bool {
    let csv = dir.join("zz.csv");
    std::fs::write(&csv, "u,v\n1,2\n3,4\n").unwrap();
    let Some((row, _)) = books(v).first().copied() else {
        return false;
    };
    v.open_from_project(row, false);
    let before = shot(v);
    v.open_import(vec![csv]);
    if append {
        v.import.dest = Some(crate::importview::Dest::Append);
    }
    v.run_import();
    v.recovery_flush();
    shot(v) != before
}

fn delete_with_graphs(v: &mut Viewer, book: WindowId) -> bool {
    let graphs: Vec<WindowId> = v
        .project
        .root
        .all_windows()
        .into_iter()
        .filter(|w| {
            let Window::Graph(g) = w else { return false };
            let mut hit = false;
            (*g).clone().refs_mut(&mut |r| hit |= r.book_id == book);
            hit
        })
        .map(Window::id)
        .collect();
    !graphs.is_empty()
        && structural(
            v,
            TreeEdit::DeleteWithGraphs {
                graphs,
                target: Box::new(TreeEdit::DeleteWindow { id: book }),
            },
        )
}

/// Every structural step, by name.
const STEPS: &[(&str, Do)] = &[
    ("new book", |v, _| {
        structural(v, TreeEdit::NewBook { folder: Vec::new() })
    }),
    ("new folder", |v, _| folder(v, "Zzfolder").is_some()),
    ("new note", |v, _| note(v).is_some()),
    ("note text", |v, _| {
        note(v).is_some_and(|id| {
            structural(
                v,
                TreeEdit::NoteText {
                    id,
                    text: "b".into(),
                },
            )
        })
    }),
    ("delete window", |v, _| {
        graph_id(v).is_some_and(|id| structural(v, TreeEdit::DeleteWindow { id }))
    }),
    ("delete with graphs", |v, _| {
        let ids: Vec<WindowId> = v
            .project
            .root
            .all_windows()
            .iter()
            .map(|w| w.id())
            .collect();
        ids.into_iter().any(|book| delete_with_graphs(v, book))
    }),
    ("delete sheet", |v, _| {
        several_sheets(v)
            .is_some_and(|book| structural(v, TreeEdit::DeleteSheet { book, sheet: 1 }))
    }),
    ("delete folder", |v, _| {
        folder(v, "Zzfolder").is_some_and(|path| structural(v, TreeEdit::DeleteFolder { path }))
    }),
    ("duplicate book", |v, _| {
        book_id(v).is_some_and(|id| structural(v, TreeEdit::DuplicateBook { id }))
    }),
    ("duplicate sheet", |v, _| {
        book_id(v).is_some_and(|book| structural(v, TreeEdit::DuplicateSheet { book, sheet: 0 }))
    }),
    ("duplicate graph", |v, _| {
        graph_id(v).is_some_and(|id| structural(v, TreeEdit::DuplicateGraph { id }))
    }),
    ("insert sheet", |v, _| {
        let Some(row) = books(v).first().map(|b| b.0) else {
            return false;
        };
        let before = v.history.revision();
        v.tree_command(crate::treeedit::TreeCmd::InsertSheet(row));
        v.tree_wait();
        v.recovery_flush();
        v.history.revision() != before
    }),
    ("long name", |v, _| {
        book_id(v).is_some_and(|id| {
            structural(
                v,
                TreeEdit::LongName {
                    id,
                    long: "Zz long".into(),
                },
            )
        })
    }),
    ("short name", |v, _| {
        let ids: Vec<WindowId> = v
            .project
            .root
            .all_windows()
            .iter()
            .map(|w| w.id())
            .collect();
        ids.into_iter().any(|id| {
            let name = "Zzshort".into();
            structural(v, TreeEdit::ShortName { id, name })
        })
    }),
    ("sheet name", |v, _| {
        let ids: Vec<WindowId> = v
            .project
            .root
            .all_windows()
            .iter()
            .map(|w| w.id())
            .collect();
        ids.into_iter().any(|book| {
            let name = "Zzsheet".into();
            structural(
                v,
                TreeEdit::SheetName {
                    book,
                    sheet: 0,
                    name,
                },
            )
        })
    }),
    ("folder name", |v, _| {
        folder(v, "Zzfolder").is_some_and(|path| {
            let name = "Zzother".into();
            structural(v, TreeEdit::FolderName { path, name })
        })
    }),
    ("column name", |v, _| {
        let columns: Vec<(WindowId, String)> = v
            .project
            .root
            .all_windows()
            .into_iter()
            .filter_map(|w| match w {
                Window::Workbook(b) => Some(b),
                _ => None,
            })
            .flat_map(|b| b.sheets[0].columns.iter().map(|c| (b.id, c.name.clone())))
            .collect();
        columns.into_iter().any(|(book, column)| {
            let op = TreeEdit::ColumnName {
                book,
                sheet: 0,
                column,
                name: "Zzcol".into(),
            };
            structural(v, op)
        })
    }),
    ("move window", |v, _| {
        let Some(id) = book_id(v) else { return false };
        folder(v, "Zzfolder").is_some_and(|to| structural(v, TreeEdit::MoveWindow { id, to }))
    }),
    ("move folder", |v, _| {
        let (Some(_), Some(to)) = (folder(v, "Zzfolder"), folder(v, "Zzinto")) else {
            return false;
        };
        let at = v
            .project
            .root
            .folders
            .iter()
            .position(|f| f.name == "Zzfolder");
        let path = vec![at.expect("made")];
        structural(v, TreeEdit::MoveFolder { path, to })
    }),
    ("column width", |v, _| {
        let Some((row, sheet)) = books(v).first().copied() else {
            return false;
        };
        let before = v.history.revision();
        v.fit_column(row, sheet, 0);
        v.recovery_flush();
        v.history.revision() != before
    }),
    ("new matrix", |v, _| {
        let Some(row) = books(v).first().map(|b| b.0) else {
            return false;
        };
        v.open_from_project(row, false);
        let image = exodus_image::Image {
            width: 2,
            height: 2,
            data: vec![1.0, 2.0, 3.0, 4.0],
            x: (1.0, 2.0),
            y: (1.0, 2.0),
        };
        let added = v.add_matrix(vec![("MSheet1".into(), image)], "Zz");
        v.recovery_flush();
        added.is_some()
    }),
    ("import a book", |v, d| imported(v, d, false)),
    ("import columns", |v, d| imported(v, d, true)),
];

#[derive(Clone, Copy, Debug)]
enum Then {
    UndoRedo,
    UndoRedoUndo,
    SaveUndoRedo,
    SaveUndo,
    TwoUndoneOneRedone,
    SaveUndoType,
}

/// The step, then what is done to it; every action journalled as the window does.
fn act(v: &mut Viewer, step: Do, dir: &Path, then: Then) -> bool {
    if !step(v, dir) {
        return false;
    }
    let n = v.history.done().count();
    let history = |v: &mut Viewer, redo: bool, times: usize| {
        for _ in 0..times {
            v.undo(redo);
            v.tree_wait();
            v.recovery_flush();
        }
    };
    let keep = |v: &mut Viewer| {
        v.recovery_flush();
        let ok = !v.edited() || save(v);
        v.recovery_flush();
        ok
    };
    match then {
        Then::UndoRedo => {
            history(v, false, n);
            history(v, true, n);
        }
        Then::UndoRedoUndo => {
            history(v, false, n);
            history(v, true, n);
            history(v, false, n);
        }
        Then::SaveUndoRedo => {
            if !keep(v) {
                return false;
            }
            history(v, false, n);
            history(v, true, n);
        }
        Then::SaveUndo => {
            if !keep(v) {
                return false;
            }
            history(v, false, n);
        }
        Then::TwoUndoneOneRedone => {
            type_cell(v, 4.5);
            v.recovery_flush();
            let all = v.history.done().count();
            history(v, false, all);
            history(v, true, 1);
        }
        Then::SaveUndoType => {
            if !keep(v) {
                return false;
            }
            history(v, false, n);
            type_cell(v, 8.5);
            v.recovery_flush();
        }
    }
    true
}

fn saved_bytes(v: &mut Viewer, path: &Path) -> Vec<u8> {
    if v.edited() {
        assert!(save(v), "{:?} {:?}", v.flash, v.save.sheet);
    }
    std::fs::read(path).unwrap()
}

/// Every structural step, undone and redone in every order: killed, opened again, restored
/// and saved, the file is the one of the session that was not interrupted.
#[test]
fn structural_steps_undone_and_redone_survive_a_crash() {
    exodus_model::host::set_wall_clock(|| 1_800_000_000.0);
    let files: Vec<PathBuf> = FILES
        .iter()
        .chain(&[
            "11043571__Figure_3.opju",
            "18551232__THx-CNx-paper_fsTAS_data_published_2026-02_ZENODO_v1.0.opju",
        ])
        .filter_map(|n| corpus_file(n))
        .collect();
    if files.is_empty() {
        return;
    }
    let thens = [
        Then::UndoRedo,
        Then::UndoRedoUndo,
        Then::SaveUndoRedo,
        Then::SaveUndo,
        Then::TwoUndoneOneRedone,
        Then::SaveUndoType,
    ];
    let (mut untested, mut wrong, mut compared) = (Vec::new(), Vec::new(), 0);
    for &(name, step) in STEPS {
        let tag = name.replace(' ', "-");
        let mut ran = 0;
        for file in &files {
            for then in thens {
                let (path, journals) = scratch(&format!("{tag}-w"), file);
                let dir = path.parent().unwrap().to_path_buf();
                let mut v = open(&path, &journals);
                if !act(&mut v, step, &dir, then) {
                    break;
                }
                // A step the writer cannot save is refused with or without a crash.
                if v.edited() && !save(&mut v) {
                    break;
                }
                let whole = std::fs::read(&path).unwrap();
                drop(v);

                let (path, journals) = scratch(&format!("{tag}-k"), file);
                let dir = path.parent().unwrap().to_path_buf();
                let mut v = open(&path, &journals);
                assert!(act(&mut v, step, &dir, then), "{name} {then:?}");
                drop(v);
                let mut v = open(&path, &journals);
                if v.save.sheet.is_some() {
                    v.press_button(Button::Restore);
                    v.tree_wait();
                }
                let report = v.save.sheet.take();
                let again = saved_bytes(&mut v, &path);
                ran += 1;
                compared += 1;
                if report.is_some() || whole != again {
                    let same = if whole == again { "same" } else { "differs" };
                    wrong.push(format!(
                        "{name} {then:?} {}: {same} {report:?}",
                        file.file_name().unwrap().to_string_lossy()
                    ));
                }
                std::fs::remove_dir_all(&dir).unwrap();
            }
            if ran > 0 {
                break;
            }
        }
        if ran < thens.len() {
            untested.push(format!("{name}: {ran} of {}", thens.len()));
        }
    }
    eprintln!("compared {compared}; not all run: {untested:#?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(untested.is_empty(), "{untested:#?}");
}
