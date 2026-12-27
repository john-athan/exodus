//! Quality control of selected columns: which chart the subgroups call for, the points that
//! break a rule, process capability and the graphs of them. Pure; `qualityview.rs` draws it.

use crate::analysis::{LEVEL, Report, Table, Val, Var, p_text};
use crate::numfmt;
use crate::statgraph::{CENTRE, CURVE, DATA, Figure, LIMIT, Look, Note, Series, padded, range};
use exodus_model::{ColumnData, Designation, MISSING, is_missing};
use exodus_stats as st;
use exodus_stats::Rule;

/// The largest subgroup that gets a range chart.
const RANGE_UP_TO: usize = 8;
/// Fewer subgroups than this give rough limits.
const FEW: usize = 20;

/// Where the subgroups come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    /// Every `size` values in row order.
    Size,
    /// The column at this place of the selection names the subgroup of each row.
    Column(usize),
    /// Each row is a subgroup; the columns are its values.
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// `None` follows what is selected.
    pub grouping: Option<Grouping>,
    pub size: usize,
    pub lsl: Option<f64>,
    pub usl: Option<f64>,
    /// Only the 3 sigma rule, not all eight of Nelson's.
    pub limits_only: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            grouping: None,
            size: 1,
            lsl: None,
            usl: None,
            limits_only: false,
        }
    }
}

/// What the panel shows beside the report.
#[derive(Clone, Debug)]
pub struct Quality {
    pub grouping: Grouping,
    /// Why this chart.
    pub why: String,
    /// The process is not in control, or the data are clearly not normal.
    pub warnings: Vec<String>,
    /// One line per broken rule.
    pub broken: Vec<String>,
}

/// The rule in plain words.
pub fn rule_words(rule: Rule) -> &'static str {
    match rule {
        Rule::BeyondLimits => "outside the control limits (3 sigma)",
        Rule::NineOneSide => "9th point in a row on one side of the centre",
        Rule::SixTrend => "6th point in a row going steadily up or down",
        Rule::FourteenAlternating => "14th point in a row going up and down in turn",
        Rule::TwoOfThreeBeyond2 => "2 of 3 points more than 2 sigma out, same side",
        Rule::FourOfFiveBeyond1 => "4 of 5 points more than 1 sigma out, same side",
        Rule::FifteenWithin1 => "15th point in a row within 1 sigma of the centre",
        Rule::EightBeyond1 => "8th point in a row more than 1 sigma out, either side",
    }
}

/// The columns that hold values, and how the subgroups are found when nothing is chosen.
pub fn default_grouping(vars: &[Var], designations: &[Designation]) -> Grouping {
    if let Some(i) = vars.iter().position(Var::is_label) {
        return Grouping::Column(i);
    }
    let x = |i: usize| designations.get(i) == Some(&Designation::X);
    // An X column of repeating numbers beside one column of values: the subgroup numbers.
    if vars.len() == 2 && x(0) && !x(1) && repeats(&vars[0]) {
        return Grouping::Column(0);
    }
    if (0..vars.len())
        .filter(|&i| !x(i) && vars[i].numbers > 0)
        .count()
        >= 2
    {
        Grouping::Rows
    } else {
        Grouping::Size
    }
}

fn repeats(v: &Var) -> bool {
    let mut x: Vec<u64> = v
        .num
        .iter()
        .filter(|v| !is_missing(**v))
        .map(|v| v.to_bits())
        .collect();
    let n = x.len();
    x.sort_unstable();
    x.dedup();
    n >= 4 && x.len() * 2 <= n
}

/// The columns that can name subgroups: names, repeating numbers or an X column.
pub fn group_columns(vars: &[Var], designations: &[Designation]) -> Vec<usize> {
    (0..vars.len())
        .filter(|&i| {
            vars[i].is_label() || designations.get(i) == Some(&Designation::X) || repeats(&vars[i])
        })
        .collect()
}

