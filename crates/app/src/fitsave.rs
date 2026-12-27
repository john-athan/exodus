//! A fit in the file: its workbook's "Parameters" sheet, and the fit card made again from it
//! when the file is opened (`docs/saving.md`, "Saved fits").
//!
//! The sheet is plain Origin data a person can read: one row per parameter (name, value,
//! standard error, confidence limits, whether free or fixed, start value, bounds), then one row
//! per statistic. What was fitted, with what and how, stands as `key: value` lines in the
//! comments of the first column. Exodus recognises its fit by the first of those lines and by
//! a plot of the sheet "Curve" in the graph; a removed fit has no such plot.

use crate::customfit::CustomModel;
use crate::fitlib::Func;
use crate::fitmodel::ModelKind;
use crate::fitting::{self, FitBook, FitRecord, Group, Spec, Target, Weights};
use exodus_fit::ParamState;
use exodus_model::{
    Cell, Column, ColumnData, ColumnRef, Designation, Folder, Graph, MISSING, Project, Window,
    Workbook, Worksheet, is_missing,
};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The first line of the comments that mark a workbook as a fit of this app.
pub const MARK: &str = "Exodus fit 1";
/// The columns of the sheet after "Name".
const COLUMNS: [(&str, &str); 8] = [
    ("Value", "Value"),
    ("Error", "Standard error"),
    ("LCL", "Lower 95 % confidence limit"),
    ("UCL", "Upper 95 % confidence limit"),
    ("Status", "free, fixed, at min or at max"),
    ("Start", "Start value"),
    ("Min", "Lower bound"),
    ("Max", "Upper bound"),
];

/// The model's name in the file: Origin's function name where Origin has the function.
fn model_id(m: &ModelKind) -> String {
    match m {
        ModelKind::Linear => "Line".into(),
        ModelKind::Poly(n) => format!("Poly {n}"),
        ModelKind::ExpDecay1 => "ExpDec1".into(),
        ModelKind::ExpDecay2 => "ExpDec2".into(),
        ModelKind::Gauss => "Gauss".into(),
        ModelKind::Lorentz => "Lorentz".into(),
        ModelKind::Boltzmann => "Boltzmann".into(),
        ModelKind::Power => "Allometric1".into(),
        ModelKind::Lib(f) => f.name().into(),
        ModelKind::Custom(_) => "Custom".into(),
    }
}

fn model_of(id: &str, formula: &str) -> Option<ModelKind> {
    Some(match id {
        "Line" => ModelKind::Linear,
        "ExpDec1" => ModelKind::ExpDecay1,
        "ExpDec2" => ModelKind::ExpDecay2,
        "Gauss" => ModelKind::Gauss,
        "Lorentz" => ModelKind::Lorentz,
        "Boltzmann" => ModelKind::Boltzmann,
        "Allometric1" => ModelKind::Power,
        "Custom" => ModelKind::Custom(Arc::new(CustomModel::new(formula).ok()?)),
        _ => match id.strip_prefix("Poly ") {
            Some(n) => ModelKind::Poly(n.parse().ok().filter(|n| (2..=9).contains(n))?),
            None => ModelKind::Lib(Func::from_name(id)?),
        },
    })
}

fn weights_id(w: Weights) -> &'static str {
    match w {
        Weights::None => "none",
        Weights::Instrumental => "instrumental",
        Weights::Statistical => "statistical",
        Weights::Direct => "direct",
    }
}

fn reference(c: &ColumnRef) -> String {
    format!("[{}]{}!{}", c.book, c.sheet, c.column)
}

