//! Statistics on selected worksheet columns: what the data are, which tests fit, and what a
//! result says. Pure: it reads copies of the columns, calls `exodus-stats` and gives back
//! text, tables and columns to add. `analysisview.rs` draws it in the inspector.

use crate::numfmt;
use crate::statgraph::{self, Figure};
use exodus_model::{Cell, Column, ColumnData, Designation, MISSING, is_missing};
use exodus_stats as st;
use exodus_stats::{Alternative, CheckKind, Df, Posthoc, Test};
use std::ops::Range;

/// The confidence level of every interval.
pub const LEVEL: f64 = 0.95;
const ALPHA: f64 = 0.05;
/// k-means always starts from this seed, so a result repeats.
const SEED: u64 = 1;
/// More groups than this are a continuous column picked as labels by mistake.
const MAX_GROUPS: usize = 200;

/// One selected column, copied out of its sheet.
#[derive(Clone, Debug, Default)]
pub struct Var {
    /// Short name, as in the grid header.
    pub name: String,
    /// Long name, else the short one.
    pub title: String,
    /// The title with its unit, for an axis.
    pub axis: String,
    /// Per row: the number, or [`MISSING`] for anything that is none (and masked rows).
    pub num: Vec<f64>,
    /// Per row the text of a label, filled only for a column that holds text.
    text: Vec<String>,
    pub numbers: usize,
    pub texts: usize,
    pub masked: usize,
}

impl Var {
    pub fn of(c: &Column, rows: Range<usize>) -> Var {
        let top = match &c.data {
            ColumnData::Numeric(v) => v.len(),
            ColumnData::Text(v) => v.len(),
            ColumnData::Mixed(v) => v.len(),
        };
        let rows = rows.start.min(top)..rows.end.min(top);
        let mut v = Var {
            name: c.name.clone(),
            title: if c.long_name.is_empty() {
                c.name.clone()
            } else {
                c.long_name.clone()
            },
            masked: c.mask.count_in(rows.clone()),
            axis: crate::newgraph::title(c),
            ..Var::default()
        };
        let keep = |r: usize| v.masked == 0 || !c.mask.contains(r);
        let number = |x: f64| {
            if is_missing(x) || x.is_nan() {
                MISSING
            } else {
                x
            }
        };
        let (mut num, mut text, mut texts) = (Vec::with_capacity(rows.len()), Vec::new(), 0);
        match &c.data {
            ColumnData::Numeric(d) => {
                for r in rows {
                    num.push(if keep(r) { number(d[r]) } else { MISSING });
                }
            }
            ColumnData::Text(d) => {
                for r in rows {
                    let s = if keep(r) { d[r].clone() } else { String::new() };
                    texts += usize::from(!s.is_empty());
                    text.push(s);
                    num.push(MISSING);
                }
            }
            ColumnData::Mixed(d) => {
                for r in rows {
                    let (x, s) = match &d[r] {
                        _ if !keep(r) => (MISSING, String::new()),
                        Cell::Number(x) => (number(*x), String::new()),
                        Cell::Text(s) => {
                            texts += 1;
                            (MISSING, s.clone())
                        }
                        Cell::Empty => (MISSING, String::new()),
                    };
                    num.push(x);
                    text.push(s);
                }
            }
        }
        v.numbers = num.iter().filter(|&&x| !is_missing(x)).count();
        (v.num, v.text, v.texts) = (num, text, texts);
        v
    }

    /// A column that names groups: more text than numbers.
    pub fn is_label(&self) -> bool {
        self.texts > self.numbers
    }

    /// The label of a row; empty when the cell is empty, missing or masked.
    pub(crate) fn label(&self, row: usize) -> String {
        if let Some(s) = self.text.get(row)
            && !s.is_empty()
        {
            return s.clone();
        }
        match self.num.get(row) {
            Some(&x) if !is_missing(x) => numfmt::value(x),
            _ => String::new(),
        }
    }

    /// Text cells of a column that is read as numbers.
    fn skipped_text(&self) -> usize {
        if self.is_label() { 0 } else { self.texts }
    }
}

/// What the user says the data are, or what is asked of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Question {
    #[default]
    Groups,
    Paired,
    Factors,
    Value,
    Relation,
    Counts,
    Matrix,
    Pca,
    Clusters,
    Roc,
    Survival,
}

impl Question {
    pub const ALL: [Question; 11] = [
        Question::Groups,
        Question::Paired,
        Question::Factors,
        Question::Value,
        Question::Relation,
        Question::Counts,
        Question::Matrix,
        Question::Pca,
        Question::Clusters,
        Question::Roc,
        Question::Survival,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Question::Groups => "Independent groups",
            Question::Paired => "Paired rows",
            Question::Factors => "Two factors",
            Question::Value => "Against a value",
            Question::Relation => "Relation",
            Question::Counts => "Counts",
            Question::Matrix => "Correlations",
            Question::Pca => "PCA",
            Question::Clusters => "Clusters",
            Question::Roc => "ROC curve",
            Question::Survival => "Survival",
        }
    }

    /// The word scripts address it by.
    pub fn id(self) -> &'static str {
        match self {
            Question::Groups => "groups",
            Question::Paired => "paired",
            Question::Factors => "factors",
            Question::Value => "value",
            Question::Relation => "relation",
            Question::Counts => "counts",
            Question::Matrix => "matrix",
            Question::Pca => "pca",
            Question::Clusters => "clusters",
            Question::Roc => "roc",
            Question::Survival => "survival",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Question::Groups => {
                "Each column is a separate group of subjects, or one column of values and one of group names"
            }
            Question::Paired => "Each row is one subject measured under every column",
            Question::Factors => {
                "One column of values and two columns naming the levels of two factors"
            }
            Question::Value => "One column compared with a value you type",
            Question::Relation => "Two columns measured on the same rows: do they move together?",
            Question::Counts => "The cells are counts (a column of counts, or a table of them)",
            Question::Matrix => "The correlation of every pair of columns",
            Question::Pca => "Principal components of the columns",
            Question::Clusters => "k-means clusters of the rows",
            Question::Roc => "A score column and a column with two classes",
            Question::Survival => {
                "A time column, a column of 1 (event) and 0 (censored), and optionally a group column"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestId {
    WelchT,
    StudentT,
    MannWhitney,
    KsTwo,
    BrownForsythe,
    FVariances,
    Bartlett,
    WelchAnova,
    Anova,
    Kruskal,
    PairedT,
    Wilcoxon,
    Sign,
    RmAnova,
    Friedman,
    TwoWay,
    OneT,
    OneWilcoxon,
    OneSign,
    Pearson,
    Spearman,
    Kendall,
    ChiIndependence,
    ChiYates,
    Fisher,
    ChiFit,
    Matrix,
    Pca,
    KMeans,
    Roc,
    Survival,
}

impl TestId {
    pub fn name(self) -> &'static str {
        match self {
            TestId::WelchT => "Welch t-test",
            TestId::StudentT => "Student t-test",
            TestId::MannWhitney => "Mann-Whitney U",
            TestId::KsTwo => "Kolmogorov-Smirnov",
            TestId::BrownForsythe => "Brown-Forsythe (spread)",
            TestId::FVariances => "F test (variances)",
            TestId::Bartlett => "Bartlett (spread)",
            TestId::WelchAnova => "Welch ANOVA",
            TestId::Anova => "One-way ANOVA",
            TestId::Kruskal => "Kruskal-Wallis",
            TestId::PairedT => "Paired t-test",
            TestId::Wilcoxon => "Wilcoxon signed rank",
            TestId::Sign => "Sign test",
            TestId::RmAnova => "Repeated measures ANOVA",
            TestId::Friedman => "Friedman",
            TestId::TwoWay => "Two-way ANOVA",
            TestId::OneT => "One-sample t-test",
            TestId::OneWilcoxon => "Wilcoxon signed rank",
            TestId::OneSign => "Sign test",
            TestId::Pearson => "Pearson correlation",
            TestId::Spearman => "Spearman correlation",
            TestId::Kendall => "Kendall correlation",
            TestId::ChiIndependence => "Chi-square test",
            TestId::ChiYates => "Chi-square, Yates",
            TestId::Fisher => "Fisher exact",
            TestId::ChiFit => "Chi-square goodness of fit",
            TestId::Matrix => "Correlation matrix",
            TestId::Pca => "Principal components",
            TestId::KMeans => "k-means",
            TestId::Roc => "ROC analysis",
            TestId::Survival => "Kaplan-Meier",
        }
    }

    pub fn id(self) -> String {
        format!("{self:?}").to_ascii_lowercase()
    }

    /// The test has a direction.
    pub fn one_sided(self) -> bool {
        matches!(
            self,
            TestId::WelchT
                | TestId::StudentT
                | TestId::MannWhitney
                | TestId::FVariances
                | TestId::PairedT
                | TestId::Wilcoxon
                | TestId::Sign
                | TestId::OneT
                | TestId::OneWilcoxon
                | TestId::OneSign
                | TestId::Fisher
        )
    }
}

/// The choices beside the question and the test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub alternative: Alternative,
    /// The value of "Against a value".
    pub mu: f64,
    /// The pairwise method; `None`: the one that fits the test.
    pub posthoc: Option<Posthoc>,
    /// Two columns as values and group names instead of as two groups. `None`: as the data
    /// look.
    pub long: Option<bool>,
    pub k: usize,
    /// PCA and clusters on standardized columns.
    pub standardize: bool,
    pub rank: st::Correlation,
    /// ROC: a higher score means the positive class.
    pub higher: bool,
    /// ROC: which of the two classes counts as positive.
    pub swap: bool,
    /// The column whose distribution is shown.
    pub column: usize,
    pub bins: Bins,
    /// The kernel density curve over the histogram, and its bandwidth rule.
    pub density: bool,
    pub bandwidth: st::Bandwidth,
    /// Which pairs of groups get a bracket (bit `i` is pair `i` of [`Compared::pairs`]).
    pub ticked: u64,
    /// Brackets say stars, else p values.
    pub stars: bool,
    pub quality: crate::quality::Settings,
}

/// The rule a histogram takes its bins from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bins {
    #[default]
    Sturges,
    Scott,
    FreedmanDiaconis,
}

impl Bins {
    pub const ALL: [(Bins, &str); 3] = [
        (Bins::Sturges, "Sturges"),
        (Bins::Scott, "Scott"),
        (Bins::FreedmanDiaconis, "Freedman-Diaconis"),
    ];
}

impl Default for Options {
    fn default() -> Self {
        Options {
            alternative: Alternative::TwoSided,
            mu: 0.0,
            posthoc: None,
            long: None,
            k: 3,
            standardize: true,
            rank: st::Correlation::Pearson,
            higher: true,
            swap: false,
            column: 0,
            bins: Bins::Sturges,
            density: false,
            bandwidth: st::Bandwidth::Scott,
            ticked: 0,
            stars: true,
            quality: crate::quality::Settings::default(),
        }
    }
}

pub const POSTHOCS: [(Posthoc, &str); 8] = [
    (Posthoc::Tukey, "Tukey"),
    (Posthoc::GamesHowell, "Games-Howell"),
    (Posthoc::Dunnett(0), "Dunnett"),
    (Posthoc::Bonferroni, "Bonferroni"),
    (Posthoc::Holm, "Holm"),
    (Posthoc::Sidak, "Sidak"),
    (Posthoc::Scheffe, "Scheffe"),
    (Posthoc::FisherLsd, "Fisher LSD"),
];

/// The columns, split into label columns and value columns in their order.
fn split(vars: &[Var]) -> (Vec<&Var>, Vec<&Var>) {
    vars.iter().partition(|v| v.is_label())
}

/// Whether two columns are read as values with group names.
pub fn long_form(vars: &[Var], o: &Options) -> bool {
    vars.len() == 2 && (vars.iter().any(Var::is_label) || o.long == Some(true))
}