/// The columns that are measured: numbers, not the group column, and not an X column where
/// there are others.
fn measured(vars: &[Var], designations: &[Designation], grouping: Grouping) -> Vec<usize> {
    let all: Vec<usize> = (0..vars.len())
        .filter(|&i| vars[i].numbers > 0 && !vars[i].is_label())
        .filter(|&i| grouping != Grouping::Column(i))
        .collect();
    let not_x: Vec<usize> = all
        .iter()
        .copied()
        .filter(|&i| designations.get(i) != Some(&Designation::X))
        .collect();
    if not_x.is_empty() { all } else { not_x }
}

struct Data {
    groups: Vec<Vec<f64>>,
    /// What each subgroup is called.
    names: Vec<String>,
    title: String,
    /// The x axis of the charts.
    across: &'static str,
    /// The names come from a column.
    named: bool,
    notes: Vec<String>,
}

fn data(
    vars: &[Var],
    designations: &[Designation],
    s: &Settings,
) -> Result<(Grouping, Data), String> {
    let grouping = s
        .grouping
        .filter(|g| match g {
            Grouping::Column(i) => *i < vars.len() && vars.len() > 1,
            _ => true,
        })
        .unwrap_or_else(|| default_grouping(vars, designations));
    let values = measured(vars, designations, grouping);
    if values.is_empty() {
        return Err("Select a column of measured numbers.".into());
    }
    let mut notes = Vec::new();
    let one = || match values[..] {
        [i] => Ok(&vars[i]),
        _ => Err(format!(
            "{} columns of numbers are selected. Select one, or choose Rows if each row is a subgroup.",
            values.len()
        )),
    };
    let numbered = |k: usize| (1..=k).map(|i| i.to_string()).collect::<Vec<_>>();
    let (groups, names, title, across) = match grouping {
        Grouping::Size => {
            let v = one()?;
            let n = s.size.clamp(1, 100);
            // Empty rows below the data are not measurements.
            let len = v
                .num
                .iter()
                .rposition(|v| !is_missing(*v))
                .map_or(0, |i| i + 1);
            let x = &v.num[..len];
            if n == 1 {
                let names = numbered(len);
                (
                    x.iter().map(|&v| vec![v]).collect(),
                    names,
                    v.axis.clone(),
                    "Row",
                )
            } else {
                let full = len / n;
                if len % n > 0 {
                    notes.push(format!(
                        "The last {} rows do not fill a subgroup of {n} and are left out.",
                        len % n
                    ));
                }
                let groups = x.chunks_exact(n).map(<[f64]>::to_vec).collect();
                (groups, numbered(full), v.axis.clone(), "Subgroup")
            }
        }
        Grouping::Column(at) => {
            let v = one()?;
            let by = &vars[at];
            let mut names: Vec<String> = Vec::new();
            let mut groups: Vec<Vec<f64>> = Vec::new();
            let mut place = std::collections::HashMap::new();
            let mut unnamed = 0;
            for (r, &x) in v.num.iter().enumerate() {
                let name = by.label(r);
                if name.is_empty() {
                    unnamed += usize::from(!is_missing(x));
                    continue;
                }
                let k = *place.entry(name.clone()).or_insert_with(|| {
                    names.push(name);
                    groups.push(Vec::new());
                    groups.len() - 1
                });
                groups[k].push(x);
            }
            if unnamed > 0 {
                notes.push(format!(
                    "{unnamed} values without a subgroup name are left out."
                ));
            }
            // With one value each these are single values, gaps and all.
            (groups, names, v.axis.clone(), "Subgroup")
        }
        Grouping::Rows => {
            if values.len() < 2 {
                return Err("Rows as subgroups needs two or more columns of numbers.".into());
            }
            let rows = values.iter().map(|&i| vars[i].num.len()).max().unwrap_or(0);
            let groups: Vec<Vec<f64>> = (0..rows)
                .map(|r| {
                    values
                        .iter()
                        .map(|&i| vars[i].num.get(r).copied().unwrap_or(MISSING))
                        .collect::<Vec<_>>()
                })
                .filter(|g| g.iter().any(|v| !is_missing(*v)))
                .collect();
            let names = numbered(groups.len());
            let title = values
                .iter()
                .map(|&i| vars[i].title.as_str())
                .collect::<Vec<_>>();
            let title = if title.len() > 3 {
                format!("{} to {}", title[0], title[title.len() - 1])
            } else {
                title.join(", ")
            };
            (groups, names, title, "Subgroup")
        }
    };
    Ok((
        grouping,
        Data {
            groups,
            names,
            title,
            across,
            named: matches!(grouping, Grouping::Column(_)),
            notes,
        },
    ))
}