/// Rows from 1, runs joined: `5-17, 20`.
fn rows_text(rows: &BTreeSet<usize>) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &r in rows {
        match runs.last_mut() {
            Some(last) if last.1 + 1 == r => last.1 = r,
            _ => runs.push((r, r)),
        }
    }
    runs.iter()
        .map(|&(a, b)| {
            if a == b {
                format!("{}", a + 1)
            } else {
                format!("{}-{}", a + 1, b + 1)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_rows(s: &str) -> Option<BTreeSet<usize>> {
    let mut out = BTreeSet::new();
    for part in s.split(',') {
        let (a, b) = part
            .trim()
            .split_once('-')
            .unwrap_or((part.trim(), part.trim()));
        let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
        // A sheet holds at most 2^22 rows.
        if a == 0 || b < a || b > 1 << 22 {
            return None;
        }
        out.extend(a - 1..b);
    }
    Some(out)
}

/// The settings lines of a record.
fn settings_text(rec: &FitRecord) -> String {
    let spec = &rec.spec;
    let mut lines = vec![MARK.to_string()];
    let mut put = |k: &str, v: String| lines.push(format!("{k}: {v}"));
    put("model", model_id(&spec.model));
    put("formula", spec.model.formula());
    if let ModelKind::Custom(c) = &spec.model {
        put("typed formula", c.text().to_string());
    }
    put("weights", weights_id(spec.weights).into());
    let s = &rec.source;
    let y = ColumnRef {
        book: s.book.clone(),
        book_id: s.book_id,
        sheet: s.sheet.clone(),
        column: s.y_name.clone(),
    };
    put("y", reference(&y));
    if s.x_name != "row" {
        put(
            "x",
            reference(&ColumnRef {
                column: s.x_name.clone(),
                ..y.clone()
            }),
        );
    }
    if let Some(e) = &s.sigma_name {
        put("y error", e.clone());
    }
    put("graph", rec.target.graph.clone());
    put("layer", (rec.target.layer + 1).to_string());
    put("rows", spec.rows.as_ref().map_or("all".into(), rows_text));
    if let Some(a) = spec.x_range.0 {
        put("x from", a.to_string());
    }
    if let Some(b) = spec.x_range.1 {
        put("x to", b.to_string());
    }
    let bands: Vec<&str> = [(spec.bands.0, "confidence"), (spec.bands.1, "prediction")]
        .iter()
        .filter(|b| b.0)
        .map(|b| b.1)
        .collect();
    if !bands.is_empty() {
        put("bands", bands.join(", "));
    }
    if spec.starts.is_some() {
        put("start values", "typed".into());
    }
    put(
        "status",
        rec.result.as_ref().map_or_else(Clone::clone, |o| o.badge()),
    );
    put("errors", "scaled by sqrt(reduced chi-square)".into());
    if let Some(g) = &rec.group {
        let names = spec.model.params();
        let shared: Vec<&str> = names
            .iter()
            .zip(&g.shared)
            .filter(|(_, s)| **s)
            .map(|(n, _)| n.0.as_str())
            .collect();
        put("global shared", shared.join(", "));
        let members: Vec<String> = g
            .members
            .iter()
            .map(|t| format!("{}.{}", t.layer + 1, t.plot + 1))
            .collect();
        put("global plots", members.join(", "));
    }
    lines.join("\n")
}

/// The "Parameters" sheet of a record.
pub fn parameters(rec: &FitRecord) -> Worksheet {
    let mut names = Vec::new();
    let mut cells: Vec<Vec<Cell>> = vec![Vec::new(); COLUMNS.len()];
    let num = |v: Option<f64>| match v {
        Some(v) if v.is_finite() => Cell::Number(v),
        _ => Cell::Number(MISSING),
    };
    let o = rec.outcome().filter(|o| o.status.usable());
    let params = rec.spec.model.params();
    let mut row = |name: String, values: [Cell; 8]| {
        names.push(name);
        for (c, v) in cells.iter_mut().zip(values) {
            c.push(v);
        }
    };
    for (k, (name, _)) in params.iter().enumerate() {
        let status = o.map_or("", |o| match o.state.get(k) {
            Some(ParamState::Fixed) => "fixed",
            Some(ParamState::AtLowerBound) => "at min",
            Some(ParamState::AtUpperBound) => "at max",
            _ => "free",
        });
        let (lo, hi) = rec.spec.bounds.get(k).copied().unwrap_or((None, None));
        let empty = |v: Option<f64>| v.map_or(Cell::Empty, Cell::Number);
        row(
            name.clone(),
            [
                num(o.map(|o| o.params[k])),
                num(o.and_then(|o| o.std_errors[k])),
                num(o.and_then(|o| o.conf_int[k]).map(|c| c.0)),
                num(o.and_then(|o| o.conf_int[k]).map(|c| c.1)),
                Cell::Text(status.into()),
                num(o.map(|o| o.starts[k])),
                empty(lo),
                empty(hi),
            ],
        );
    }
    let ic = o.and_then(fitting::criteria);
    for (name, v) in [
        ("N", o.map(|o| o.n_obs as f64)),
        ("DOF", o.map(|o| o.dof as f64)),
        ("ChiSq", o.map(|o| o.chi2)),
        ("RedChiSq", o.and_then(|o| o.reduced_chi2)),
        ("R2", o.and_then(|o| o.r_squared)),
        ("AdjR2", o.and_then(|o| o.adj_r_squared)),
        ("AIC", ic.map(|c| c.0)),
        ("BIC", ic.map(|c| c.1)),
    ] {
        let mut v2: [Cell; 8] = std::array::from_fn(|_| Cell::Empty);
        v2[0] = num(v);
        row(name.to_string(), v2);
    }
    let mut columns = vec![Column {
        name: "Name".into(),
        long_name: "Parameter or statistic".into(),
        comments: settings_text(rec),
        designation: Designation::X,
        data: ColumnData::Text(names),
        ..Column::default()
    }];
    for ((name, long), cells) in COLUMNS.iter().zip(cells) {
        // As the file reads them back: texts as texts, an empty number as the missing value.
        let data = if *name == "Status" {
            ColumnData::Text(
                cells
                    .into_iter()
                    .map(|c| match c {
                        Cell::Text(s) => s,
                        _ => String::new(),
                    })
                    .collect(),
            )
        } else {
            ColumnData::Numeric(
                cells
                    .into_iter()
                    .map(|c| match c {
                        Cell::Number(v) => v,
                        _ => MISSING,
                    })
                    .collect(),
            )
        };
        columns.push(Column {
            name: (*name).into(),
            long_name: (*long).into(),
            designation: Designation::Y,
            data,
            ..Column::default()
        });
    }
    Worksheet {
        name: "Parameters".into(),
        columns,
    }
}

// -- reading back -----------------------------------------------------------------------------

/// The shared flags of a global fit, and the (layer, plot) of each of its members.
type SavedGroup = (Vec<bool>, Vec<(usize, usize)>);

/// A fit as its workbook describes it.
struct Saved {
    record: FitRecord,
    /// The saved parameter values, to tell whether the data still give them.
    values: Vec<f64>,
    group: Option<SavedGroup>,
}

fn number_at(c: &Column, row: usize) -> Option<f64> {
    let v = match &c.data {
        ColumnData::Numeric(v) => v.get(row).copied(),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Number(x)) => Some(*x),
            _ => None,
        },
        ColumnData::Text(_) => None,
    };
    v.filter(|v| !is_missing(*v) && v.is_finite())
}

fn text_at(c: &Column, row: usize) -> Option<&str> {
    match &c.data {
        ColumnData::Text(v) => v.get(row).map(String::as_str),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Text(s)) => Some(s),
            _ => None,
        },
        ColumnData::Numeric(_) => None,
    }
}