/// Why a question cannot be asked of these columns.
pub fn refusal(q: Question, vars: &[Var]) -> Option<&'static str> {
    let (labels, values) = split(vars);
    let n = values.len();
    let no = |ok: bool, why| (!ok).then_some(why);
    match q {
        Question::Groups => no(
            n >= 2 && labels.is_empty() || n == 1 && labels.len() == 1,
            "Select two or more number columns, or one number column and one of group names",
        ),
        Question::Paired => no(
            n >= 2 && labels.is_empty(),
            "Select two or more number columns with one subject per row",
        ),
        Question::Factors => no(
            vars.len() == 3 && n >= 1,
            "Select a value column and two factor columns",
        ),
        Question::Value => no(n == 1 && labels.is_empty(), "Select one number column"),
        Question::Relation => no(n == 2 && labels.is_empty(), "Select two number columns"),
        Question::Counts => no(
            n >= 1 && labels.len() <= 1 && counts(&values),
            "Select columns of counts (whole numbers, none below zero)",
        ),
        Question::Matrix => no((2..=30).contains(&n), "Select 2 to 30 number columns"),
        Question::Pca | Question::Clusters => no(n >= 2, "Select two or more number columns"),
        Question::Roc => no(
            vars.len() == 2 && n >= 1,
            "Select a score column and a column with two classes",
        ),
        Question::Survival => no(
            (2..=3).contains(&vars.len()) && n >= 2,
            "Select a time column, a 1/0 event column and optionally a group column",
        ),
    }
}

fn counts(values: &[&Var]) -> bool {
    values.iter().all(|v| {
        v.numbers > 0
            && v.num
                .iter()
                .all(|&x| is_missing(x) || x >= 0.0 && x.fract() == 0.0 && x < 1e15)
    })
}

/// The question the selection most likely asks, until the user says.
pub fn guess(vars: &[Var], designations: &[Designation]) -> Question {
    let (labels, values) = split(vars);
    match (labels.len(), values.len()) {
        (2, 1) => Question::Factors,
        (0, 1) => Question::Value,
        (0, 2) if designations == [Designation::X, Designation::Y] => Question::Relation,
        _ => Question::Groups,
    }
}

/// The groups of a comparison: names, values, and the rows left out for having no label.
struct Groups {
    names: Vec<String>,
    values: Vec<Vec<f64>>,
    unlabelled: usize,
}

impl Groups {
    fn of(vars: &[Var], o: &Options) -> Result<Groups, String> {
        if !long_form(vars, o) {
            return Ok(Groups {
                names: vars.iter().map(|v| v.title.clone()).collect(),
                values: vars.iter().map(|v| v.num.clone()).collect(),
                unlabelled: 0,
            });
        }
        let (label, value) = match vars.iter().position(Var::is_label) {
            Some(i) => (&vars[i], &vars[1 - i]),
            None => (&vars[1], &vars[0]),
        };
        let rows = value.num.len().max(label.num.len());
        let (mut v, mut l, mut unlabelled) = (Vec::new(), Vec::new(), 0);
        for r in 0..rows {
            let x = value.num.get(r).copied().unwrap_or(MISSING);
            let name = label.label(r);
            if name.is_empty() {
                unlabelled += usize::from(!is_missing(x));
                continue;
            }
            v.push(x);
            l.push(name);
        }
        let split = st::split_by(&v, &l).map_err(|e| e.to_string())?;
        if split.len() > MAX_GROUPS {
            return Err(format!(
                "{} names {} groups; more than {MAX_GROUPS} are not compared.",
                label.title,
                split.len()
            ));
        }
        let (names, values) = split.into_iter().unzip();
        Ok(Groups {
            names,
            values,
            unlabelled,
        })
    }

    fn len(&self) -> usize {
        self.names.len()
    }

    fn refs(&self) -> Vec<&[f64]> {
        self.values.iter().map(Vec::as_slice).collect()
    }
}

/// What the list of tests depends on: the groups of a comparison, and the number columns of
/// a selection and their fullest length.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub groups: usize,
    pub values: usize,
    pub rows: usize,
}

impl Shape {
    pub fn of(vars: &[Var], o: &Options) -> Shape {
        let (_, values) = split(vars);
        Shape {
            groups: Groups::of(vars, o).map_or(0, |g| g.len()),
            values: values.len(),
            rows: values.iter().map(|v| v.numbers).max().unwrap_or(0),
        }
    }
}

/// Columns padded with missing values to one length.
fn padded(vars: &[&Var]) -> Vec<Vec<f64>> {
    let rows = vars.iter().map(|v| v.num.len()).max().unwrap_or(0);
    vars.iter()
        .map(|v| {
            let mut c = v.num.clone();
            c.resize(rows, MISSING);
            c
        })
        .collect()
}

fn refs(c: &[Vec<f64>]) -> Vec<&[f64]> {
    c.iter().map(Vec::as_slice).collect()
}

/// The tests that fit, the recommended one first, and why it is recommended.
pub fn tests(q: Question, shape: Shape) -> (Vec<TestId>, &'static str) {
    use TestId::*;
    match q {
        Question::Groups if shape.groups == 2 => (
            vec![
                WelchT,
                StudentT,
                MannWhitney,
                KsTwo,
                BrownForsythe,
                FVariances,
                Bartlett,
            ],
            "Recommended: it compares means without assuming equal spread.",
        ),
        Question::Groups => (
            vec![WelchAnova, Anova, Kruskal, BrownForsythe, Bartlett],
            "Recommended: it compares means without assuming equal spread.",
        ),
        Question::Paired if shape.values == 2 => (
            vec![PairedT, Wilcoxon, Sign],
            "Recommended: it tests the mean of the differences row by row.",
        ),
        Question::Paired => (
            vec![RmAnova, Friedman],
            "Recommended: it compares means, corrected for unequal sphericity.",
        ),
        Question::Factors => (
            vec![TwoWay],
            "Both factors and their interaction, type III sums of squares.",
        ),
        Question::Value => (
            vec![OneT, OneWilcoxon, OneSign],
            "Recommended: it tests the mean against the value.",
        ),
        Question::Relation => (
            vec![Pearson, Spearman, Kendall],
            "Recommended: it measures a straight-line relation.",
        ),
        Question::Counts => {
            if shape.values < 2 {
                (
                    vec![ChiFit],
                    "Tests whether the counts are spread evenly over the rows.",
                )
            } else if shape.values == 2 && shape.rows == 2 {
                (
                    vec![Fisher, ChiIndependence, ChiYates],
                    "Recommended: it is exact for a 2 by 2 table.",
                )
            } else {
                (
                    vec![ChiIndependence],
                    "Tests whether rows and columns are independent.",
                )
            }
        }
        Question::Matrix => (
            vec![Matrix],
            "Every pair of columns, pairwise complete rows.",
        ),
        Question::Pca => (vec![Pca], "Rows with a missing value are left out."),
        Question::Clusters => (
            vec![KMeans],
            "Best of 10 starts from a fixed seed, so it repeats.",
        ),
        Question::Roc => (vec![Roc], "Area under the curve with DeLong's interval."),
        Question::Survival => (
            vec![Survival],
            "Kaplan-Meier curves; groups are compared by the log-rank test.",
        ),
    }
}

/// A value of a result: shown in the inspector and written to a sheet with every digit.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    T(String),
    N(f64),
    P(f64),
    None,
}

impl Val {
    pub fn shown(&self) -> String {
        match self {
            Val::T(s) => s.clone(),
            // A count or a degree of freedom is shown whole, never rounded.
            Val::N(v) if v.fract() == 0.0 && v.abs() < 1e12 => format!("{v}"),
            Val::N(v) => numfmt::sig(*v, 5),
            Val::P(p) => p_text(*p),
            Val::None => String::new(),
        }
    }

    fn cell(&self) -> Cell {
        match self {
            Val::T(s) if s.is_empty() => Cell::Empty,
            Val::T(s) => Cell::Text(s.clone()),
            Val::N(v) | Val::P(v) if v.is_finite() => Cell::Number(*v),
            Val::N(v) | Val::P(v) => Cell::Text(numfmt::value(*v)),
            Val::None => Cell::Empty,
        }
    }
}

/// p as a number: three digits, in powers of ten when small.
pub fn p_text(p: f64) -> String {
    if p == 0.0 {
        "below 1e-300".into()
    } else if p < 1e-4 {
        format!("{p:.2e}")
    } else {
        numfmt::sig(p, 3)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    /// Sheet name.
    pub name: &'static str,
    /// What the inspector writes over it.
    pub title: String,
    pub head: Vec<String>,
    pub rows: Vec<Vec<Val>>,
    /// Columns after the first that the narrow inspector shows.
    pub show: Vec<usize>,
}

/// Columns of one sheet to add beside the result: a curve, scores, clusters.
#[derive(Clone, Debug)]
pub struct Data {
    pub name: &'static str,
    pub columns: Vec<(String, Designation, ColumnData)>,
}

/// The groups of a comparison and the p value of each compared pair, for brackets.
#[derive(Clone, Debug, Default)]
pub struct Compared {
    pub names: Vec<String>,
    pub values: Vec<Vec<f64>>,
    /// Group indices and the p value (adjusted where there are more than two groups).
    pub pairs: Vec<(usize, usize, f64)>,
    /// The test the p values come from.
    pub method: String,
    /// What the values are, for the y axis.
    pub title: String,
}

/// A correlation matrix, for the picture in the inspector.
#[derive(Clone, Debug)]
pub struct Matrix {
    pub names: Vec<String>,
    /// `None` where a pair has no coefficient.
    pub r: Vec<Vec<Option<f64>>>,
    pub symbol: &'static str,
}

/// The graph a result can make from its data sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum Plot {
    Qq,
    Scores,
    Clusters,
    Roc,
    Survival,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub title: String,
    /// The result in one plain sentence.
    pub sentence: String,
    pub facts: Vec<(String, Val)>,
    pub tables: Vec<Table>,
    pub checks: Vec<String>,
    /// What a check suggests instead. Nothing is switched.
    pub advice: Vec<String>,
    pub data: Option<Data>,
    pub plot: Option<(Plot, String, String)>,
    /// Graphs with data sheets of their own.
    pub figures: Vec<Figure>,
    pub compared: Option<Compared>,
    pub matrix: Option<Matrix>,
}

impl Report {
    /// The sentence and the tables as text, tab separated.
    pub fn text(&self) -> String {
        let mut out = format!("{}\n{}\n\n", self.title, self.sentence);
        for (k, v) in &self.facts {
            out.push_str(&format!("{k}\t{}\n", v.shown()));
        }
        for t in &self.tables {
            out.push_str(&format!("\n{}\n{}\n", t.title, t.head.join("\t")));
            for r in &t.rows {
                let r: Vec<String> = r.iter().map(Val::shown).collect();
                out.push_str(&format!("{}\n", r.join("\t")));
            }
        }
        for c in self.checks.iter().chain(&self.advice) {
            out.push_str(&format!("\n{c}"));
        }
        out
    }

    /// The sheets of the new workbook: the result, its tables and its data. `about` says the
    /// test, the columns and the options.
    pub fn sheets(&self, about: &str) -> Vec<(String, Vec<Column>)> {
        let col = |name: usize, long: &str, d: Designation, data: ColumnData| Column {
            name: letters(name),
            long_name: long.to_string(),
            designation: d,
            data,
            ..Column::default()
        };
        let text = |v: Vec<String>| ColumnData::Text(v);
        let mut quantity = vec!["Result".to_string()];
        let mut value = vec![Cell::Text(self.sentence.clone())];
        for (k, v) in &self.facts {
            quantity.push(k.clone());
            value.push(v.cell());
        }
        for c in &self.checks {
            quantity.push("Check".into());
            value.push(Cell::Text(c.clone()));
        }
        for a in &self.advice {
            quantity.push("Note".into());
            value.push(Cell::Text(a.clone()));
        }
        let mut first = col(0, "Quantity", Designation::X, text(quantity));
        first.comments = about.to_string();
        let mut out = vec![(
            "Result".to_string(),
            vec![first, col(1, "Value", Designation::Y, data_of(value))],
        )];
        for t in &self.tables {
            let columns = t
                .head
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    let cells: Vec<Cell> = t
                        .rows
                        .iter()
                        .map(|r| r.get(i).map_or(Cell::Empty, Val::cell))
                        .collect();
                    let mut c = col(i, h, designation(i), data_of(cells));
                    if i == 0 {
                        c.comments = about.to_string();
                    }
                    c
                })
                .collect();
            out.push((t.name.to_string(), columns));
        }
        if let Some(d) = &self.data {
            let columns = d
                .columns
                .iter()
                .enumerate()
                .map(|(i, (long, des, data))| {
                    let mut c = col(i, long, *des, data.clone());
                    if i == 0 {
                        c.comments = about.to_string();
                    }
                    c
                })
                .collect();
            out.push((d.name.to_string(), columns));
        }
        for f in &self.figures {
            out.push((f.sheet.clone(), statgraph::sheet_columns(f, about)));
        }
        out
    }
}

