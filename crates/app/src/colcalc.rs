//! Live column formulas: which columns Exodus computes, and what an edit makes them hold.
//! Pure: no drawing, no window.
//!
//! A column is computed by Exodus (`SetFormula::live`) when its formula was set here, or when
//! evaluating the file's formula gives exactly the stored values ([`verify`]). Every other
//! formula column keeps the values the file has. After an edit, [`follow`] computes the live
//! columns that read a changed one, in the order they read each other.

use crate::formula::{self, SheetColumns};
use crate::sheetedit::{self, Op, Value};
use exodus_expr::ColumnFormula;
use exodus_model::{Cell, ColumnData, Folder, MISSING, SetFormula, Window, Worksheet, is_missing};

/// How far a computed value may be from the stored one and still be the same: rounding of the
/// last digits, not a different rule.
pub const TOLERANCE: f64 = 1e-12;

/// The column's formula compiled, and the columns it reads; why Exodus cannot evaluate it.
pub fn compiled(ws: &Worksheet, col: usize) -> Result<(ColumnFormula, Vec<usize>), String> {
    let c = ws.columns.get(col).ok_or("no such column")?;
    let f = c.formula.as_deref().ok_or("the column has no formula")?;
    if !f.script.trim().is_empty() {
        return Err("it has a Before Formula Script (LabTalk), which Exodus does not run".into());
    }
    if matches!(c.data, ColumnData::Text(_)) {
        return Err("the column holds text".into());
    }
    let compiled = formula::compile(ws, col, &f.formula).map_err(|d| d.message)?;
    let reads = compiled.columns().collect();
    Ok((compiled, reads))
}

fn len(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
        ColumnData::Text(v) => v.len(),
    }
}

/// The values the column's formula gives: the first row (from 0) and the values from there.
/// Rows past the column's end that would be missing are left off.
fn values(ws: &Worksheet, col: usize, f: &ColumnFormula) -> Result<(usize, Vec<f64>), String> {
    let c = &ws.columns[col];
    let rows = c.formula.as_deref().and_then(|f| f.rows);
    let have = len(&c.data);
    let first = rows.map_or(1, |r| r.0.max(1));
    let last = match rows {
        Some((_, last)) if last > 0 => last,
        _ => have.max(f.input_rows(&SheetColumns { ws, this: col })),
    }
    .min(formula::MAX_ROWS);
    let mut out = f
        .eval_rows(&SheetColumns { ws, this: col }, first, last)
        .map_err(|e| e.reason)?;
    while first - 1 + out.len() > have && out.last().is_some_and(|&v| is_missing(v)) {
        out.pop();
    }
    Ok((first - 1, out))
}

/// Whether the column holds, in every row its formula fills, what Exodus computes for it.
pub fn matches(ws: &Worksheet, col: usize) -> bool {
    let Ok((f, _)) = compiled(ws, col) else {
        return false;
    };
    let Ok((start, out)) = values(ws, col, &f) else {
        return false;
    };
    let data = &ws.columns[col].data;
    out.iter().enumerate().all(|(k, &v)| {
        let stored = match data {
            ColumnData::Numeric(x) => x.get(start + k).copied().unwrap_or(MISSING),
            ColumnData::Mixed(x) => match x.get(start + k) {
                Some(Cell::Number(x)) => *x,
                Some(Cell::Text(_)) => return false,
                Some(Cell::Empty) | None => MISSING,
            },
            ColumnData::Text(_) => return false,
        };
        if is_missing(stored) || is_missing(v) {
            is_missing(stored) && is_missing(v)
        } else {
            stored == v || (stored - v).abs() <= TOLERANCE * stored.abs().max(v.abs())
        }
    })
}

/// Marks each column of a project as read whose formula Exodus reproduces as live. A formula
/// that reads its own column is not: computing it again would change the values again.
pub fn verify(f: &mut Folder) {
    for w in &mut f.windows {
        let Window::Workbook(b) = w else { continue };
        for ws in &mut b.sheets {
            for col in 0..ws.columns.len() {
                let live = ws.columns[col].formula.is_some()
                    && compiled(ws, col).is_ok_and(|(_, reads)| !reads.contains(&col))
                    && matches(ws, col);
                if let Some(f) = ws.columns[col].formula.as_mut() {
                    f.live = live;
                }
            }
        }
    }
    for s in &mut f.folders {
        verify(s);
    }
}