/// The chart, its rule checks, capability and graphs for the selected columns.
pub fn run(
    vars: &[Var],
    designations: &[Designation],
    s: &Settings,
) -> Result<(Quality, Report), String> {
    let (grouping, d) = data(vars, designations, s)?;
    let refs: Vec<&[f64]> = d.groups.iter().map(Vec::as_slice).collect();
    let n = refs.iter().map(|g| g.len()).max().unwrap_or(0);
    if refs.is_empty() || n == 0 {
        return Err("There are no values.".into());
    }
    let rules: &[Rule] = if s.limits_only {
        &[Rule::BeyondLimits]
    } else {
        &Rule::ALL
    };
    let single: Vec<f64> = d
        .groups
        .iter()
        .map(|g| g.first().copied().unwrap_or(MISSING))
        .collect();
    let (charts, chart, why) = if n == 1 {
        (
            st::i_mr_chart(&single, rules),
            "I-MR",
            "each subgroup has one value: single values and the range between neighbours"
                .to_string(),
        )
    } else if n <= RANGE_UP_TO {
        (
            st::xbar_r_chart(&refs, rules),
            "X-bar R",
            format!(
                "subgroups hold {n} values: up to {RANGE_UP_TO}, the range measures spread well"
            ),
        )
    } else {
        (
            st::xbar_s_chart(&refs, rules),
            "X-bar S",
            format!(
                "subgroups hold {n} values: above {RANGE_UP_TO}, the standard deviation uses them better than the range"
            ),
        )
    };
    let charts = charts.map_err(|e| e.to_string())?;
    let k = charts.location.points.iter().flatten().count();
    let title = d.title.clone();

    let mut facts: Vec<(String, Val)> = Vec::new();
    let mut fact = |name: &str, v: Val| facts.push((name.to_string(), v));
    fact("Chart", Val::T(chart.into()));
    fact(
        if n == 1 { "Values" } else { "Subgroups" },
        Val::N(k as f64),
    );
    if n > 1 {
        fact("Values per subgroup", Val::N(n as f64));
    }
    if charts.missing > 0 {
        fact("Missing", Val::N(charts.missing as f64));
    }
    let (loc, disp) = (&charts.location, &charts.dispersion);
    fact("Centre line", Val::N(loc.center));
    fact("Upper control limit", Val::N(loc.ucl));
    fact("Lower control limit", Val::N(loc.lcl));
    let spread_name = match chart {
        "I-MR" => "Mean moving range",
        "X-bar R" => "Mean range",
        _ => "Mean SD",
    };
    fact(spread_name, Val::N(disp.center));
    fact(&format!("{}, upper limit", disp.name), Val::N(disp.ucl));
    fact(&format!("{}, lower limit", disp.name), Val::N(disp.lcl));
    fact(
        match chart {
            "I-MR" => "Sigma (mean moving range / d2)",
            "X-bar R" => "Sigma (mean range / d2)",
            _ => "Sigma (mean SD / c4)",
        },
        Val::N(charts.sigma_within),
    );

    let mut broken = Vec::new();
    let mut rows = Vec::new();
    let mut flagged = 0;
    for c in [loc, disp] {
        let mut last = None;
        for v in &c.violations {
            // A moving range stands at the second of its two rows.
            let at = d.names.get(v.point).cloned().unwrap_or_default();
            flagged += usize::from(last.replace(v.point) != Some(v.point));
            broken.push(format!(
                "{}, {} {at}: {}",
                c.name,
                if n == 1 { "row" } else { "subgroup" },
                rule_words(v.rule)
            ));
            rows.push(vec![
                Val::T(c.name.into()),
                Val::T(at),
                Val::T(rule_words(v.rule).into()),
            ]);
        }
    }
    let in_control = rows.is_empty();

    let mut warnings = Vec::new();
    let has_spec = s.lsl.is_some() || s.usl.is_some();
    let meaning = if has_spec {
        " Cp and Cpk assume a stable process, so they mean little here."
    } else {
        ""
    };
    if !in_control {
        warnings.push(format!(
            "The process is not in control: {flagged} {} a rule.{meaning}",
            if flagged == 1 {
                "point breaks"
            } else {
                "points break"
            }
        ));
    }
    let used: Vec<f64> = d
        .groups
        .iter()
        .flatten()
        .copied()
        .filter(|v| !is_missing(*v))
        .collect();
    let normality = if used.len() > 5000 {
        st::dagostino(&used).map(|t| ("D'Agostino", t.p))
    } else {
        st::shapiro_wilk(&used).map(|t| ("Shapiro-Wilk", t.p))
    };
    match normality {
        Ok((test, p)) => {
            fact(&format!("Normality, {test} p"), Val::P(p));
            if p < 0.05 {
                warnings.push(format!(
                    "The values are not normally distributed ({test} p = {}). {}",
                    p_text(p),
                    if has_spec {
                        "Cp and Cpk assume they are, so they mean little here."
                    } else {
                        "The control limits assume they are."
                    }
                ));
            }
        }
        Err(e) => warnings.push(format!("Normality could not be tested: {e}")),
    }

    let mut tables = Vec::new();
    let mut histogram = None;
    if has_spec {
        let c = st::capability(&refs, s.lsl, s.usl, LEVEL).map_err(|e| e.to_string())?;
        fact("Lower specification limit", s.lsl.map_or(Val::None, Val::N));
        fact("Upper specification limit", s.usl.map_or(Val::None, Val::N));
        fact("Mean of the values", Val::N(c.mean));
        fact(
            if n == 1 {
                "Within SD (moving range)"
            } else {
                "Within SD (pooled)"
            },
            Val::N(c.sigma_within),
        );
        fact("Overall SD", Val::N(c.sigma_overall));
        let index = |name: &str, i: st::Index| {
            vec![
                Val::T(name.into()),
                Val::T(format!("{:.2}", i.value)),
                Val::T(format!("{:.2} to {:.2}", i.ci.lo, i.ci.hi)),
            ]
        };
        let mut rows = Vec::new();
        rows.extend(c.cp.map(|i| index("Cp", i)));
        rows.push(index("Cpk", c.cpk));
        rows.extend(c.pp.map(|i| index("Pp", i)));
        rows.push(index("Ppk", c.ppk));
        tables.push(Table {
            name: "Capability",
            title: "Capability (Cp, Cpk within; Pp, Ppk overall)".into(),
            head: ["Index", "Value", "95% CI"].map(String::from).to_vec(),
            rows,
            show: vec![1, 2],
        });
        histogram = Some(capability_figure(&used, s, &d.title)?);
    }
    if !rows.is_empty() {
        tables.push(Table {
            name: "Rules",
            title: "Broken rules".into(),
            head: ["Chart", if n == 1 { "Row" } else { "Subgroup" }, "Rule"]
                .map(String::from)
                .to_vec(),
            rows,
            show: vec![],
        });
    }

    let mut checks = warnings.clone();
    checks.extend(d.notes.iter().cloned());
    if k < FEW {
        checks.push(format!(
            "Limits from fewer than {FEW} {} are rough.",
            if n == 1 { "values" } else { "subgroups" }
        ));
    }

    let mut figures = vec![
        chart_figure(
            "Chart",
            loc,
            &d,
            &format!("{chart} chart of {title}"),
            &match n {
                1 => title.clone(),
                _ => format!("Mean of {title}"),
            },
        ),
        chart_figure(
            "Dispersion",
            disp,
            &d,
            &format!("{} of {title}", disp.name),
            disp.name,
        ),
    ];
    figures.extend(histogram);

    let sentence = if in_control {
        format!("{chart} chart of {title}: no point breaks a rule.")
    } else {
        format!(
            "{chart} chart of {title}: {flagged} {} a rule.",
            if flagged == 1 {
                "point breaks"
            } else {
                "points break"
            }
        )
    };
    let why = format!("{chart} chart, because {why}.");
    checks.insert(0, why.clone());
    let report = Report {
        title: format!("Control chart of {title}"),
        sentence,
        facts,
        tables,
        checks,
        figures,
        ..Report::default()
    };
    Ok((
        Quality {
            grouping,
            why,
            warnings,
            broken,
        },
        report,
    ))
}