fn designation(i: usize) -> Designation {
    if i == 0 {
        Designation::X
    } else {
        Designation::Y
    }
}

pub(crate) fn letters(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8_lossy(&s).into_owned()
}

/// The narrowest column data that holds the cells.
fn data_of(cells: Vec<Cell>) -> ColumnData {
    if cells
        .iter()
        .all(|c| matches!(c, Cell::Number(_) | Cell::Empty))
    {
        ColumnData::Numeric(
            cells
                .iter()
                .map(|c| match c {
                    Cell::Number(v) => *v,
                    _ => MISSING,
                })
                .collect(),
        )
    } else if cells
        .iter()
        .all(|c| matches!(c, Cell::Text(_) | Cell::Empty))
    {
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
        ColumnData::Mixed(cells)
    }
}

fn numbers(v: Vec<f64>) -> ColumnData {
    ColumnData::Numeric(v)
}

fn e(err: st::Error) -> String {
    err.to_string()
}

fn t(s: impl Into<String>) -> Val {
    Val::T(s.into())
}

fn opt(v: Option<f64>) -> Val {
    v.map_or(Val::None, Val::N)
}

fn interval(facts: &mut Vec<(String, Val)>, of: &str, ci: Option<st::Interval>) {
    if let Some(ci) = ci {
        let pct = (ci.level * 100.0).round();
        facts.push((format!("{pct}% CI of {of}, lower"), Val::N(ci.lo)));
        facts.push((format!("{pct}% CI of {of}, upper"), Val::N(ci.hi)));
    }
}

fn method(test: &Test) -> &'static str {
    match test.method {
        st::Method::Exact => "exact distribution",
        st::Method::NormalApproximation => "normal approximation",
        st::Method::Distribution => match test.statistic_name {
            "t" => "t distribution",
            "F" => "F distribution",
            _ => "chi-square distribution",
        },
        st::Method::Approximation => "published approximation",
    }
}

/// The numbers every test carries, `names` naming its groups.
fn facts_of(test: &Test, names: &[String]) -> Vec<(String, Val)> {
    let mut f = vec![
        (
            format!("Statistic {}", test.statistic_name),
            Val::N(test.statistic),
        ),
        match test.df {
            Df::None => ("df".into(), t("none")),
            Df::One(a) => ("df".into(), Val::N(a)),
            Df::Two(a, b) => (
                "df".into(),
                t(format!("{}, {}", numfmt::sig(a, 5), numfmt::sig(b, 5))),
            ),
        },
        ("p".into(), Val::P(test.p)),
    ];
    if let Some(est) = &test.estimate {
        f.push((capital(est.name), Val::N(est.value)));
        interval(&mut f, est.name, est.ci);
    }
    // A correlation is its own effect size: it is listed once.
    if let Some(est) = &test.effect
        && test.estimate.as_ref().is_none_or(|e| e.name != est.name)
    {
        f.push((capital(est.name), Val::N(est.value)));
        interval(&mut f, est.name, est.ci);
    }
    let n = if names.len() == test.n.len() && test.n.len() > 1 {
        names
            .iter()
            .zip(&test.n)
            .map(|(a, b)| format!("{a}: {b}"))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        test.n
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    f.push((
        "n used".into(),
        match test.n[..] {
            [n] => Val::N(n as f64),
            _ => t(n),
        },
    ));
    f.push(("Left out".into(), Val::N(test.missing as f64)));
    f.push(("p from".into(), t(method(test))));
    f
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The assumption checks as sentences.
fn check_lines(checks: &[st::Check], names: &[String]) -> Vec<String> {
    checks
        .iter()
        .map(|c| {
            let who = c
                .group
                .and_then(|g| names.get(g))
                .map_or(String::new(), |n| format!(" of {n}"));
            let what = match c.kind {
                CheckKind::Normality => "Normality",
                CheckKind::EqualVariance => "Equal spread (Brown-Forsythe)",
                CheckKind::VarianceRatio => "Largest over smallest variance",
                CheckKind::Sphericity => "Sphericity (Greenhouse-Geisser epsilon)",
                CheckKind::ExpectedCount => "Smallest expected count",
                CheckKind::Ties => "Tied values",
                CheckKind::ZeroDifferences => "Zero differences dropped",
            };
            let Some(s) = c.statistic else {
                return format!("{what}{who}: could not be checked.");
            };
            let mut line = format!("{what}{who}: {}", numfmt::sig(s, 4));
            if let Some(p) = c.p {
                line.push_str(&format!(", p = {}", p_text(p)));
            }
            match (c.kind, c.holds) {
                (CheckKind::Normality, Some(true)) => line.push_str(" (not rejected)"),
                (CheckKind::Normality, Some(false)) => line.push_str(" (rejected)"),
                (CheckKind::EqualVariance, Some(true)) => line.push_str(" (not rejected)"),
                (CheckKind::EqualVariance, Some(false)) => line.push_str(" (rejected)"),
                (CheckKind::ExpectedCount, Some(false)) => line.push_str(" (below 5)"),
                _ => {}
            }
            line.push('.');
            line
        })
        .collect()
}

/// What a failed check suggests. The test chosen stays.
fn advice(id: TestId, checks: &[st::Check]) -> Vec<String> {
    let fails = |k: CheckKind| checks.iter().any(|c| c.kind == k && c.holds == Some(false));
    let mut out = Vec::new();
    let other = match id {
        TestId::WelchT | TestId::StudentT => Some(TestId::MannWhitney),
        TestId::Anova | TestId::WelchAnova => Some(TestId::Kruskal),
        TestId::PairedT | TestId::OneT => Some(TestId::Wilcoxon),
        TestId::RmAnova => Some(TestId::Friedman),
        TestId::Pearson => Some(TestId::Spearman),
        _ => None,
    };
    if fails(CheckKind::Normality)
        && let Some(o) = other
    {
        out.push(format!(
            "Normality is rejected; {} does not assume it.",
            o.name()
        ));
    }
    if fails(CheckKind::EqualVariance) {
        match id {
            TestId::StudentT => {
                out.push("Equal spread is rejected; Welch does not assume it.".into())
            }
            TestId::Anova => {
                out.push("Equal spread is rejected; Welch ANOVA does not assume it.".into())
            }
            _ => {}
        }
    }
    if fails(CheckKind::ExpectedCount) && matches!(id, TestId::ChiIndependence) {
        out.push(
            "An expected count is below 5; Fisher exact (2 by 2) does not need large counts."
                .into(),
        );
    }
    out
}

/// "A" or "A, B and C".
fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [head @ .., last] if names.len() <= 4 => format!("{} and {last}", head.join(", ")),
        _ => format!("the {} groups", names.len()),
    }
}

fn pv(p: f64) -> String {
    if p == 0.0 {
        "p below 1e-300".into()
    } else {
        format!("p = {}", p_text(p))
    }
}

fn with_ci(est: &st::Estimate) -> String {
    let mut s = numfmt::sig(est.value, 4);
    if let Some(ci) = est.ci {
        let side = |v: f64| {
            if v.is_finite() {
                numfmt::sig(v, 4)
            } else if v < 0.0 {
                "minus infinity".into()
            } else {
                "infinity".into()
            }
        };
        s.push_str(&format!(
            " ({}% CI {} to {})",
            (ci.level * 100.0).round(),
            side(ci.lo),
            side(ci.hi)
        ));
    }
    s
}

/// The sentence of a comparison of two samples, `a` against `b`.
fn two_sentence(id: TestId, test: &Test, a: &str, b: &str) -> String {
    let p = test.p;
    let yes = p < ALPHA;
    let (what, est) = match id {
        TestId::WelchT | TestId::StudentT => (
            "mean",
            Some(format!("difference of the means, {a} minus {b},")),
        ),
        TestId::PairedT => (
            "mean",
            Some(format!("mean difference, {a} minus {b} row by row,")),
        ),
        TestId::MannWhitney => ("location", Some(format!("shift, {a} minus {b},"))),
        TestId::Wilcoxon | TestId::Sign => (
            "location",
            Some(format!("typical difference, {a} minus {b},")),
        ),
        TestId::FVariances => (
            "variance",
            Some(format!("ratio of the variances, {a} over {b},")),
        ),
        TestId::KsTwo => ("distribution", None),
        _ => ("spread", None),
    };
    let head = match (test.alternative, yes) {
        (Alternative::TwoSided, true) => format!("{a} and {b} differ in {what}"),
        (Alternative::TwoSided, false) => {
            format!("No difference in {what} between {a} and {b} was detected")
        }
        (Alternative::Greater, true) => format!("{a} is larger than {b} in {what}"),
        (Alternative::Greater, false) => format!("{a} was not shown to be larger than {b}"),
        (Alternative::Less, true) => format!("{a} is smaller than {b} in {what}"),
        (Alternative::Less, false) => format!("{a} was not shown to be smaller than {b}"),
    };
    let tail = match (&test.estimate, est) {
        (Some(v), Some(name)) => format!(": the {name} is {}", with_ci(v)),
        _ => String::new(),
    };
    format!("{head}{tail}, {}.", pv(p))
}

/// The summary of each group beside a comparison.
fn group_table(names: &[String], values: &[Vec<f64>]) -> Table {
    Table {
        name: "Groups",
        title: "Groups".into(),
        head: ["Group", "n", "Mean", "SD", "Median"]
            .map(String::from)
            .to_vec(),
        rows: names
            .iter()
            .zip(values)
            .map(
                |(n, v)| match st::describe(v, st::Quantile::Origin, LEVEL) {
                    Ok(d) => vec![
                        t(n.clone()),
                        Val::N(d.n as f64),
                        Val::N(d.mean),
                        opt(d.sd),
                        Val::N(d.median),
                    ],
                    Err(_) => vec![t(n.clone()), Val::N(0.0)],
                },
            )
            .collect(),
        show: vec![1, 2, 3],
    }
}

fn pairs_table(c: &st::Comparisons, names: &[String], title: String, diff: &str) -> Table {
    let intervals = c.pairs.iter().any(|p| p.ci.is_some());
    let mut head = vec!["Pair".to_string(), diff.to_string()];
    if intervals {
        head.push("95% CI lower".into());
        head.push("95% CI upper".into());
    }
    head.push(c.statistic_name.to_string());
    head.push("p adjusted".into());
    let show = vec![1, head.len() - 1];
    Table {
        name: "Pairwise",
        title,
        rows: c
            .pairs
            .iter()
            .map(|p| {
                let mut r = vec![
                    t(format!("{} - {}", names[p.a], names[p.b])),
                    Val::N(p.diff),
                ];
                if intervals {
                    r.push(opt(p.ci.map(|c| c.lo)));
                    r.push(opt(p.ci.map(|c| c.hi)));
                }
                r.push(Val::N(p.statistic));
                r.push(Val::P(p.p));
                r
            })
            .collect(),
        head,
        show,
    }
}

fn anova_table(rows: &[st::AnovaRow]) -> Table {
    Table {
        name: "ANOVA",
        title: "ANOVA table".into(),
        head: [
            "Source",
            "Sum of squares",
            "df",
            "Mean square",
            "F",
            "p",
            "Partial eta squared",
        ]
        .map(String::from)
        .to_vec(),
        rows: rows
            .iter()
            .map(|r| {
                vec![
                    t(r.source),
                    Val::N(r.ss),
                    Val::N(r.df),
                    opt(r.ms),
                    opt(r.f),
                    r.p.map_or(Val::None, Val::P),
                    opt(r.effect),
                ]
            })
            .collect(),
        show: vec![2, 4, 5],
    }
}