/// The graph, layer and plot that draw the curve of `book`, and the plot it was fitted to.
fn find_target(
    f: &Folder,
    book: &Workbook,
    y: &str,
    x: Option<&str>,
) -> Option<(Target, exodus_model::Plot)> {
    let is = |r: &ColumnRef, text: &str| reference(r) == text;
    for w in &f.windows {
        let Window::Graph(g): &Window = w else {
            continue;
        };
        let g: &Graph = g;
        for (li, l) in g.layers.iter().enumerate() {
            let draws = l.plots.iter().any(|p| {
                p.y.points_into(book.id, &book.name) && p.y.sheet == "Curve" && p.y.column == "Fit"
            });
            if !draws {
                continue;
            }
            let at = l
                .plots
                .iter()
                .position(|p| is(&p.y, y) && p.x.as_ref().map(reference).as_deref() == x);
            if let Some(pi) = at {
                return Some((
                    Target {
                        graph: g.name.clone(),
                        graph_id: g.id,
                        layer: li,
                        plot: pi,
                    },
                    l.plots[pi].clone(),
                ));
            }
        }
    }
    f.folders.iter().find_map(|s| find_target(s, book, y, x))
}

/// Reads the fit a workbook holds; `None` when it is not one of ours or no graph draws it.
fn read(project: &Project, book: &Workbook) -> Option<Saved> {
    let sheet = book.sheets.iter().find(|s| s.name == "Parameters")?;
    let col = |n: &str| sheet.columns.iter().find(|c| c.name == n);
    let names = col("Name")?;
    let mut lines = names.comments.lines();
    if lines.next()?.trim() != MARK {
        return None;
    }
    let keys: Vec<(&str, &str)> = lines.filter_map(|l| l.trim().split_once(": ")).collect();
    let get = |k: &str| keys.iter().find(|p| p.0 == k).map(|p| p.1);
    let model = model_of(get("model")?, get("typed formula").unwrap_or(""))?;
    let weights = match get("weights")? {
        "none" => Weights::None,
        "instrumental" => Weights::Instrumental,
        "statistical" => Weights::Statistical,
        "direct" => Weights::Direct,
        _ => return None,
    };
    let (target, plot) = find_target(&project.root, book, get("y")?, get("x"))?;
    let rows = match get("rows")? {
        "all" => None,
        r => Some(parse_rows(r)?),
    };
    let n = model.n_params();
    let column = |name: &str, k: usize| col(name).and_then(|c| number_at(c, k));
    let mut spec = Spec::new(model, weights, rows);
    let mut values = Vec::new();
    let mut starts = Vec::new();
    for k in 0..n {
        values.push(column("Value", k)?);
        starts.push(column("Start", k)?);
        spec.locked[k] = col("Status").and_then(|c| text_at(c, k)) == Some("fixed");
        spec.bounds[k] = (column("Min", k), column("Max", k));
    }
    let limit = |k: &str| get(k).and_then(|v| v.parse::<f64>().ok());
    spec.x_range = (limit("x from"), limit("x to"));
    let bands = get("bands").unwrap_or("");
    spec.bands = (bands.contains("confidence"), bands.contains("prediction"));
    if get("start values") == Some("typed") {
        spec.starts = Some(starts);
    }
    let group = keys.iter().any(|p| p.0 == "global plots").then(|| {
        let shared = get("global shared").unwrap_or("");
        let shared: Vec<bool> = spec
            .model
            .params()
            .iter()
            .map(|(n, _)| shared.split(", ").any(|s| s == n))
            .collect();
        let members = get("global plots")
            .unwrap_or("")
            .split(", ")
            .filter_map(|m| {
                let (l, p) = m.split_once('.')?;
                Some((
                    l.parse::<usize>().ok()?.checked_sub(1)?,
                    p.parse::<usize>().ok()?.checked_sub(1)?,
                ))
            })
            .collect();
        (shared, members)
    });
    let id = book
        .name
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap_or(0);
    let source = fitting::source_of(project, &plot);
    Some(Saved {
        record: FitRecord {
            id,
            target,
            spec,
            result: Err(String::new()),
            rows: Vec::new(),
            source,
            curve_book: book.name.clone(),
            residual_graph: String::new(),
            report: String::new(),
            previous: None,
            group: None,
            note: None,
        },
        values,
        group,
    })
}