/// A control chart: the points, the centre line, both limits and the flagged points.
fn chart_figure(sheet: &str, c: &st::Chart, d: &Data, label: &str, y_title: &str) -> Figure {
    let k = c.points.len();
    let x: Vec<f64> = (1..=k).map(|i| i as f64).collect();
    let y: Vec<f64> = c.points.iter().map(|p| p.unwrap_or(MISSING)).collect();
    let mut flag = vec![MISSING; k];
    for v in &c.violations {
        flag[v.point] = y[v.point];
    }
    let ends = vec![0.5, k as f64 + 0.5];
    let level = |v: f64| padded(vec![v, v], k);
    let mut columns = vec![
        (d.across.to_string(), Designation::X, padded(x, k.max(2))),
        ("Value".into(), Designation::Y, padded(y.clone(), k.max(2))),
        ("Rule broken".into(), Designation::Y, padded(flag, k.max(2))),
        (
            "Line from, to".into(),
            Designation::X,
            padded(ends, k.max(2)),
        ),
        ("Centre".into(), Designation::Y, level(c.center)),
        ("UCL".into(), Designation::Y, level(c.ucl)),
        ("LCL".into(), Designation::Y, level(c.lcl)),
    ];
    // What each point is called, where that is more than its number.
    if d.named {
        let mut names = d.names.clone();
        names.resize(k.max(2), String::new());
        columns.push((
            "Subgroup name".into(),
            Designation::Disregard,
            ColumnData::Text(names),
        ));
    }
    let series = |x, y, look, color| Series { x, y, look, color };
    let (lo, hi) = range(y.iter().copied().chain([c.lcl, c.ucl]), false);
    let note = |name: &str, v: f64| Note {
        x: k as f64 + 0.5 + 0.02 * k as f64,
        y: v,
        text: format!("{name} {}", numfmt::sig(v, 4)),
        centred: false,
    };
    Figure {
        sheet: sheet.into(),
        columns,
        label: label.into(),
        x_title: d.across.into(),
        y_title: y_title.into(),
        series: vec![
            series(3, 4, Look::Line, CENTRE),
            series(3, 5, Look::Dashed, LIMIT),
            series(3, 6, Look::Dashed, LIMIT),
            series(0, 1, Look::Run, DATA),
            series(0, 2, Look::Flag, LIMIT),
        ],
        x: (0.5, k as f64 + 0.5),
        y: (lo, hi),
        names: None,
        notes: vec![note("UCL", c.ucl), note("CL", c.center), note("LCL", c.lcl)],
        shapes: Vec::new(),
        above: None,
    }
}