/// Pairs of repeated columns by the paired test, Holm adjusted over the family.
fn paired_pairs(g: &Groups, rank: bool) -> Result<Table, String> {
    let mut rows = Vec::new();
    let mut ps = Vec::new();
    let columns = refs(&g.values);
    // The rows the omnibus test used: complete in every column.
    let used: Vec<usize> = (0..columns.first().map_or(0, |c| c.len()))
        .filter(|&r| columns.iter().all(|c| !st::is_missing(c[r])))
        .collect();
    let complete: Vec<Vec<f64>> = columns
        .iter()
        .map(|c| used.iter().map(|&r| c[r]).collect())
        .collect();
    if complete.len() > 40 {
        return Err("More than 40 columns: pairs are not listed.".into());
    }
    for a in 0..complete.len() {
        for b in a + 1..complete.len() {
            let r = if rank {
                st::wilcoxon_paired(
                    &complete[a],
                    &complete[b],
                    Alternative::TwoSided,
                    st::Compute::Auto,
                    LEVEL,
                )
            } else {
                st::t_test_paired(&complete[a], &complete[b], Alternative::TwoSided, LEVEL)
            };
            let name = t(format!("{} - {}", g.names[a], g.names[b]));
            match r {
                Ok(r) => {
                    ps.push(r.p);
                    rows.push(vec![
                        name,
                        opt(r.estimate.as_ref().map(|e| e.value)),
                        Val::N(r.statistic),
                        Val::P(r.p),
                    ]);
                }
                Err(err) => rows.push(vec![name, t(e(err))]),
            }
        }
    }
    let mut adjusted = st::adjust_p(&ps, st::Adjust::Holm).into_iter();
    for r in &mut rows {
        if let Some(Val::P(p)) = r.get_mut(3) {
            *p = adjusted.next().unwrap_or(*p);
        }
    }
    let (diff, stat) = if rank {
        ("Typical difference", "W+")
    } else {
        ("Mean difference", "t")
    };
    Ok(Table {
        name: "Pairwise",
        title: format!(
            "Pairs: {}, Holm adjusted",
            if rank { "Wilcoxon" } else { "paired t" }
        ),
        head: ["Pair", diff, stat, "p adjusted"]
            .map(String::from)
            .to_vec(),
        rows,
        show: vec![1, 3],
    })
}

/// Everything one comparison needs.
#[derive(Clone, Debug)]
pub struct Request {
    pub vars: Vec<Var>,
    pub question: Question,
    pub test: TestId,
    pub options: Options,
}

impl Request {
    /// The test, the columns and the options, for the comment of the written sheet.
    pub fn about(&self) -> String {
        let cols: Vec<&str> = self.vars.iter().map(|v| v.name.as_str()).collect();
        let mut s = format!(
            "{}; {}; columns {}",
            self.test.name(),
            self.question.name().to_lowercase(),
            cols.join(", ")
        );
        let o = &self.options;
        if self.test.one_sided() {
            s.push_str(match o.alternative {
                Alternative::TwoSided => "; two-sided",
                Alternative::Less => "; one-sided, first smaller",
                Alternative::Greater => "; one-sided, first larger",
            });
        }
        if self.question == Question::Value {
            s.push_str(&format!("; value {}", numfmt::value(o.mu)));
        }
        if matches!(self.test, TestId::Pca | TestId::KMeans) {
            s.push_str(if o.standardize {
                "; standardized columns"
            } else {
                "; columns as they are"
            });
        }
        if self.test == TestId::KMeans {
            s.push_str(&format!("; k = {}, seed {SEED}", o.k));
        }
        s.push_str("; confidence 95%");
        s
    }

    pub fn run(&self) -> Result<Report, String> {
        use TestId::*;
        let o = &self.options;
        let mut report = match self.test {
            WelchT | StudentT | MannWhitney | KsTwo | BrownForsythe | FVariances | Bartlett
            | WelchAnova | Anova | Kruskal => self.groups()?,
            PairedT | Wilcoxon | Sign | RmAnova | Friedman => self.paired()?,
            TwoWay => self.two_way()?,
            OneT | OneWilcoxon | OneSign => self.one_value()?,
            Pearson | Spearman | Kendall => self.relation()?,
            ChiIndependence | ChiYates | Fisher | ChiFit => self.count_test()?,
            Matrix => self.matrix()?,
            Pca => self.pca()?,
            KMeans => self.clusters()?,
            Roc => self.roc(o.higher)?,
            Survival => self.survival()?,
        };
        report.title = self.test.name().to_string();
        let text: usize = self.vars.iter().map(Var::skipped_text).sum();
        let masked: usize = self.vars.iter().map(|v| v.masked).sum();
        if text > 0 {
            report.checks.push(format!(
                "{text} text cells are not numbers and are left out."
            ));
        }
        if masked > 0 {
            report
                .checks
                .push(format!("{masked} masked cells are left out."));
        }
        Ok(report)
    }

    fn test_report(&self, test: &Test, names: &[String]) -> Report {
        Report {
            facts: facts_of(test, names),
            checks: check_lines(&test.checks, names),
            advice: advice(self.test, &test.checks),
            ..Report::default()
        }
    }

    fn groups(&self) -> Result<Report, String> {
        use TestId::*;
        let o = &self.options;
        let g = Groups::of(&self.vars, o)?;
        let refs = g.refs();
        let alt = if self.test.one_sided() {
            o.alternative
        } else {
            Alternative::TwoSided
        };
        let two = || -> Result<(&[f64], &[f64]), String> {
            match refs[..] {
                [a, b] => Ok((a, b)),
                _ => Err(format!(
                    "This test compares two groups; there are {}.",
                    g.len()
                )),
            }
        };
        let mut table = None;
        let mut extra = Vec::new();
        let test = match self.test {
            WelchT | StudentT => {
                let (a, b) = two()?;
                st::t_test_two(a, b, self.test == StudentT, alt, LEVEL)
            }
            MannWhitney => {
                let (a, b) = two()?;
                st::mann_whitney(a, b, alt, st::Compute::Auto, LEVEL)
            }
            KsTwo => {
                let (a, b) = two()?;
                st::kolmogorov_smirnov_two(a, b)
            }
            FVariances => {
                let (a, b) = two()?;
                st::f_test_variances(a, b, alt, LEVEL)
            }
            BrownForsythe => st::levene(&refs, true),
            Bartlett => st::bartlett(&refs),
            WelchAnova => st::anova_welch(&refs),
            Kruskal => st::kruskal_wallis(&refs),
            _ => st::anova_one_way(&refs).map(|a| {
                table = Some(anova_table(&a.table));
                extra = vec![
                    ("Omega squared".to_string(), Val::N(a.omega_squared)),
                    ("Residual SD".to_string(), Val::N(a.residual_sd)),
                ];
                a.test
            }),
        }
        .map_err(e)?;
        let mut r = self.test_report(&test, &g.names);
        r.facts.extend(extra);
        if g.unlabelled > 0 {
            r.checks.push(format!(
                "{} values without a group name are left out.",
                g.unlabelled
            ));
        }
        let spread = matches!(self.test, BrownForsythe | Bartlett);
        r.sentence = if g.len() == 2 && !matches!(self.test, Anova | WelchAnova | Kruskal) {
            two_sentence(self.test, &test, &g.names[0], &g.names[1])
        } else {
            let what = match (spread, self.test) {
                (true, _) => "spread",
                (false, Kruskal) => "location (ranks)",
                _ => "mean",
            };
            if test.p < ALPHA {
                format!(
                    "Not all of {} share the same {what}, {}.",
                    list(&g.names),
                    pv(test.p)
                )
            } else {
                format!(
                    "No difference in {what} between {} was detected, {}.",
                    list(&g.names),
                    pv(test.p)
                )
            }
        };
        r.tables.push(group_table(&g.names, &g.values));
        r.tables.extend(table);
        let mut compared = Compared {
            title: self.value_title(),
            ..Compared::default()
        };
        if g.len() >= 3 && !spread {
            let (table, pairs, method) = self.pairwise(&g);
            r.tables.push(table);
            (compared.pairs, compared.method) = (pairs, method);
        } else if g.len() == 2 && !spread {
            compared.pairs = vec![(0, 1, test.p)];
            compared.method = test.name.to_string();
        }
        if !compared.pairs.is_empty() {
            (compared.names, compared.values) = (g.names, g.values);
            r.compared = Some(compared);
        }
        Ok(r)
    }

    /// What the measured values of a comparison of groups are called.
    fn value_title(&self) -> String {
        match &self.vars[..] {
            [a, b] if long_form(&self.vars, &self.options) => {
                let value = if a.is_label() { b } else { a };
                value.axis.clone()
            }
            _ => "Value".into(),
        }
    }

    /// The pairwise comparisons of three or more groups, or why there are none; the p value
    /// of each pair and the method.
    fn pairwise(&self, g: &Groups) -> (Table, Vec<(usize, usize, f64)>, String) {
        let refs = g.refs();
        let made = if self.test == TestId::Kruskal {
            st::dunn(&refs, st::Adjust::Holm)
                .map(|c| (c, "Dunn, Holm adjusted", "Mean rank difference"))
        } else {
            let method = self
                .options
                .posthoc
                .unwrap_or(if self.test == TestId::Anova {
                    Posthoc::Tukey
                } else {
                    Posthoc::GamesHowell
                });
            let name = POSTHOCS
                .iter()
                .find(|(m, _)| std::mem::discriminant(m) == std::mem::discriminant(&method))
                .map_or("", |m| m.1);
            st::compare_means(&refs, method, LEVEL).map(|c| (c, name, "Mean difference"))
        };
        match made {
            Ok((c, name, diff)) => (
                pairs_table(&c, &g.names, format!("Pairs: {name}"), diff),
                c.pairs.iter().map(|p| (p.a, p.b, p.p)).collect(),
                name.to_string(),
            ),
            Err(err) => (
                Table {
                    name: "Pairwise",
                    title: "Pairs".into(),
                    head: vec!["Not computed".into()],
                    rows: vec![vec![t(e(err))]],
                    show: vec![],
                },
                Vec::new(),
                String::new(),
            ),
        }
    }

    fn paired(&self) -> Result<Report, String> {
        use TestId::*;
        let o = &self.options;
        let (_, values) = split(&self.vars);
        let names: Vec<String> = values.iter().map(|v| v.title.clone()).collect();
        let g = Groups {
            values: padded(&values),
            names: names.clone(),
            unlabelled: 0,
        };
        let c = g.refs();
        if self.test == RmAnova {
            let a = st::anova_repeated(&c).map_err(e)?;
            let mut r = self.test_report(&a.test, &[]);
            r.facts.extend([
                (
                    "Epsilon, Greenhouse-Geisser".into(),
                    Val::N(a.epsilon_greenhouse_geisser),
                ),
                ("p uncorrected".into(), Val::P(a.p_uncorrected)),
                ("p, Huynh-Feldt".into(), Val::P(a.p_huynh_feldt)),
            ]);
            r.sentence = omnibus_rows(&a.test, &names, "mean");
            r.tables.push(group_table(&names, &g.values));
            r.tables.push(anova_table(&a.table));
            r.tables.push(paired_pairs(&g, false)?);
            return Ok(r);
        }
        if self.test == Friedman {
            let test = st::friedman(&c).map_err(e)?;
            let mut r = self.test_report(&test, &[]);
            r.sentence = omnibus_rows(&test, &names, "location (ranks)");
            r.tables.push(group_table(&names, &g.values));
            r.tables.push(paired_pairs(&g, true)?);
            return Ok(r);
        }
        let [a, b] = c[..] else {
            return Err(format!(
                "This test compares two columns; there are {}.",
                c.len()
            ));
        };
        let alt = o.alternative;
        let test = match self.test {
            PairedT => st::t_test_paired(a, b, alt, LEVEL),
            Wilcoxon => st::wilcoxon_paired(a, b, alt, st::Compute::Auto, LEVEL),
            _ => {
                let d: Vec<f64> = a
                    .iter()
                    .zip(b)
                    .map(|(&x, &y)| {
                        if st::is_missing(x) || st::is_missing(y) {
                            MISSING
                        } else {
                            x - y
                        }
                    })
                    .collect();
                st::sign_test(&d, 0.0, alt, LEVEL)
            }
        }
        .map_err(e)?;
        let mut r = self.test_report(&test, &[]);
        r.sentence = two_sentence(self.test, &test, &names[0], &names[1]);
        r.tables.push(group_table(&names, &g.values));
        Ok(r)
    }