const CHANGED: &str = "The data have changed since this fit was saved: these numbers are of the data as they are now, the workbook still holds the saved ones. Refit to update it.";

fn same(a: &[f64], b: &[f64]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()) + 1e-12)
}

/// The fits a freshly opened project holds, their cards made again from the data: each
/// workbook "Parameters" of ours whose curve a graph draws. Adds the residual graphs and the
/// reports to the project (they are not in the file); the workbooks and graphs stay as read.
pub fn restore(project: &mut Project) -> FitBook {
    let mut saved: Vec<Saved> = fitting::workbooks(&project.root)
        .into_iter()
        .filter_map(|b| read(project, b))
        .collect();
    saved.sort_by_key(|s| s.record.id);
    let mut book = FitBook::default();
    let mut done = vec![false; saved.len()];
    for i in 0..saved.len() {
        if done[i] {
            continue;
        }
        // The fits solved together: the group the lines name, those of the same graph.
        let group: Vec<usize> = match &saved[i].group {
            Some((shared, members)) => (i..saved.len())
                .filter(|&k| {
                    let t = &saved[k].record.target;
                    t.graph_id == saved[i].record.target.graph_id
                        && members.contains(&(t.layer, t.plot))
                        && saved[k].group.as_ref() == Some(&(shared.clone(), members.clone()))
                        && saved[k].record.spec.model == saved[i].record.spec.model
                })
                .collect(),
            None => vec![i],
        };
        let joint = saved[i]
            .group
            .as_ref()
            .filter(|g| g.1.len() == group.len() && group.len() > 1)
            .map(|g| g.0.clone());
        let mut pts = Vec::new();
        for &k in &group {
            let r = &saved[k].record;
            let p = fitting::target_plot(project, &r.target)
                .ok_or_else(|| "The plot is no longer there".to_string())
                .and_then(|pl| fitting::spec_points(project, pl, &r.spec));
            pts.push(p);
        }
        // Run from the saved values: the same data then give the saved numbers again.
        let specs: Vec<Spec> = group
            .iter()
            .map(|&k| Spec {
                starts: Some(saved[k].values.clone()),
                ..saved[k].record.spec.clone()
            })
            .collect();
        let results: Vec<Result<fitting::Outcome, String>> = match &joint {
            Some(shared) => {
                let all: Result<Vec<_>, String> = pts.iter().cloned().collect();
                match all.and_then(|p| fitting::run_global(&specs, &p, shared)) {
                    Ok(o) => o.into_iter().map(Ok).collect(),
                    Err(e) => group.iter().map(|_| Err(e.clone())).collect(),
                }
            }
            None => group
                .iter()
                .enumerate()
                .map(|(j, _)| {
                    pts.get(j)
                        .cloned()
                        .unwrap_or_else(|| Err("no points".into()))
                        .and_then(|p| fitting::run(&specs[j], &p))
                })
                .collect(),
        };
        let members: Vec<Target> = group
            .iter()
            .map(|&k| saved[k].record.target.clone())
            .collect();
        for (j, (&k, result)) in group.iter().zip(results).enumerate() {
            done[k] = true;
            let mut rec = saved[k].record.clone();
            let lost = saved[k].group.is_some() && joint.is_none();
            rec.note = match &result {
                Ok(o) if o.status.usable() && same(&o.params, &saved[k].values) => None,
                _ => Some(CHANGED.to_string()),
            };
            if lost {
                rec.note = Some(
                    "This was part of a global fit whose other plots are gone: shown fitted on its own."
                        .into(),
                );
            }
            let start = saved[k].record.spec.starts.clone();
            rec.result = result.map(|mut o| {
                // The card shows where the saved fit started.
                if let Some(s) = start {
                    o.starts = s;
                }
                o
            });
            rec.rows = pts[j].as_ref().map(|p| p.rows.clone()).unwrap_or_default();
            rec.group = joint.clone().map(|shared| Group {
                members: members.clone(),
                shared,
            });
            book.next_id = book.next_id.max(rec.id);
            let n = book.records.len() + 1;
            rec.residual_graph = if n == 1 {
                "Residuals".into()
            } else {
                format!("Residuals {n}")
            };
            rec.report = if n == 1 {
                "Fit report".into()
            } else {
                format!("Fit report {n}")
            };
            book.records.push(rec);
            let idx = book.records.len() - 1;
            fitting::install(project, &mut book, idx, pts[j].as_ref().ok(), true);
        }
    }
    book
}