/// The histogram of the values with the specification limits as upright lines.
fn capability_figure(x: &[f64], s: &Settings, title: &str) -> Result<Figure, String> {
    let h = st::histogram(x, st::Binning::Sturges).map_err(|e| e.to_string())?;
    let bins = h.counts.len();
    let centres: Vec<f64> = (0..bins)
        .map(|i| 0.5 * (h.edges[i] + h.edges[i + 1]))
        .collect();
    let counts: Vec<f64> = h.counts.iter().map(|&c| c as f64).collect();
    let top = counts.iter().copied().fold(0.0, f64::max);
    let (y0, y1) = range([0.0, top * 1.12], true);
    let rows = bins.max(2);
    let mut columns = vec![
        (
            "Bin centre".to_string(),
            Designation::X,
            padded(centres, rows),
        ),
        ("Count".into(), Designation::Y, padded(counts, rows)),
    ];
    let mut series = vec![Series {
        x: 0,
        y: 1,
        look: Look::Bars,
        color: CURVE,
    }];
    let (x0, x1) = range(h.edges.iter().copied().chain(s.lsl).chain(s.usl), false);
    let mut notes = Vec::new();
    for (name, limit) in [("LSL", s.lsl), ("USL", s.usl)] {
        let Some(v) = limit else {
            continue;
        };
        let at = columns.len();
        columns.push((
            format!("{name} at"),
            Designation::X,
            padded(vec![v, v], rows),
        ));
        columns.push((name.into(), Designation::Y, padded(vec![0.0, y1], rows)));
        series.push(Series {
            x: at,
            y: at + 1,
            look: Look::Dashed,
            color: LIMIT,
        });
        notes.push(Note {
            x: v + 0.012 * (x1 - x0),
            y: y1 * 0.94,
            text: name.into(),
            centred: false,
        });
    }
    Ok(Figure {
        sheet: "Histogram".into(),
        columns,
        label: format!("Capability of {title}"),
        x_title: title.into(),
        y_title: "Count".into(),
        series,
        x: (x0, x1),
        y: (y0, y1),
        names: None,
        notes,
        shapes: Vec::new(),
        above: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::Column;

    fn var(name: &str, v: &[f64]) -> Var {
        let c = Column {
            name: name.into(),
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        };
        Var::of(&c, 0..v.len())
    }

    fn fact(r: &Report, name: &str) -> f64 {
        match r.facts.iter().find(|f| f.0 == name) {
            Some((_, Val::N(v))) => *v,
            other => panic!("{name}: {other:?}"),
        }
    }

    /// NIST/SEMATECH e-Handbook 6.3.2.2, individuals chart of the flow rate data:
    /// mean 50.81, mean moving range 1.8778, UCL 55.8041, LCL 45.8159.
    #[test]
    fn the_nist_individuals_example() {
        let flow = [49.6, 47.6, 49.9, 51.3, 47.8, 51.2, 52.6, 52.4, 53.6, 52.1];
        let (q, r) = run(&[var("B", &flow)], &[Designation::Y], &Settings::default()).unwrap();
        assert!(q.why.starts_with("I-MR"), "{}", q.why);
        assert!((fact(&r, "Centre line") - 50.81).abs() < 1e-9);
        assert!((fact(&r, "Mean moving range") - 1.8778).abs() < 5e-5);
        // The handbook rounds 3 / 1.128 to 2.66.
        assert!((fact(&r, "Upper control limit") - 55.8041).abs() < 3e-3);
        assert!((fact(&r, "Lower control limit") - 45.8159).abs() < 3e-3);
        assert_eq!(r.figures.len(), 2);
        assert!(r.figures.iter().all(|f| f.preview().is_some()));
    }

    #[test]
    fn the_subgroup_size_picks_the_chart() {
        let x: Vec<f64> = (0..90)
            .map(|i| 10.0 + f64::from(i * 37 % 11) * 0.1)
            .collect();
        for (size, name) in [(1, "I-MR"), (2, "X-bar R"), (8, "X-bar R"), (9, "X-bar S")] {
            let s = Settings {
                size,
                ..Settings::default()
            };
            let (q, r) = run(&[var("B", &x)], &[Designation::Y], &s).unwrap();
            assert!(q.why.starts_with(name), "{size}: {}", q.why);
            // Rows that do not fill a subgroup are named.
            assert_eq!(
                r.checks.iter().any(|c| c.contains("left out")),
                90 % size > 0,
                "{size}"
            );
        }
    }

    #[test]
    fn a_column_of_subgroup_numbers_and_rows_as_subgroups_agree() {
        let by: Vec<f64> = (0..12).map(|i| f64::from(i / 3)).collect();
        let x: Vec<f64> = (0..12).map(|i| f64::from(i * 7 % 5) + 3.0).collect();
        let d = [Designation::X, Designation::Y];
        let vars = [var("A", &by), var("B", &x)];
        let (q, a) = run(&vars, &d, &Settings::default()).unwrap();
        assert_eq!(q.grouping, Grouping::Column(0));
        let cols: Vec<Var> = (0..3)
            .map(|k| var("C", &(0..4).map(|g| x[g * 3 + k]).collect::<Vec<_>>()))
            .collect();
        let (q, b) = run(&cols, &[Designation::Y; 3], &Settings::default()).unwrap();
        assert_eq!(q.grouping, Grouping::Rows);
        for name in ["Centre line", "Upper control limit", "Mean range"] {
            assert!((fact(&a, name) - fact(&b, name)).abs() < 1e-12, "{name}");
        }
    }

    #[test]
    fn a_process_out_of_control_says_so_beside_capability() {
        let mut x: Vec<f64> = (0..30).map(|i| 10.0 + f64::from(i * 7 % 5) * 0.1).collect();
        x[20] = 14.0;
        let s = Settings {
            lsl: Some(9.0),
            usl: Some(12.0),
            ..Settings::default()
        };
        let (q, r) = run(&[var("B", &x)], &[Designation::Y], &s).unwrap();
        assert!(q.warnings[0].contains("not in control"), "{:?}", q.warnings);
        assert!(q.warnings[0].contains("mean little"));
        assert!(q.warnings[1].contains("not normally"), "{:?}", q.warnings);
        assert!(
            q.broken
                .iter()
                .any(|b| b.starts_with("Individuals, row 21:"))
        );
        assert!(r.tables.iter().any(|t| t.name == "Capability"));
        assert_eq!(r.figures.len(), 3);
    }

    #[test]
    fn what_cannot_be_charted_is_a_sentence() {
        let d = [Designation::Y; 2];
        assert!(run(&[var("B", &[])], &d, &Settings::default()).is_err());
        assert!(run(&[var("B", &[1.0])], &d, &Settings::default()).is_err());
        assert!(run(&[var("B", &[2.0; 8])], &d, &Settings::default()).is_err());
        let s = Settings {
            grouping: Some(Grouping::Size),
            ..Settings::default()
        };
        let two = [var("B", &[1.0, 2.0]), var("C", &[2.0, 3.0])];
        assert!(run(&two, &d, &s).unwrap_err().contains("Rows"));
        // A hole inside a subgroup: its limits would differ.
        let s = Settings {
            size: 2,
            ..Settings::default()
        };
        let holed = [1.0, 2.0, MISSING, 3.0, 4.0, 5.0];
        assert!(run(&[var("B", &holed)], &d, &s).is_err());
        let s = Settings {
            lsl: Some(3.0),
            usl: Some(1.0),
            ..Settings::default()
        };
        assert!(run(&[var("B", &[1.0, 2.0, 4.0, 3.0])], &d, &s).is_err());
    }
}