    fn two_way(&self) -> Result<Report, String> {
        let value = self
            .vars
            .iter()
            .position(|v| !v.is_label())
            .ok_or("No column of values.")?;
        let factors: Vec<&Var> = (0..self.vars.len())
            .filter(|&i| i != value)
            .map(|i| &self.vars[i])
            .collect();
        let [fa, fb] = factors[..] else {
            return Err("Two factor columns are needed.".into());
        };
        let v = &self.vars[value];
        let (mut y, mut a, mut b, mut unlabelled) = (Vec::new(), Vec::new(), Vec::new(), 0);
        for (r, &x) in v.num.iter().enumerate() {
            let (la, lb) = (fa.label(r), fb.label(r));
            if la.is_empty() || lb.is_empty() {
                unlabelled += usize::from(!is_missing(x));
                continue;
            }
            y.push(x);
            a.push(la);
            b.push(lb);
        }
        let w = st::anova_two_way(&y, &a, &b).map_err(e)?;
        let names = [
            fa.title.clone(),
            fb.title.clone(),
            format!("{} by {}", fa.title, fb.title),
        ];
        let mut table = anova_table(&w.table);
        let mut r = Report::default();
        let mut yes = Vec::new();
        let mut no = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let Some(row) = w.table.get(i) else { continue };
            table.rows[i][0] = t(name.clone());
            let Some(p) = row.p else { continue };
            let what = if i == 2 {
                format!("the interaction of {name}")
            } else {
                name.clone()
            };
            if p < ALPHA {
                yes.push(format!("{what} ({})", pv(p)));
            } else {
                no.push(format!("{what} ({})", pv(p)));
            }
            r.facts.push((format!("F, {name}"), opt(row.f)));
            r.facts.push((format!("p, {name}"), Val::P(p)));
            r.facts
                .push((format!("Partial eta squared, {name}"), opt(row.effect)));
        }
        let mut s = String::new();
        if !yes.is_empty() {
            s.push_str(&format!("{} depends on {}.", v.title, yes.join(" and ")));
        }
        if !no.is_empty() {
            s.push_str(&format!(" No effect of {} was detected.", no.join(" or ")));
        }
        r.sentence = s.trim().to_string();
        if let Some(err) = w.table.get(3) {
            r.facts.push(("df error".into(), Val::N(err.df)));
        }
        r.facts.push((
            "n used".into(),
            Val::N(w.counts.iter().flatten().sum::<usize>() as f64),
        ));
        r.facts
            .push(("Left out".into(), Val::N((w.missing + unlabelled) as f64)));
        r.facts.push(("p from".into(), t("F distribution")));
        r.facts.push((
            "Design".into(),
            t(if w.balanced {
                "balanced"
            } else {
                "unbalanced, type III sums of squares"
            }),
        ));
        r.checks = check_lines(&w.checks, &[]);
        r.tables.push(table);
        r.tables.push(Table {
            name: "Cells",
            title: "Cell means".into(),
            head: vec![
                fa.title.clone(),
                fb.title.clone(),
                "n".into(),
                "Mean".into(),
            ],
            rows: w
                .levels_a
                .iter()
                .enumerate()
                .flat_map(|(i, la)| {
                    let w = &w;
                    w.levels_b.iter().enumerate().map(move |(j, lb)| {
                        vec![
                            t(la.clone()),
                            t(lb.clone()),
                            Val::N(w.counts[i][j] as f64),
                            Val::N(w.means[i][j]),
                        ]
                    })
                })
                .collect(),
            show: vec![1, 2, 3],
        });
        Ok(r)
    }

    fn one_value(&self) -> Result<Report, String> {
        let v = &self.vars[0];
        let o = &self.options;
        let test = match self.test {
            TestId::OneT => st::t_test_one(&v.num, o.mu, o.alternative, LEVEL),
            TestId::OneWilcoxon => {
                st::wilcoxon_signed_rank(&v.num, o.mu, o.alternative, st::Compute::Auto, LEVEL)
            }
            _ => st::sign_test(&v.num, o.mu, o.alternative, LEVEL),
        }
        .map_err(e)?;
        let mut r = self.test_report(&test, &[]);
        r.facts.insert(0, ("Compared with".into(), Val::N(o.mu)));
        let what = if self.test == TestId::OneT {
            "mean"
        } else {
            "typical value"
        };
        let (mu, name) = (numfmt::value(o.mu), &v.title);
        let yes = test.p < ALPHA;
        let head = match (o.alternative, yes) {
            (Alternative::TwoSided, true) => format!("The {what} of {name} differs from {mu}"),
            (Alternative::TwoSided, false) => {
                format!("No difference of the {what} of {name} from {mu} was detected")
            }
            (Alternative::Greater, true) => format!("The {what} of {name} is above {mu}"),
            (Alternative::Greater, false) => {
                format!("The {what} of {name} was not shown to be above {mu}")
            }
            (Alternative::Less, true) => format!("The {what} of {name} is below {mu}"),
            (Alternative::Less, false) => {
                format!("The {what} of {name} was not shown to be below {mu}")
            }
        };
        let est = test.estimate.as_ref().map_or(String::new(), |v| {
            format!(": the {} is {}", v.name, with_ci(v))
        });
        r.sentence = format!("{head}{est}, {}.", pv(test.p));
        r.tables.push(group_table(
            std::slice::from_ref(name),
            std::slice::from_ref(&v.num),
        ));
        Ok(r)
    }

    fn relation(&self) -> Result<Report, String> {
        let (_, values) = split(&self.vars);
        let c = padded(&values);
        let kind = match self.test {
            TestId::Spearman => st::Correlation::Spearman,
            TestId::Kendall => st::Correlation::Kendall,
            _ => st::Correlation::Pearson,
        };
        let test = st::correlation(&c[0], &c[1], kind, LEVEL).map_err(e)?;
        let mut r = self.test_report(&test, &[values[0].title.clone(), values[1].title.clone()]);
        let (a, b) = (&values[0].title, &values[1].title);
        let est = test
            .estimate
            .as_ref()
            .map_or(String::new(), |v| format!("{} = {}", v.name, with_ci(v)));
        r.sentence = if test.p < ALPHA {
            let way = if test.estimate.as_ref().is_some_and(|v| v.value < 0.0) {
                "negatively"
            } else {
                "positively"
            };
            format!("{a} and {b} are {way} correlated: {est}, {}.", pv(test.p))
        } else {
            format!(
                "No correlation between {a} and {b} was detected: {est}, {}.",
                pv(test.p)
            )
        };
        Ok(r)
    }

    fn count_test(&self) -> Result<Report, String> {
        let (labels, values) = split(&self.vars);
        let cols = padded(&values);
        let rows = cols.first().map_or(0, Vec::len);
        if rows > 10_000 || cols.len() > 100 {
            return Err(
                "A table of counts of more than 10 000 rows or 100 columns is not tested.".into(),
            );
        }
        // The rows that hold a count in any column; a gap inside one is refused below.
        let used: Vec<usize> = (0..rows)
            .filter(|&r| cols.iter().any(|c| !is_missing(c[r])))
            .collect();
        if used.iter().any(|&r| cols.iter().any(|c| is_missing(c[r]))) {
            return Err("A cell of the table is empty; give every cell a count (0 is one).".into());
        }
        let table: Vec<Vec<f64>> = used
            .iter()
            .map(|&r| cols.iter().map(|c| c[r]).collect())
            .collect();
        let names: Vec<String> = values.iter().map(|v| v.title.clone()).collect();
        let row_name = |r: usize| match labels.first() {
            Some(l) => l.label(r),
            None => format!("Row {}", r + 1),
        };
        let test = match self.test {
            TestId::ChiFit => st::chi_square_goodness(
                &cols[0]
                    .iter()
                    .copied()
                    .filter(|&v| !is_missing(v))
                    .collect::<Vec<_>>(),
                None,
            ),
            TestId::Fisher => {
                let [a, b] = &table[..] else {
                    return Err("Fisher exact needs a 2 by 2 table.".into());
                };
                if a.len() != 2 || b.len() != 2 {
                    return Err("Fisher exact needs a 2 by 2 table.".into());
                }
                st::fisher_exact(
                    [[a[0] as u64, a[1] as u64], [b[0] as u64, b[1] as u64]],
                    self.options.alternative,
                    LEVEL,
                )
            }
            _ => st::chi_square_independence(&refs(&table), self.test == TestId::ChiYates),
        }
        .map_err(e)?;
        let mut r = self.test_report(&test, &[]);
        let yes = test.p < ALPHA;
        r.sentence = match (self.test, yes) {
            (TestId::ChiFit, true) => format!(
                "The counts are not spread evenly over the {} rows, {}.",
                used.len(),
                pv(test.p)
            ),
            (TestId::ChiFit, false) => format!(
                "No departure from an even spread over the {} rows was detected, {}.",
                used.len(),
                pv(test.p)
            ),
            (_, true) => format!("Rows and columns are associated, {}.", pv(test.p)),
            (_, false) => format!(
                "No association between rows and columns was detected, {}.",
                pv(test.p)
            ),
        };
        let mut head = vec!["Row".to_string()];
        head.extend(names);
        r.tables.push(Table {
            name: "Counts",
            title: "Observed counts".into(),
            show: (1..head.len().min(4)).collect(),
            rows: used
                .iter()
                .zip(&table)
                .map(|(&i, row)| {
                    let mut out = vec![t(row_name(i))];
                    out.extend(row.iter().map(|&v| Val::N(v)));
                    out
                })
                .collect(),
            head,
        });
        Ok(r)
    }

    fn matrix(&self) -> Result<Report, String> {
        let (_, values) = split(&self.vars);
        let cols = padded(&values);
        let names: Vec<String> = values.iter().map(|v| v.title.clone()).collect();
        let m = st::correlation_matrix(&refs(&cols), self.options.rank, LEVEL).map_err(e)?;
        let symbol = match self.options.rank {
            st::Correlation::Pearson => "Pearson r",
            st::Correlation::Spearman => "Spearman rho",
            st::Correlation::Kendall => "Kendall tau",
        };
        let mut head = vec!["Column".to_string()];
        head.extend(names.clone());
        let show: Vec<usize> = (1..head.len().min(4)).collect();
        let cell = |i: usize, j: usize, p: bool| match &m[i][j] {
            None => Val::N(if p { 0.0 } else { 1.0 }),
            Some(Ok(test)) if p => Val::P(test.p),
            Some(Ok(test)) => opt(test.estimate.as_ref().map(|v| v.value)),
            Some(Err(err)) => t(err.to_string()),
        };
        let make = |name: &'static str, title: String, p: bool| Table {
            name,
            title,
            head: head.clone(),
            show: show.clone(),
            rows: (0..names.len())
                .map(|i| {
                    let mut r = vec![t(names[i].clone())];
                    r.extend((0..names.len()).map(|j| {
                        if i == j && p {
                            Val::None
                        } else {
                            cell(i, j, p)
                        }
                    }));
                    r
                })
                .collect(),
        };
        let mut best: Option<(usize, usize, f64)> = None;
        for (i, row) in m.iter().enumerate() {
            for (j, cell) in row.iter().enumerate().skip(i + 1) {
                if let Some(Ok(test)) = cell
                    && let Some(v) = &test.estimate
                    && best.is_none_or(|b| v.value.abs() > b.2.abs())
                {
                    best = Some((i, j, v.value));
                }
            }
        }
        let sentence = match best {
            Some((i, j, v)) => format!(
                "The strongest of the {symbol} correlations is between {} and {}: {}.",
                names[i],
                names[j],
                numfmt::sig(v, 4)
            ),
            None => "No pair of columns has a correlation.".into(),
        };
        let picture = Matrix {
            names: names.clone(),
            r: (0..names.len())
                .map(|i| {
                    (0..names.len())
                        .map(|j| match &m[i][j] {
                            None => Some(1.0),
                            Some(Ok(test)) => test.estimate.as_ref().map(|v| v.value),
                            Some(Err(_)) => None,
                        })
                        .collect()
                })
                .collect(),
            symbol,
        };
        Ok(Report {
            sentence,
            matrix: Some(picture),
            tables: vec![
                make(
                    "Correlation",
                    format!("{symbol}, pairwise complete rows"),
                    false,
                ),
                make("p values", "p values, not adjusted".into(), true),
            ],
            ..Report::default()
        })
    }

    fn pca(&self) -> Result<Report, String> {
        let (_, values) = split(&self.vars);
        let cols = padded(&values);
        let matrix = if self.options.standardize {
            st::PcaMatrix::Correlation
        } else {
            st::PcaMatrix::Covariance
        };
        let p = st::pca(&refs(&cols), matrix).map_err(e)?;
        let names: Vec<String> = values.iter().map(|v| v.title.clone()).collect();
        let pcs: Vec<String> = (1..=p.eigenvalues.len())
            .map(|k| format!("PC{k}"))
            .collect();
        let mut share = 0.0;
        let variance = Table {
            name: "Components",
            title: "Variance of the components".into(),
            head: ["Component", "Eigenvalue", "Share of variance", "Cumulative"]
                .map(String::from)
                .to_vec(),
            rows: (0..pcs.len())
                .map(|k| {
                    share += p.explained[k];
                    vec![
                        t(pcs[k].clone()),
                        Val::N(p.eigenvalues[k]),
                        Val::N(p.explained[k]),
                        Val::N(share),
                    ]
                })
                .collect(),
            show: vec![1, 2, 3],
        };
        let mut head = vec!["Variable".to_string()];
        head.extend(pcs.clone());
        let loadings = Table {
            name: "Loadings",
            title: "Loadings".into(),
            show: (1..head.len().min(4)).collect(),
            rows: names
                .iter()
                .enumerate()
                .map(|(v, n)| {
                    let mut r = vec![t(n.clone())];
                    r.extend(p.loadings.iter().map(|l| Val::N(l[v])));
                    r
                })
                .collect(),
            head,
        };
        let first_two: f64 = p.explained.iter().take(2).sum();
        let mut columns = vec![(
            "Row".to_string(),
            Designation::Disregard,
            numbers(p.rows.iter().map(|&r| (r + 1) as f64).collect()),
        )];
        for (k, s) in p.scores.iter().enumerate() {
            let d = if k == 0 {
                Designation::X
            } else {
                Designation::Y
            };
            columns.push((pcs[k].clone(), d, numbers(s.clone())));
        }
        let pct = |v: f64| numfmt::sig(v * 100.0, 3);
        Ok(Report {
            sentence: format!(
                "The first two components hold {}% of the variance of {} columns.",
                pct(first_two),
                names.len()
            ),
            facts: vec![
                ("Rows used".into(), Val::N(p.rows.len() as f64)),
                ("Left out".into(), Val::N(p.missing as f64)),
                (
                    "Matrix".into(),
                    t(if self.options.standardize {
                        "correlation (standardized columns)"
                    } else {
                        "covariance"
                    }),
                ),
            ],
            tables: vec![variance, loadings],
            data: Some(Data {
                name: "Scores",
                columns,
            }),
            plot: Some((
                Plot::Scores,
                format!("PC1 ({}%)", pct(p.explained[0])),
                format!("PC2 ({}%)", pct(p.explained.get(1).copied().unwrap_or(0.0))),
            )),
            ..Report::default()
        })
    }

    fn clusters(&self) -> Result<Report, String> {
        let (_, values) = split(&self.vars);
        let cols = padded(&values);
        let names: Vec<String> = values.iter().map(|v| v.title.clone()).collect();
        // Standardized columns cluster alike whatever their units.
        let scaled: Vec<Vec<f64>> = cols
            .iter()
            .map(|c| {
                if !self.options.standardize {
                    return c.clone();
                }
                match st::describe(c, st::Quantile::Origin, LEVEL) {
                    Ok(d) if d.sd.is_some_and(|s| s > 0.0) => c
                        .iter()
                        .map(|&v| {
                            if is_missing(v) {
                                MISSING
                            } else {
                                (v - d.mean) / d.sd.unwrap_or(1.0)
                            }
                        })
                        .collect(),
                    _ => c.clone(),
                }
            })
            .collect();
        let k = st::kmeans(&refs(&scaled), self.options.k, SEED).map_err(e)?;
        let count = k.sizes.len();
        let mut head = vec!["Cluster".to_string(), "Rows".to_string()];
        head.extend(names.iter().map(|n| format!("Mean of {n}")));
        let centres = Table {
            name: "Centres",
            title: "Clusters".into(),
            show: (1..head.len().min(4)).collect(),
            rows: (0..count)
                .map(|c| {
                    let mut r = vec![t(format!("Cluster {}", c + 1)), Val::N(k.sizes[c] as f64)];
                    for col in &cols {
                        let s: f64 = k
                            .rows
                            .iter()
                            .zip(&k.labels)
                            .filter(|&(_, &l)| l == c)
                            .map(|(&row, _)| col[row])
                            .sum();
                        r.push(Val::N(s / k.sizes[c] as f64));
                    }
                    r
                })
                .collect(),
            head,
        };
        // The first column against the second, one Y column per cluster.
        let pick = |c: usize| numbers(k.rows.iter().map(|&r| cols[c][r]).collect());
        let mut columns = vec![
            (
                "Row".to_string(),
                Designation::Disregard,
                numbers(k.rows.iter().map(|&r| (r + 1) as f64).collect()),
            ),
            (
                "Cluster".to_string(),
                Designation::Disregard,
                numbers(k.labels.iter().map(|&l| (l + 1) as f64).collect()),
            ),
            (names[0].clone(), Designation::X, pick(0)),
        ];
        for c in 0..count {
            columns.push((
                format!("Cluster {}", c + 1),
                Designation::Y,
                numbers(
                    k.rows
                        .iter()
                        .zip(&k.labels)
                        .map(|(&r, &l)| if l == c { cols[1][r] } else { MISSING })
                        .collect(),
                ),
            ));
        }
        let mut checks = Vec::new();
        if !k.converged {
            checks.push("The best start still moved after 300 rounds.".to_string());
        }
        Ok(Report {
            sentence: format!(
                "{count} clusters of {} rows hold {}% of the spread within them.",
                k.rows.len(),
                numfmt::sig(100.0 * k.within_ss / k.total_ss, 3)
            ),
            facts: vec![
                ("Within sum of squares".into(), Val::N(k.within_ss)),
                ("Total sum of squares".into(), Val::N(k.total_ss)),
                ("Rows used".into(), Val::N(k.rows.len() as f64)),
                ("Left out".into(), Val::N(k.missing as f64)),
            ],
            tables: vec![centres],
            checks,
            data: Some(Data {
                name: "Clusters",
                columns,
            }),
            plot: Some((Plot::Clusters, names[0].clone(), names[1].clone())),
            ..Report::default()
        })
    }

    fn roc(&self, higher: bool) -> Result<Report, String> {
        // The score is a number column; the classes are the text column, else the second one.
        let class = self
            .vars
            .iter()
            .position(Var::is_label)
            .unwrap_or(1.min(self.vars.len() - 1));
        let (c, s) = (&self.vars[class], &self.vars[1 - class]);
        let mut classes: Vec<String> = Vec::new();
        let (mut scores, mut of, mut unlabelled) = (Vec::new(), Vec::new(), 0);
        for (r, &x) in s.num.iter().enumerate() {
            let l = c.label(r);
            if l.is_empty() {
                unlabelled += usize::from(!is_missing(x));
                continue;
            }
            let k = match classes.iter().position(|x| *x == l) {
                Some(k) => k,
                None if classes.len() < 2 => {
                    classes.push(l);
                    classes.len() - 1
                }
                None => return Err(format!("{} holds more than two classes.", c.title)),
            };
            scores.push(x);
            of.push(k);
        }
        if classes.len() < 2 {
            return Err(format!("{} holds only one class.", c.title));
        }
        // By default the larger of two numbers (1 of 0 and 1), else the second name seen.
        let mut positive = match (classes[0].parse::<f64>(), classes[1].parse::<f64>()) {
            (Ok(a), Ok(b)) => usize::from(b > a),
            _ => 1,
        };
        if self.options.swap {
            positive = 1 - positive;
        }
        let truth: Vec<bool> = of.iter().map(|&k| k == positive).collect();
        let roc = st::roc(&scores, &truth, higher, LEVEL).map_err(e)?;
        let mut facts = vec![("AUC".to_string(), Val::N(roc.auc))];
        interval(&mut facts, "AUC", roc.ci);
        facts.extend([
            ("Standard error (DeLong)".into(), opt(roc.se)),
            ("p (Mann-Whitney, AUC = 0.5)".into(), Val::P(roc.p)),
            ("Positive class".into(), t(classes[positive].clone())),
            (
                "Positive when score is".into(),
                t(if higher { "high" } else { "low" }),
            ),
            (
                "Best threshold (Youden)".into(),
                Val::N(roc.youden.threshold),
            ),
            (
                "Sensitivity there".into(),
                Val::N(roc.youden.true_positive_rate),
            ),
            (
                "Specificity there".into(),
                Val::N(1.0 - roc.youden.false_positive_rate),
            ),
            ("Positives".into(), Val::N(roc.positives as f64)),
            ("Negatives".into(), Val::N(roc.negatives as f64)),
            ("Left out".into(), Val::N((roc.missing + unlabelled) as f64)),
        ]);
        let fpr: Vec<f64> = roc.points.iter().map(|p| p.false_positive_rate).collect();
        let tpr: Vec<f64> = roc.points.iter().map(|p| p.true_positive_rate).collect();
        let ci = roc.ci.map_or(String::new(), |ci| {
            format!(
                " (95% CI {} to {})",
                numfmt::sig(ci.lo, 3),
                numfmt::sig(ci.hi, 3)
            )
        });
        Ok(Report {
            sentence: format!(
                "{} tells {} from {} with an area under the curve of {}{ci}, {}.",
                s.title,
                classes[positive],
                classes[1 - positive],
                numfmt::sig(roc.auc, 3),
                pv(roc.p)
            ),
            facts,
            data: Some(Data {
                name: "Curve",
                columns: vec![
                    ("False positive rate".into(), Designation::X, numbers(fpr)),
                    ("True positive rate".into(), Designation::Y, numbers(tpr)),
                    ("Chance".into(), Designation::X, numbers(vec![0.0, 1.0])),
                    (
                        "Chance line".into(),
                        Designation::Y,
                        numbers(vec![0.0, 1.0]),
                    ),
                ],
            }),
            plot: Some((Plot::Roc, "1 - specificity".into(), "Sensitivity".into())),
            ..Report::default()
        })
    }

    fn survival(&self) -> Result<Report, String> {
        let numeric: Vec<&Var> = self.vars.iter().filter(|v| !v.is_label()).collect();
        let time = numeric.first().ok_or("No time column.")?;
        let event = numeric.get(1).ok_or("No event column of 1 and 0.")?;
        if event
            .num
            .iter()
            .any(|&v| !is_missing(v) && v != 0.0 && v != 1.0)
        {
            return Err(format!(
                "{} must hold 1 for an event and 0 for a censored time.",
                event.title
            ));
        }
        let group = self
            .vars
            .iter()
            .find(|v| !std::ptr::eq(*v, *time) && !std::ptr::eq(*v, *event));
        let mut names: Vec<String> = Vec::new();
        let mut data: Vec<(Vec<f64>, Vec<bool>)> = Vec::new();
        let mut left = 0;
        for r in 0..time.num.len() {
            let (x, ev) = (time.num[r], event.num.get(r).copied().unwrap_or(MISSING));
            let name = group.map_or_else(|| time.title.clone(), |g| g.label(r));
            if is_missing(x) || is_missing(ev) || name.is_empty() {
                left += usize::from(!is_missing(x) || !is_missing(ev));
                continue;
            }
            let k = match names.iter().position(|n| *n == name) {
                Some(k) => k,
                None => {
                    if names.len() == 20 {
                        return Err("More than 20 groups.".into());
                    }
                    names.push(name);
                    data.push(Default::default());
                    names.len() - 1
                }
            };
            data[k].0.push(x);
            data[k].1.push(ev == 1.0);
        }
        let mut curves = Vec::new();
        let mut columns = Vec::new();
        let mut summary = Vec::new();
        let mut steps = Vec::new();
        for (name, (x, ev)) in names.iter().zip(&data) {
            let km = st::kaplan_meier(x, ev, LEVEL).map_err(e)?;
            summary.push(vec![
                t(name.clone()),
                Val::N(km.n as f64),
                Val::N(km.events as f64),
                km.median.map_or(t("not reached"), Val::N),
                opt(km.median_lo),
                opt(km.median_hi),
            ]);
            // The curve starts at 1 at time 0 and drops at each observed time.
            let mut cx = vec![0.0];
            let mut cy = vec![1.0];
            for s in &km.steps {
                cx.push(s.time);
                cy.push(s.survival);
                steps.push(vec![
                    t(name.clone()),
                    Val::N(s.time),
                    Val::N(s.at_risk as f64),
                    Val::N(s.events as f64),
                    Val::N(s.censored as f64),
                    Val::N(s.survival),
                    opt(s.se),
                    opt(s.ci.map(|c| c.lo)),
                    opt(s.ci.map(|c| c.hi)),
                ]);
            }
            columns.push((format!("Time, {name}"), Designation::X, numbers(cx)));
            columns.push((name.clone(), Designation::Y, numbers(cy)));
            curves.push(km);
        }
        if curves.is_empty() {
            return Err("There is no row with a time and an event.".into());
        }
        let mut r = Report::default();
        if data.len() > 1 {
            let refs: Vec<(&[f64], &[bool])> = data
                .iter()
                .map(|(a, b)| (a.as_slice(), b.as_slice()))
                .collect();
            let test = st::log_rank(&refs, LEVEL).map_err(e)?;
            r = self.test_report(&test, &names);
            r.sentence = if test.p < ALPHA {
                format!(
                    "The survival curves of {} differ (log-rank), {}.",
                    list(&names),
                    pv(test.p)
                )
            } else {
                format!(
                    "No difference between the survival curves of {} was detected (log-rank), {}.",
                    list(&names),
                    pv(test.p)
                )
            };
        } else {
            let km = &curves[0];
            r.sentence = match km.median {
                Some(m) => format!(
                    "Half of the {} subjects had the event by time {}.",
                    km.n,
                    numfmt::value(m)
                ),
                None => format!(
                    "Fewer than half of the {} subjects had the event: the median is not reached.",
                    km.n
                ),
            };
            r.facts.push(("Events".into(), Val::N(km.events as f64)));
        }
        if left > 0 {
            r.checks.push(format!(
                "{left} rows without time, event or group are left out."
            ));
        }
        r.tables.push(Table {
            name: "Groups",
            title: "Median survival".into(),
            head: [
                "Group",
                "n",
                "Events",
                "Median",
                "95% CI lower",
                "95% CI upper",
            ]
            .map(String::from)
            .to_vec(),
            rows: summary,
            show: vec![1, 2, 3],
        });
        r.tables.push(Table {
            name: "Life table",
            title: "Life table".into(),
            head: [
                "Group",
                "Time",
                "At risk",
                "Events",
                "Censored",
                "Survival",
                "SE (Greenwood)",
                "95% CI lower",
                "95% CI upper",
            ]
            .map(String::from)
            .to_vec(),
            rows: steps,
            show: vec![1, 5],
        });
        r.data = Some(Data {
            name: "Curves",
            columns,
        });
        r.plot = Some((Plot::Survival, time.title.clone(), "Survival".into()));
        Ok(r)
    }
}