/// The names of every window under `f`.
pub fn window_names<'a>(f: &'a exodus_model::Folder, out: &mut Vec<&'a str>) {
    out.extend(f.windows.iter().map(exodus_model::Window::name));
    for s in &f.folders {
        window_names(s, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fitting::tests::{noise, project_with, target};

    fn data() -> Project {
        let x: Vec<f64> = (0..60).map(|i| i as f64 / 10.0).collect();
        let y = x
            .iter()
            .zip(noise(60, 3))
            .map(|(&v, e)| ModelKind::Gauss.eval(v, &[3.0, 1.0, 4.0, 0.5]) + 0.02 * e)
            .collect();
        project_with(x, y, None)
    }

    #[test]
    fn a_fit_comes_back_from_its_workbook() {
        let mut project = data();
        let mut book = FitBook::default();
        let mut spec = Spec::new(ModelKind::Gauss, Weights::None, None);
        spec.x_range = (Some(0.5), None);
        spec.bounds[1] = (Some(0.1), Some(5.0));
        spec.bands = (true, true);
        fitting::apply(&mut project, &mut book, &target(), spec.clone()).unwrap();
        // The file keeps the books and the source graph, not the fit folder's other windows.
        let mut file = project.clone();
        for w in &mut file.root.folders[0].windows {
            if let Window::Graph(g) = w {
                g.name = "gone".into();
            }
        }
        file.root.folders[0]
            .windows
            .retain(|w| matches!(w, Window::Workbook(_)));
        let back = restore(&mut file);
        let (a, b) = (&book.records[0], &back.records[0]);
        assert_eq!(b.spec, spec);
        assert_eq!(b.note, None);
        assert_eq!(b.rows, a.rows);
        assert!(same(
            &a.outcome().unwrap().params,
            &b.outcome().unwrap().params
        ));

        // Changed data are said, not hidden.
        let mut changed = project.clone();
        if let Window::Workbook(w) = &mut changed.root.windows[0]
            && let ColumnData::Numeric(v) = &mut w.sheets[0].columns[1].data
        {
            v[30] += 1.0;
        }
        changed.root.folders.clear();
        changed.root.windows.push(
            project.root.folders[0]
                .windows
                .iter()
                .find(|w| matches!(w, Window::Workbook(_)))
                .unwrap()
                .clone(),
        );
        assert_eq!(
            restore(&mut changed).records[0].note.as_deref(),
            Some(CHANGED)
        );
    }

    /// Over a sample of the corpus: one line fitted in the first graphs, saved, read by a
    /// fresh reader and restored. Skips without `EXODUS_CORPUS`. Refusals are counted by
    /// reason; a saved file that does not give the fit back is wrong.
    #[test]
    fn fits_of_corpus_graphs_save_and_restore() {
        let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                }) && p.metadata().is_ok_and(|m| m.len() <= 4_000_000)
            })
            .collect();
        files.sort();
        let step = (files.len() / 80).max(1);
        // Per format: written and restored, then refusals by reason.
        let mut ok = [0usize; 2];
        let mut refused = [0usize; 2];
        let mut why = std::collections::BTreeMap::<String, usize>::new();
        let mut wrong = Vec::new();
        for f in files.iter().step_by(step) {
            let format = usize::from(f.extension().is_some_and(|x| x.len() == 4));
            let Ok(bytes) = std::fs::read(f) else {
                continue;
            };
            let Ok(read) = exodus_opj::read_project(&bytes) else {
                continue;
            };
            let base = read.project;
            let graphs: Vec<Graph> = base
                .root
                .all_windows()
                .into_iter()
                .filter_map(|w| match w {
                    Window::Graph(g) => Some(g.clone()),
                    _ => None,
                })
                .take(3)
                .collect();
            for g in graphs {
                let t = Target {
                    graph: g.name.clone(),
                    graph_id: g.id,
                    layer: 0,
                    plot: 0,
                };
                let mut project = base.clone();
                let mut book = FitBook::default();
                let spec = Spec::new(ModelKind::Linear, Weights::None, None);
                let Some(plot) = fitting::target_plot(&project, &t) else {
                    continue;
                };
                if plot.function.is_some()
                    || fitting::apply(&mut project, &mut book, &t, spec).is_err()
                    || book.records[0].outcome().is_none_or(|o| !o.status.usable())
                {
                    continue;
                }
                let built =
                    crate::save::build(bytes.clone(), &project, &crate::links::Computed::default());
                let built = match built {
                    Ok(b) if b.refused.is_empty() => b,
                    Ok(b) => {
                        refused[format] += 1;
                        let ext = [".opj", ".opju"][format];
                        *why.entry(format!("{ext} {}", b.refused[0].why))
                            .or_default() += 1;
                        continue;
                    }
                    Err(e) => {
                        refused[format] += 1;
                        *why.entry(e).or_default() += 1;
                        continue;
                    }
                };
                let mut back = exodus_opj::read_project(&built.bytes).unwrap().project;
                // The legend names the fit in the file as it does in the window.
                let legend = |p: &Project| match p.root.window(g.id) {
                    Some(Window::Graph(g)) => g.layers[0].legend.as_ref().map(|l| l.text.clone()),
                    _ => None,
                };
                if legend(&back) != legend(&project) {
                    wrong.push(format!(
                        "{} {}: legend {:?}, in the window {:?}",
                        f.file_name().unwrap().to_string_lossy(),
                        g.name,
                        legend(&back),
                        legend(&project)
                    ));
                }
                let restored = restore(&mut back);
                let wanted = &book.records[0].outcome().unwrap().params;
                match restored.records.as_slice() {
                    [r] if r.note.is_none()
                        && r.outcome().is_some_and(|o| same(&o.params, wanted)) =>
                    {
                        ok[format] += 1;
                    }
                    other => wrong.push(format!(
                        "{}: {} fits, {:?}",
                        g.name,
                        other.len(),
                        other.first().and_then(|r| r.note.clone())
                    )),
                }
            }
        }
        eprintln!(
            "saved fits .opj: {} restored, {} refused; .opju: {} restored, {} refused",
            ok[0], refused[0], ok[1], refused[1]
        );
        for (w, n) in &why {
            eprintln!("  {n} x {w}");
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn rows_read_back() {
        let rows: BTreeSet<usize> = [0, 1, 2, 5, 7, 8].into();
        assert_eq!(rows_text(&rows), "1-3, 6, 8-9");
        assert_eq!(parse_rows(&rows_text(&rows)), Some(rows));
        assert_eq!(parse_rows("0-3"), None);
        assert_eq!(parse_rows("1-99999999999"), None);
    }
}