/// What the inspector says about the column's formula; `true` when Exodus computes it.
pub fn status(ws: &Worksheet, col: usize) -> Option<(String, bool)> {
    let f: &SetFormula = ws.columns.get(col)?.formula.as_deref()?;
    Some(match compiled(ws, col) {
        Err(why) => (
            format!("Computed by Origin, values never changed here: {why}"),
            false,
        ),
        Ok((_, reads)) if reads.contains(&col) => (
            "Reads its own column, so it is computed when applied and not again.".into(),
            false,
        ),
        Ok(_) if f.live => ("Recalculates when the cells it reads change.".into(), true),
        Ok(_) => (
            "Computed by Origin: the stored values differ from what Exodus calculates, so they stay."
                .into(),
            false,
        ),
    })
}

/// The live columns of the sheet and what each reads. One that reads itself is left out.
fn live(ws: &Worksheet) -> Vec<(usize, ColumnFormula, Vec<usize>)> {
    (0..ws.columns.len())
        .filter(|&k| ws.columns[k].formula.as_deref().is_some_and(|f| f.live))
        .filter_map(|k| {
            let (f, reads) = compiled(ws, k).ok()?;
            (!reads.contains(&k)).then_some((k, f, reads))
        })
        .collect()
}

/// The names of the columns of a loop through column `col` (formulas that read each other),
/// if its formula closes one.
pub fn cycle_through(ws: &Worksheet, col: usize) -> Option<Vec<String>> {
    let nodes = live(ws);
    let reads = |k: usize| nodes.iter().find(|n| n.0 == k).map(|n| n.2.as_slice());
    // Depth first over what `col` reads, without recursion: the path back to `col`.
    let mut from: Vec<Option<usize>> = vec![None; ws.columns.len()];
    let mut todo = vec![col];
    while let Some(k) = todo.pop() {
        for &r in reads(k).unwrap_or_default() {
            if r == col {
                let mut path = vec![ws.columns[col].name.clone()];
                let mut at = k;
                while at != col {
                    path.push(ws.columns[at].name.clone());
                    at = from[at].unwrap_or(col);
                }
                path.push(ws.columns[col].name.clone());
                // Collected from the end of the loop backwards.
                path.reverse();
                return Some(path);
            }
            if r < from.len() && from[r].is_none() {
                from[r] = Some(k);
                todo.push(r);
            }
        }
    }
    None
}

/// Which columns of `after` are not as they were in `before` (by name and rank).
fn changed(before: &Worksheet, after: &Worksheet) -> Vec<bool> {
    let nth = |ws: &Worksheet, name: &str, k: usize| {
        ws.columns
            .iter()
            .enumerate()
            .filter(|(_, c)| c.name == name)
            .nth(k)
            .map(|(i, _)| i)
    };
    after
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let k = after.columns[..i]
                .iter()
                .filter(|x| x.name == c.name)
                .count();
            nth(before, &c.name, k).is_none_or(|j| before.columns[j].data != c.data)
        })
        .collect()
}