fn omnibus_rows(test: &Test, names: &[String], what: &str) -> String {
    if test.p < ALPHA {
        format!(
            "Not all of {} share the same {what} within rows, {}.",
            list(names),
            pv(test.p)
        )
    } else {
        format!(
            "No difference in {what} between {} was detected, {}.",
            list(names),
            pv(test.p)
        )
    }
}

/// Named values, one row each.
type Rows = Vec<(&'static str, Val)>;

/// The quantities of one column, as `exodus-stats` computes them: the main ones and the rest.
fn quantities(d: &st::Describe, v: Option<&Var>) -> (Rows, Rows) {
    let main = vec![
        ("n", Val::N(d.n as f64)),
        ("Missing", Val::N(d.missing as f64)),
        ("Mean", Val::N(d.mean)),
        ("SD", opt(d.sd)),
        ("SE of mean", opt(d.se)),
        ("95% CI lower", opt(d.ci_mean.map(|c| c.lo))),
        ("95% CI upper", opt(d.ci_mean.map(|c| c.hi))),
        ("Median", Val::N(d.median)),
        ("Q1", Val::N(d.q1)),
        ("Q3", Val::N(d.q3)),
        ("Minimum", Val::N(d.min)),
        ("Maximum", Val::N(d.max)),
    ];
    let mut more = vec![
        ("Sum", Val::N(d.sum)),
        ("Range", Val::N(d.range)),
        ("IQR", Val::N(d.iqr)),
        ("MAD", Val::N(d.mad)),
        ("Skewness", opt(d.skewness)),
        ("Kurtosis", opt(d.kurtosis)),
        ("CV", opt(d.cv)),
        ("Geometric mean", opt(d.geometric_mean)),
        ("Mode", opt(d.mode.map(|m| m.0))),
        ("Mode count", opt(d.mode.map(|m| m.1 as f64))),
    ];
    if let Some(v) = v {
        more.push(("Text cells", Val::N(v.skipped_text() as f64)));
        more.push(("Masked", Val::N(v.masked as f64)));
    }
    (main, more)
}

/// Describe the columns, or each value column by the groups of the label column. The first
/// table is what the inspector shows; the second holds the rest.
pub fn describe(vars: &[Var]) -> Result<Report, String> {
    let (labels, values) = split(vars);
    let mut names = Vec::new();
    let mut stats: Vec<Result<(Rows, Rows), String>> = Vec::new();
    let mut run = |name: String, x: &[f64], v: Option<&Var>| {
        names.push(name);
        stats.push(
            st::describe(x, st::Quantile::Origin, LEVEL)
                .map(|d| quantities(&d, v))
                .map_err(e),
        );
    };
    if let (&[label], false) = (&labels[..], values.is_empty()) {
        for v in &values {
            let g = Groups::of(&[(*v).clone(), label.clone()], &Options::default())?;
            for (name, x) in g.names.iter().zip(&g.values) {
                let name = if values.len() > 1 {
                    format!("{}: {name}", v.title)
                } else {
                    name.clone()
                };
                run(name, x, None);
            }
        }
    } else {
        for v in &values {
            run(v.title.clone(), &v.num, Some(v));
        }
    }
    if names.is_empty() {
        return Err("Select a column of numbers.".into());
    }
    if let [Err(why)] = &stats[..] {
        return Err(why.clone());
    }
    let table = |name: &'static str, title: &str, more: bool| {
        let part = |s: &Result<(Rows, Rows), String>| {
            s.as_ref()
                .ok()
                .map(|s| if more { s.1.clone() } else { s.0.clone() })
        };
        let keys: Vec<&str> = stats
            .iter()
            .find_map(part)
            .map_or(Vec::new(), |p| p.iter().map(|q| q.0).collect());
        let mut head = vec!["Quantity".to_string()];
        head.extend(names.iter().cloned());
        Table {
            name,
            title: title.into(),
            show: (1..head.len().min(4)).collect(),
            rows: keys
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let mut r = vec![t(*k)];
                    r.extend(
                        stats
                            .iter()
                            .map(|s| part(s).map_or(Val::None, |p| p[i].1.clone())),
                    );
                    r
                })
                .collect(),
            head,
        }
    };
    let sentence = match (&names[..], &stats[..]) {
        ([name], [Ok(s)]) => {
            let ci = match (&s.0[5].1, &s.0[6].1) {
                (Val::N(a), Val::N(b)) => {
                    format!(" (95% CI {} to {})", numfmt::sig(*a, 4), numfmt::sig(*b, 4))
                }
                _ => String::new(),
            };
            format!(
                "The mean of {name} is {}{ci}, from {} values.",
                s.0[2].1.shown(),
                s.0[0].1.shown()
            )
        }
        _ => format!("Descriptive statistics of {}.", names.join(", ")),
    };
    let checks = names
        .iter()
        .zip(&stats)
        .filter_map(|(n, s)| s.as_ref().err().map(|why| format!("{n}: {why}")))
        .collect();
    Ok(Report {
        title: "Descriptive statistics".into(),
        sentence,
        tables: vec![
            table("Statistics", "Statistics", false),
            table("More", "More", true),
        ],
        checks,
        ..Report::default()
    })
}