/// The operations that bring the live columns up to date after an edit that made `before`
/// into `after`. `Err` when formulas read each other in a loop: nothing is computed then.
pub fn follow(before: &Worksheet, mut after: Worksheet) -> Result<Vec<Op>, String> {
    let mut ops = Vec::new();
    let names = |ws: &Worksheet| {
        ws.columns
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
    };
    let moved = names(before) != names(&after);
    let mut nodes = live(&after);
    // A formula naming a column by position reads another one once columns come or go: from
    // then on its values are kept as they are.
    if moved {
        for (k, f, _) in &nodes {
            if f.positional() {
                let old = after.columns[*k].formula.clone();
                let new = old.clone().map(|mut f| {
                    f.live = false;
                    f
                });
                ops.push(Op::Formula { col: *k, old, new });
            }
        }
        nodes.retain(|(_, f, _)| !f.positional());
    }
    let mut dirty = changed(before, &after);
    // The columns to compute: those reading a changed one, and those reading them.
    let mut todo: Vec<usize> = Vec::new();
    loop {
        let more: Vec<usize> = nodes
            .iter()
            .filter(|(k, _, reads)| !todo.contains(k) && reads.iter().any(|&r| dirty[r]))
            .map(|n| n.0)
            .collect();
        if more.is_empty() {
            break;
        }
        for k in more {
            dirty[k] = true;
            todo.push(k);
        }
    }
    // Each after the ones it reads; what is left when none can go is a loop.
    while !todo.is_empty() {
        let ready = todo.iter().position(|&k| {
            nodes
                .iter()
                .find(|n| n.0 == k)
                .is_some_and(|n| !n.2.iter().any(|r| todo.contains(r)))
        });
        let Some(at) = ready else {
            let mut names: Vec<&str> = todo
                .iter()
                .map(|&k| after.columns[k].name.as_str())
                .collect();
            names.sort_unstable();
            return Err(format!(
                "the formulas of {} read each other in a loop, so none of them was computed",
                names.join(", ")
            ));
        };
        let k = todo.remove(at);
        let Some((_, f, _)) = nodes.iter().find(|n| n.0 == k) else {
            continue;
        };
        let (start, out) = values(&after, k, f)?;
        let out: Vec<Value> = out
            .into_iter()
            .map(|v| {
                if is_missing(v) {
                    Value::Missing
                } else {
                    Value::Number(v)
                }
            })
            .collect();
        if out
            .iter()
            .enumerate()
            .all(|(r, v)| sheetedit::holds(&after, k, start + r, v))
        {
            continue;
        }
        let more = sheetedit::set_cells(&after, k, start, &out, false)?;
        sheetedit::apply(&mut after, &more, true)?;
        ops.extend(more);
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::Column;

    fn column(name: &str, data: Vec<f64>, formula: Option<&str>) -> Column {
        Column {
            name: name.into(),
            data: ColumnData::Numeric(data),
            formula: formula.map(|f| {
                Box::new(SetFormula {
                    live: true,
                    ..SetFormula::new(f)
                })
            }),
            ..Column::default()
        }
    }

    fn sheet(columns: Vec<Column>) -> Worksheet {
        Worksheet {
            name: "Sheet1".into(),
            columns,
        }
    }

    fn numbers(ws: &Worksheet, col: usize) -> Vec<f64> {
        match &ws.columns[col].data {
            ColumnData::Numeric(v) => v.clone(),
            _ => panic!("not numeric"),
        }
    }

    /// Sets row 0 of column 0 and returns the sheet after the edit and what follows it.
    fn edit(before: &Worksheet, to: f64) -> Result<Worksheet, String> {
        let mut after = before.clone();
        let ops = sheetedit::set_cells(before, 0, 0, &[Value::Number(to)], false)?;
        sheetedit::apply(&mut after, &ops, true)?;
        let more = follow(before, after.clone())?;
        sheetedit::apply(&mut after, &more, true)?;
        Ok(after)
    }

    #[test]
    fn columns_follow_in_the_order_they_read_each_other() {
        // C reads B, which stands after it and reads A.
        let ws = sheet(vec![
            column("A", vec![1.0, 2.0], None),
            column("C", vec![4.0, 6.0], Some("col(B)+col(A)")),
            column("B", vec![3.0, 4.0], Some("A+2")),
        ]);
        let after = edit(&ws, 10.0).unwrap();
        assert_eq!(numbers(&after, 2), vec![12.0, 4.0]);
        assert_eq!(numbers(&after, 1), vec![22.0, 6.0]);
    }

    #[test]
    fn a_loop_is_said_and_computes_nothing() {
        let ws = sheet(vec![
            column("A", vec![1.0], None),
            column("B", vec![1.0], Some("col(A)+col(C)")),
            column("C", vec![1.0], Some("col(B)")),
        ]);
        let e = edit(&ws, 2.0).unwrap_err();
        assert!(e.contains("B, C read each other"), "{e}");
        assert_eq!(cycle_through(&ws, 1).unwrap(), vec!["B", "C", "B"]);
        assert_eq!(cycle_through(&ws, 0), None);
    }

    #[test]
    fn stored_values_decide_whether_a_formula_is_live() {
        let mut ws = sheet(vec![
            column("A", vec![1.0, 2.0, 3.0], None),
            column("B", vec![3.0, 6.0, 9.0], Some("col(A)*3")),
            column("C", vec![3.0, 6.0, 9.5], Some("col(A)*3")),
            column("D", vec![1.0], Some("col(D)")),
            column("E", vec![1.0], Some("Book2_B*2")),
        ]);
        let mut root = Folder::default();
        root.windows.push(Window::Workbook(exodus_model::Workbook {
            sheets: vec![ws.clone()],
            ..Default::default()
        }));
        verify(&mut root);
        let Window::Workbook(b) = &root.windows[0] else {
            panic!()
        };
        ws = b.sheets[0].clone();
        let live: Vec<bool> = ws.columns[1..]
            .iter()
            .map(|c| c.formula.as_deref().unwrap().live)
            .collect();
        assert_eq!(live, vec![true, false, false, false]);
        assert!(status(&ws, 4).unwrap().0.starts_with("Computed by Origin"));
        // Only the live column follows an edit of A.
        let after = edit(&ws, 5.0).unwrap();
        assert_eq!(numbers(&after, 1), vec![15.0, 6.0, 9.0]);
        assert_eq!(numbers(&after, 2), vec![3.0, 6.0, 9.5]);
    }

    #[test]
    fn appended_rows_extend_a_computed_column() {
        let ws = sheet(vec![
            column("A", vec![1.0], None),
            column("B", vec![2.0], Some("col(A)*2")),
        ]);
        let mut after = ws.clone();
        let ops = sheetedit::set_cells(&ws, 0, 1, &[Value::Number(4.0)], false).unwrap();
        sheetedit::apply(&mut after, &ops, true).unwrap();
        let more = follow(&ws, after.clone()).unwrap();
        sheetedit::apply(&mut after, &more, true).unwrap();
        assert_eq!(numbers(&after, 1), vec![2.0, 8.0]);
    }

    /// How many formula columns of the corpus Exodus computes to the stored values. Prints
    /// the counts (`--nocapture`); skips when the corpus is absent.
    #[test]
    fn corpus_formulas_computed_to_the_stored_values() {
        let Some(dir) = std::env::var_os("EXODUS_CORPUS").map(std::path::PathBuf::from) else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let mut paths: Vec<_> = [dir.clone(), dir.join("reader-tests")]
            .iter()
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                })
            })
            .collect();
        paths.sort();
        let (mut files, mut columns, mut live, mut live_files) = (0, 0, 0, 0);
        let mut why = std::collections::BTreeMap::<String, usize>::new();
        for path in paths {
            let Ok(mut d) = exodus_opj::read_project(&std::fs::read(&path).unwrap()) else {
                continue;
            };
            verify(&mut d.project.root);
            let (mut n, mut l) = (0, 0);
            for w in d.project.root.all_windows() {
                let Window::Workbook(b) = w else { continue };
                for ws in &b.sheets {
                    for (k, c) in ws.columns.iter().enumerate() {
                        let Some(f) = c.formula.as_deref() else {
                            continue;
                        };
                        n += 1;
                        if f.live {
                            l += 1;
                            if std::env::var_os("LIST").is_some() {
                                eprintln!(
                                    "LIVE\t{}\t{}\t{}\t{}\t{}",
                                    path.file_name().unwrap().to_string_lossy(),
                                    b.name,
                                    ws.name,
                                    c.name,
                                    f.formula
                                );
                            }
                            continue;
                        }
                        let reason = match compiled(ws, k) {
                            Err(e) => e.chars().take(40).collect(),
                            Ok((_, r)) if r.contains(&k) => "reads its own column".into(),
                            Ok(_) => "values differ".to_string(),
                        };
                        *why.entry(reason).or_default() += 1;
                    }
                }
            }
            files += usize::from(n > 0);
            live_files += usize::from(l > 0);
            columns += n;
            live += l;
        }
        let mut why: Vec<_> = why.into_iter().collect();
        why.sort_by_key(|w| std::cmp::Reverse(w.1));
        eprintln!("files with formulas {files}, columns {columns}");
        eprintln!("computed to the stored values: {live} columns in {live_files} files");
        for (r, n) in why.iter().take(40) {
            eprintln!("  {n:5} {r}");
        }
    }
}