/// Normality and outlier tests of one column.
pub fn distribution(v: &Var) -> Report {
    let x = &v.num;
    let mut normality = Vec::new();
    let mut sentence = String::new();
    type Run = fn(&[f64]) -> st::Result<Test>;
    let tests: [(&str, Run); 4] = [
        ("Shapiro-Wilk", st::shapiro_wilk),
        ("Lilliefors", st::lilliefors),
        ("Anderson-Darling", st::anderson_darling),
        ("D'Agostino", st::dagostino),
    ];
    for (name, run) in tests {
        normality.push(match run(x) {
            Ok(r) => {
                if sentence.is_empty() {
                    let verb = if r.p < ALPHA {
                        "rejects"
                    } else {
                        "does not reject"
                    };
                    sentence = format!("{name} {verb} normality of {}, {}.", v.title, pv(r.p));
                }
                vec![t(name), Val::N(r.statistic), Val::P(r.p)]
            }
            Err(err) => vec![t(name), t(e(err)), Val::None],
        });
    }
    let outliers = [("Grubbs", st::grubbs(x)), ("Dixon Q", st::dixon_q(x))]
        .into_iter()
        .map(|(name, r)| match r {
            Ok(o) => vec![t(name), Val::N(o.value), Val::N(o.statistic), Val::P(o.p)],
            Err(err) => vec![t(name), t(e(err))],
        })
        .collect();
    if sentence.is_empty() {
        sentence = format!("Normality of {} could not be tested.", v.title);
    }
    Report {
        title: format!("Distribution of {}", v.title),
        sentence,
        tables: vec![
            Table {
                name: "Normality",
                title: "Normality tests".into(),
                head: ["Test", "Statistic", "p"].map(String::from).to_vec(),
                rows: normality,
                show: vec![1, 2],
            },
            Table {
                name: "Outliers",
                title: "Most extreme value".into(),
                head: ["Test", "Value", "Statistic", "p"]
                    .map(String::from)
                    .to_vec(),
                rows: outliers,
                show: vec![1, 3],
            },
        ],
        ..Report::default()
    }
}

/// The kernel density of a column: the engine's curve, and the rule of its bandwidth.
pub fn density(v: &Var, bandwidth: st::Bandwidth) -> Result<(st::Density, &'static str), String> {
    let rule = match bandwidth {
        st::Bandwidth::Scott => "Scott",
        st::Bandwidth::Silverman => "Silverman",
        st::Bandwidth::Given(_) => "typed",
    };
    let d = st::kernel_density(&v.num, bandwidth, DENSITY_POINTS).map_err(e)?;
    Ok((d, rule))
}

const DENSITY_POINTS: usize = 256;

/// A histogram of one column: its bins as columns, and the graph of them. With `bandwidth`
/// the kernel density is drawn over it, scaled to counts (density times values times bin
/// width), so that both share the count axis.
pub fn histogram(v: &Var, bins: Bins, bandwidth: Option<st::Bandwidth>) -> Result<Report, String> {
    let (rule, name) = match bins {
        Bins::Sturges => (st::Binning::Sturges, "Sturges"),
        Bins::Scott => (st::Binning::Scott, "Scott"),
        Bins::FreedmanDiaconis => (st::Binning::FreedmanDiaconis, "Freedman-Diaconis"),
    };
    let h = st::histogram(&v.num, rule).map_err(e)?;
    let n = h.counts.len();
    let lower = h.edges[..n].to_vec();
    let upper = h.edges[1..].to_vec();
    let centre: Vec<f64> = lower
        .iter()
        .zip(&upper)
        .map(|(a, b)| a + (b - a) / 2.0)
        .collect();
    let used: usize = h.counts.iter().sum();
    let counts: Vec<f64> = h.counts.iter().map(|&c| c as f64).collect();
    let mut facts = vec![
        ("Bin rule".into(), t(name)),
        ("n used".into(), Val::N(used as f64)),
        ("Left out".into(), Val::N(h.missing as f64)),
    ];
    let mut sentence = format!(
        "{used} values of {} in {n} bins by the {name} rule.",
        v.title
    );
    let mut top = counts.iter().copied().fold(0.0, f64::max);
    let mut curve = None;
    if let Some(bandwidth) = bandwidth {
        let (d, by) = density(v, bandwidth)?;
        let width = (h.edges[n] - h.edges[0]) / n as f64;
        let y: Vec<f64> = d.y.iter().map(|y| y * used as f64 * width).collect();
        top = y.iter().copied().fold(top, f64::max);
        facts.push(("Bandwidth rule".into(), t(by)));
        facts.push(("Bandwidth".into(), Val::N(d.bandwidth)));
        sentence.push_str(&format!(
            " The curve is the Gaussian kernel density with bandwidth {} ({by}), times {used} values and the bin width {}.",
            numfmt::sig(d.bandwidth, 4),
            numfmt::sig(width, 4)
        ));
        curve = Some((d.x, y));
    }
    let rows = n.max(curve.as_ref().map_or(0, |c| c.0.len())).max(2);
    let column =
        |name: &str, d: Designation, v: Vec<f64>| (name.to_string(), d, statgraph::padded(v, rows));
    let x = statgraph::range(
        h.edges
            .iter()
            .chain(curve.iter().flat_map(|c| &c.0))
            .copied(),
        false,
    );
    let mut columns = vec![
        column("Bin centre", Designation::X, centre),
        column("Count", Designation::Y, counts),
        column("From", Designation::Disregard, lower),
        column("To", Designation::Disregard, upper),
    ];
    let mut series = vec![statgraph::Series {
        x: 0,
        y: 1,
        look: statgraph::Look::Bars,
        color: statgraph::CURVE,
    }];
    if let Some((cx, cy)) = curve {
        columns.push(column("Density at", Designation::X, cx));
        columns.push(column("Density as counts", Designation::Y, cy));
        series.push(statgraph::Series {
            x: 4,
            y: 5,
            look: statgraph::Look::Line,
            color: statgraph::LIMIT,
        });
    }
    let title = format!("Histogram of {}", v.title);
    Ok(Report {
        title: title.clone(),
        sentence,
        facts,
        figures: vec![Figure {
            sheet: "Bins".into(),
            columns,
            label: title,
            x_title: v.axis.clone(),
            y_title: "Count".into(),
            series,
            x,
            y: statgraph::range([0.0, top], true),
            ..Figure::default()
        }],
        ..Report::default()
    })
}

/// A normal Q-Q plot of one column.
pub fn qq(v: &Var) -> Result<Report, String> {
    let q = st::qq_normal(&v.num).map_err(e)?;
    let line = q.theoretical.iter().map(|z| q.mean + q.sd * z).collect();
    Ok(Report {
        title: format!("Q-Q plot of {}", v.title),
        sentence: format!(
            "{} against the quantiles of a normal distribution with mean {} and SD {}.",
            v.title,
            numfmt::sig(q.mean, 4),
            numfmt::sig(q.sd, 4)
        ),
        facts: vec![
            ("Mean".into(), Val::N(q.mean)),
            ("SD".into(), Val::N(q.sd)),
            ("n used".into(), Val::N(q.sample.len() as f64)),
            ("Left out".into(), Val::N(q.missing as f64)),
        ],
        data: Some(Data {
            name: "Quantiles",
            columns: vec![
                (
                    "Normal quantile".into(),
                    Designation::X,
                    numbers(q.theoretical),
                ),
                (v.title.clone(), Designation::Y, numbers(q.sample)),
                ("Normal".into(), Designation::Y, numbers(line)),
            ],
        }),
        plot: Some((Plot::Qq, "Normal quantile".into(), v.title.clone())),
        ..Report::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_stats as st;

    fn column(name: &str, data: ColumnData) -> Var {
        let c = Column {
            name: name.into(),
            data,
            ..Column::default()
        };
        Var::of(&c, 0..usize::MAX)
    }

    fn nums(name: &str, v: &[f64]) -> Var {
        column(name, ColumnData::Numeric(v.to_vec()))
    }

    fn run(vars: Vec<Var>, question: Question, test: TestId) -> Report {
        Request {
            vars,
            question,
            test,
            options: Options::default(),
        }
        .run()
        .expect("a result")
    }

    fn fact(r: &Report, name: &str) -> String {
        r.facts
            .iter()
            .find(|f| f.0 == name)
            .map(|f| f.1.shown())
            .unwrap_or_else(|| panic!("no {name}"))
    }

    const A: [f64; 6] = [4.1, 5.0, 5.6, 4.8, 5.2, 4.4];
    const B: [f64; 6] = [6.3, 7.1, 6.8, 7.4, 6.0, 6.6];

    #[test]
    fn a_shown_number_is_the_engines() {
        let vars = vec![nums("A", &A), nums("B", &B)];
        let r = run(vars.clone(), Question::Groups, TestId::WelchT);
        let direct = st::t_test_two(&A, &B, false, Alternative::TwoSided, LEVEL).unwrap();
        assert_eq!(fact(&r, "p"), p_text(direct.p));
        assert_eq!(fact(&r, "Statistic t"), numfmt::sig(direct.statistic, 5));
        let r = run(vars.clone(), Question::Paired, TestId::Wilcoxon);
        let direct =
            st::wilcoxon_paired(&A, &B, Alternative::TwoSided, st::Compute::Auto, LEVEL).unwrap();
        assert_eq!(fact(&r, "p"), p_text(direct.p));
        let r = run(vars, Question::Relation, TestId::Pearson);
        let direct = st::correlation(&A, &B, st::Correlation::Pearson, LEVEL).unwrap();
        assert!(
            r.sentence
                .contains(&numfmt::sig(direct.estimate.expect("r").value, 4)),
            "{}",
            r.sentence
        );
    }

    #[test]
    fn the_first_test_offered_does_not_assume_equal_spread() {
        let shape = |groups| Shape {
            groups,
            values: groups,
            rows: 6,
        };
        assert_eq!(tests(Question::Groups, shape(2)).0[0], TestId::WelchT);
        assert_eq!(tests(Question::Groups, shape(3)).0[0], TestId::WelchAnova);
        assert_eq!(tests(Question::Paired, shape(2)).0[0], TestId::PairedT);
        assert_eq!(tests(Question::Paired, shape(3)).0[0], TestId::RmAnova);
    }

    #[test]
    fn a_missing_value_is_never_a_number() {
        let v = nums("A", &[1.0, MISSING, 2.0, f64::NAN, 3.0]);
        assert_eq!(v.numbers, 3);
        let r = describe(std::slice::from_ref(&v)).unwrap();
        let shown = r.text();
        assert!(shown.contains("Mean\t2"), "{shown}");
        assert!(!shown.contains("NaN"), "{shown}");
    }

    #[test]
    fn a_result_becomes_sheets_with_the_test_in_the_comment() {
        let r = run(
            vec![nums("A", &A), nums("B", &B)],
            Question::Groups,
            TestId::WelchT,
        );
        let sheets = r.sheets("Welch t-test of A, B");
        assert_eq!(sheets[0].0, "Result");
        assert_eq!(sheets[0].1[0].comments, "Welch t-test of A, B");
        assert!(sheets.iter().any(|s| s.0 == "Groups"));
    }

    #[test]
    fn what_the_engine_refuses_is_a_sentence() {
        let request = Request {
            vars: vec![nums("A", &[1.0]), nums("B", &[2.0])],
            question: Question::Groups,
            test: TestId::WelchT,
            options: Options::default(),
        };
        let Err(why) = request.run() else {
            panic!("not refused");
        };
        assert!(why.len() > 10 && !why.contains("NaN"), "{why}");
    }

    fn label(name: &str, v: &[&str]) -> Var {
        column(
            name,
            ColumnData::Text(v.iter().map(|s| s.to_string()).collect()),
        )
    }

    /// Every test of every question runs on data it fits, and none shows a NaN.
    #[test]
    fn every_offered_test_gives_a_result() {
        const C: [f64; 6] = [5.0, 5.9, 6.5, 5.1, 6.3, 5.2];
        let (a, b, c) = (nums("A", &A), nums("B", &B), nums("C", &C));
        let two = vec![a.clone(), b.clone()];
        let three = vec![a.clone(), b.clone(), c.clone()];
        let factors = vec![
            a.clone(),
            label("f", &["x", "x", "x", "y", "y", "y"]),
            label("g", &["m", "n", "m", "n", "m", "n"]),
        ];
        let class = label("c", &["no", "no", "no", "yes", "yes", "yes"]);
        let mixed = vec![nums("s", &[1.0, 2.0, 5.0, 4.0, 6.0, 7.0]), class];
        let survival = vec![
            nums("t", &A),
            nums("e", &[1.0, 0.0, 1.0, 1.0, 1.0, 0.0]),
            label("g", &["x", "y", "x", "y", "x", "y"]),
        ];
        let counts = |x: &[f64], y: &[f64]| vec![nums("A", x), nums("B", y)];
        let cases: [(Question, Vec<Var>); 14] = [
            (Question::Groups, two.clone()),
            (Question::Groups, three.clone()),
            (Question::Paired, two.clone()),
            (Question::Paired, three.clone()),
            (Question::Factors, factors),
            (Question::Value, vec![a.clone()]),
            (Question::Relation, two.clone()),
            (Question::Counts, counts(&[12.0, 5.0], &[3.0, 14.0])),
            (Question::Counts, vec![nums("n", &[12.0, 5.0, 9.0])]),
            (Question::Matrix, three.clone()),
            (Question::Pca, three.clone()),
            (Question::Clusters, three),
            (Question::Roc, mixed),
            (Question::Survival, survival),
        ];
        for (question, vars) in cases {
            let o = Options::default();
            assert_eq!(refusal(question, &vars), None, "{question:?}");
            let offered = tests(question, Shape::of(&vars, &o)).0;
            for test in offered {
                let r = Request {
                    vars: vars.clone(),
                    question,
                    test,
                    options: o,
                }
                .run()
                .unwrap_or_else(|why| panic!("{question:?} {test:?}: {why}"));
                let shown = r.text();
                assert!(!shown.contains("NaN"), "{question:?} {test:?}: {shown}");
            }
        }
    }

    #[test]
    fn welch_and_student_are_each_their_own() {
        const WIDE: [f64; 4] = [1.0, 9.0, 17.0, 30.0];
        for (test, equal) in [(TestId::WelchT, false), (TestId::StudentT, true)] {
            let r = run(
                vec![nums("A", &A), nums("B", &WIDE)],
                Question::Groups,
                test,
            );
            let direct = st::t_test_two(&A, &WIDE, equal, Alternative::TwoSided, LEVEL).expect("t");
            assert_eq!(fact(&r, "p"), p_text(direct.p), "{test:?}");
        }
    }

    /// Whatever is selected, a test answers or refuses with a sentence: it never panics and
    /// never shows a NaN.
    #[test]
    fn odd_selections_answer_or_refuse() {
        let odd = [
            nums("empty", &[]),
            nums("gone", &[MISSING, MISSING, MISSING]),
            nums("one", &[1.0]),
            nums("flat", &[2.0, 2.0, 2.0, 2.0]),
            nums("huge", &[1e300, -1e300, f64::INFINITY, 1.0]),
            nums("few", &[1.0, 2.0, 4.0]),
            nums("ten", &[1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 3.0, 5.0, 8.0, 9.0]),
            label("name", &["a", "b", "a", "b"]),
            label("own", &["a", "b", "c", "d"]),
        ];
        let mut picks: Vec<Vec<Var>> = Vec::new();
        for a in &odd {
            picks.push(vec![a.clone()]);
            for b in &odd {
                picks.push(vec![a.clone(), b.clone()]);
                // A third column: the longer numbers or the names of two groups.
                for c in &odd[6..8] {
                    picks.push(vec![a.clone(), b.clone(), c.clone()]);
                }
            }
        }
        let o = Options::default();
        for vars in picks {
            let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
            let shape = Shape::of(&vars, &o);
            let mut shown = Vec::new();
            shown.extend(describe(&vars).map(|r| r.text()));
            for v in &vars {
                shown.push(distribution(v).text());
                shown.extend(histogram(v, Options::default().bins, None).map(|r| r.text()));
                shown.extend(qq(v).map(|r| r.text()));
            }
            for question in Question::ALL {
                if refusal(question, &vars).is_some() {
                    continue;
                }
                for test in tests(question, shape).0 {
                    let request = Request {
                        vars: vars.clone(),
                        question,
                        test,
                        options: o,
                    };
                    match request.run() {
                        Ok(r) => shown.push(r.text()),
                        Err(why) => assert!(why.contains(' '), "{names:?} {test:?}: {why}"),
                    }
                }
            }
            for s in shown {
                assert!(!s.contains("NaN"), "{names:?}: {s}");
            }
        }
    }
}
