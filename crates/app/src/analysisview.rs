//! "Describe" and "Compare" in the inspector of selected worksheet columns. The column view
//! stays as it was; a switch beside its caption leads here. Both follow the selection, and
//! a large selection is computed on a thread while the window keeps taking input.

use crate::analysis::{self, Bins, Options, Plot, Question, Report, Shape, TestId, Var};
use crate::edit::Command;
use crate::job::Job;
use crate::layout::{INSPECTOR_PAD, contains};
use crate::newgraph::{self, GraphChange};
use crate::numfmt;
use crate::paint::{Painter, sans, wrap_width};
use crate::quality::{self, Grouping};
use crate::qualityview::{self, Field};
use crate::sheetedit;
use crate::split::{Edge, PaneId};
use crate::studio::rect;
use crate::textedit::{Outcome as KeyOutcome, TextEdit};
use crate::view::{Hover, Viewer, shown_name};
use exodus_model::{Column, Connect, Designation, PlotKind, Window, Workbook, Worksheet};
use exodus_scene::{HAlign, Point, Rect, Scene};
use exodus_shell::{Modifiers, Request};
use exodus_stats::{Alternative, Bandwidth, Correlation, Posthoc};
use std::sync::Arc;

/// Above this many cells the work goes to a thread.
const THREAD_CELLS: usize = 4_000;
/// Columns one analysis takes.
const MAX_COLS: usize = 30;
/// Table rows the inspector draws.
const MAX_ROWS: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Column,
    Describe,
    Compare,
    Quality,
}

/// What a press on a control of the panel does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Tab(Tab),
    Question(Question),
    Test(TestId),
    Long(bool),
    Field(Field),
    Alternative(Alternative),
    Posthoc,
    Fewer,
    More,
    Standardize,
    Rank,
    Higher,
    Swap,
    Details,
    Distribution,
    Column(usize),
    Bins(Bins),
    Add,
    Copy,
    Histogram,
    Qq,
    Grouping(Grouping),
    /// Only the limits (`true`) or all of Nelson's rules.
    Rules(bool),
    Tick(usize),
    Stars(bool),
    GroupGraph,
    /// The ticked brackets on a graph that is there (`bracketon.rs`).
    BracketsOn,
    Density,
    /// Silverman (`true`) or Scott.
    Bandwidth(bool),
}

impl Cmd {
    /// The word scripts address the control by (`an:WORD`).
    pub fn id(self) -> String {
        match self {
            Cmd::Tab(t) => format!("{t:?}").to_ascii_lowercase(),
            Cmd::Question(q) => format!("q-{}", q.id()),
            Cmd::Test(t) => t.id(),
            Cmd::Long(true) => "long".into(),
            Cmd::Long(false) => "wide".into(),
            Cmd::Alternative(a) => format!("{a:?}").to_ascii_lowercase(),
            Cmd::Column(i) => format!("column-{i}"),
            Cmd::Bins(b) => format!("{b:?}").to_ascii_lowercase(),
            Cmd::Field(f) => format!("{f:?}").to_ascii_lowercase(),
            Cmd::Grouping(Grouping::Column(i)) => format!("by-column-{i}"),
            Cmd::Grouping(g) => format!("by-{g:?}").to_ascii_lowercase(),
            Cmd::Rules(false) => "allrules".into(),
            Cmd::Rules(true) => "limitsonly".into(),
            Cmd::Tick(i) => format!("pair-{i}"),
            Cmd::Stars(true) => "stars".into(),
            Cmd::Stars(false) => "pvalues".into(),
            Cmd::Bandwidth(false) => "bw-scott".into(),
            Cmd::Bandwidth(true) => "bw-silverman".into(),
            c => format!("{c:?}").to_ascii_lowercase(),
        }
    }
}

pub struct Hit {
    pub cmd: Cmd,
    pub rect: Rect,
    pub tip: String,
}

/// What a result is computed from.
#[derive(Clone, PartialEq)]
struct Key {
    book: usize,
    sheet: usize,
    cols: Vec<usize>,
    rows: (usize, usize),
    rev: u64,
    tab: Tab,
    question: Option<Question>,
    test: Option<TestId>,
    options: Options,
    distribution: bool,
}

/// A computed panel.
#[derive(Clone, Default)]
pub(crate) struct Out {
    question: Question,
    refusals: Vec<Option<&'static str>>,
    tests: Vec<TestId>,
    reason: &'static str,
    test: Option<TestId>,
    shape: Shape,
    long: bool,
    pub names: Vec<String>,
    /// Columns that hold numbers: index among the selected and title.
    pub number_columns: Vec<(usize, String)>,
    pub report: Option<Result<Report, String>>,
    distribution: Option<Report>,
    about: String,
    pub quality: Option<quality::Quality>,
    pub default_grouping: Option<Grouping>,
    /// Columns that could name the subgroups.
    pub group_columns: Vec<usize>,
    /// The graph of the groups with its brackets.
    brackets: Option<Report>,
    /// The graphs of the report on screen, drawn.
    pub pictures: Vec<Scene>,
    /// The histogram of the distribution, or why there is none.
    pub histogram: Option<Report>,
    pub histogram_picture: Option<Scene>,
    pub histogram_refused: Option<String>,
}

#[derive(Default)]
pub struct AnalysisUi {
    pub tab: Tab,
    question: Option<Question>,
    test: Option<TestId>,
    pub options: Options,
    details: bool,
    distribution: bool,
    pub hits: Vec<Hit>,
    /// The value being typed for "Against a value", and where.
    pub edit: Option<TextEdit>,
    pub edit_at: Option<Rect>,
    /// The field `edit` is for.
    pub(crate) editing: Field,
    pub(crate) refused: Option<&'static str>,
    job: Job<Key, Arc<Out>>,
    /// The live statistics of the column view.
    pub stats: Job<crate::sheetview::StatsKey, Vec<(String, crate::stats::Stats)>>,
    /// The panel on screen is older than the selection.
    stale: bool,
    /// The pane results open in: each as a tab there, so results do not pile up panes.
    result_pane: Option<PaneId>,
}

impl AnalysisUi {
    pub fn forget(&mut self) {
        self.job.clear();
        self.stats.clear();
    }
}

/// The inputs of one computation, copied out of the window.
struct Input {
    columns: Vec<Column>,
    designations: Vec<Designation>,
    rows: std::ops::Range<usize>,
    key: Key,
}

fn compute(input: Input) -> Out {
    let vars: Vec<Var> = input
        .columns
        .iter()
        .map(|c| Var::of(c, input.rows.clone()))
        .collect();
    let k = &input.key;
    let o = k.options;
    let mut out = Out {
        names: vars.iter().map(|v| v.name.clone()).collect(),
        number_columns: vars
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_label() && v.numbers > 0)
            .map(|(i, v)| (i, v.title.clone()))
            .collect(),
        long: analysis::long_form(&vars, &o),
        ..Out::default()
    };
    if k.tab == Tab::Describe {
        out.report = Some(analysis::describe(&vars));
        out.about = format!(
            "Descriptive statistics; columns {}; confidence 95%",
            out.names.join(", ")
        );
        if k.distribution {
            let i = column_of(&out.number_columns, o.column);
            out.distribution = i.map(|i| analysis::distribution(&vars[i]));
            if let Some(i) = i {
                let bandwidth = o.density.then_some(o.bandwidth);
                match analysis::histogram(&vars[i], o.bins, bandwidth) {
                    Ok(r) => {
                        out.histogram_picture = r.figures.first().and_then(|f| f.preview());
                        out.histogram = Some(r);
                    }
                    Err(why) => out.histogram_refused = Some(why),
                }
            }
        }
        return out;
    }
    if k.tab == Tab::Quality {
        let s = o.quality;
        out.default_grouping = Some(quality::default_grouping(&vars, &input.designations));
        out.group_columns = quality::group_columns(&vars, &input.designations);
        let limit = |v: Option<f64>| v.map_or("none".to_string(), numfmt::value);
        out.about = format!(
            "Quality control; columns {}; specification limits {} and {}; {}",
            out.names.join(", "),
            limit(s.lsl),
            limit(s.usl),
            if s.limits_only {
                "points outside 3 sigma marked"
            } else {
                "Nelson's rules 1 to 8"
            }
        );
        out.report = Some(quality::run(&vars, &input.designations, &s).map(|(q, r)| {
            out.quality = Some(q);
            out.pictures = r.figures.iter().filter_map(|f| f.preview()).collect();
            r
        }));
        return out;
    }
    out.refusals = Question::ALL
        .iter()
        .map(|&q| analysis::refusal(q, &vars))
        .collect();
    let allowed = |q: Question| analysis::refusal(q, &vars).is_none();
    let guess = analysis::guess(&vars, &input.designations);
    let question = k.question.filter(|&q| allowed(q)).or_else(|| {
        std::iter::once(guess)
            .chain(Question::ALL)
            .find(|&q| allowed(q))
    });
    let Some(question) = question else {
        out.report = Some(Err(analysis::refusal(guess, &vars)
            .unwrap_or("Select columns of numbers.")
            .to_string()));
        return out;
    };
    out.question = question;
    out.shape = Shape::of(&vars, &o);
    (out.tests, out.reason) = analysis::tests(question, out.shape);
    let test = k
        .test
        .filter(|t| out.tests.contains(t))
        .unwrap_or(out.tests[0]);
    out.test = Some(test);
    let request = analysis::Request {
        vars,
        question,
        test,
        options: o,
    };
    out.about = request.about();
    out.report = Some(request.run());
    if let Some(Ok(r)) = &out.report
        && let Some(c) = &r.compared
    {
        let b = qualityview::bracket_report(c, o.ticked, o.stars, &r.sentence);
        out.pictures = b.figures.iter().filter_map(|f| f.preview()).collect();
        out.brackets = Some(b);
    }
    out
}

/// The number column the distribution shows.
fn column_of(columns: &[(usize, String)], chosen: usize) -> Option<usize> {
    columns
        .iter()
        .find(|c| c.0 == chosen)
        .or(columns.first())
        .map(|c| c.0)
}

fn posthoc_name(p: Option<Posthoc>, test: TestId) -> &'static str {
    let p = p.unwrap_or(if test == TestId::Anova {
        Posthoc::Tukey
    } else {
        Posthoc::GamesHowell
    });
    analysis::POSTHOCS
        .iter()
        .find(|(m, _)| *m == p)
        .map_or("", |m| m.1)
}

/// Draws downward, recording the controls.
pub(crate) struct Draw<'a, 'p> {
    pub p: &'a mut Painter<'p>,
    pub x: f64,
    pub w: f64,
    pub y: f64,
    /// The hovered control, counted as `hits` is.
    hover: Option<usize>,
    hits: Vec<Hit>,
}

impl Draw<'_, '_> {
    pub(crate) fn text(&mut self, s: &str, size: f64, bold: bool, muted: bool) {
        let th = self.p.th;
        let color = if muted { th.muted } else { th.text };
        let lines = wrap_width(s, self.w, &|t| self.p.text_width(t, size, bold));
        for l in lines {
            let run = self.p.fit_run(sans(&l, size, bold, color), self.w);
            self.p
                .runs(self.x, self.y + size * 0.6, vec![run], HAlign::Left);
            self.y += size + 5.0;
        }
    }

    pub(crate) fn rule(&mut self) {
        self.y += 6.0;
        let c = self.p.th.line;
        self.p.hline(self.x, self.x + self.w, self.y, c);
        self.y += 10.0;
    }

    pub(crate) fn control(
        &mut self,
        cmd: Cmd,
        b: Rect,
        label: &str,
        on: bool,
        off: Option<&str>,
        tip: &str,
    ) {
        let th = self.p.th;
        let hover = off.is_none() && self.hover == Some(self.hits.len());
        let fill = if on {
            th.selected
        } else if hover {
            th.inset
        } else {
            th.field
        };
        if off.is_some() {
            // Off: no face, faint text; the tooltip says why.
            self.p.round(b, 7.0, None, Some(th.line));
        } else {
            self.p.round(b, 7.0, Some(fill), Some(th.line));
        }
        let color = if off.is_some() {
            crate::paint::with_alpha(th.muted, 0.55)
        } else {
            th.text
        };
        let run = self.p.fit_run(sans(label, 11.5, on, color), b.width - 8.0);
        self.p.runs(
            b.x + b.width / 2.0,
            b.y + b.height / 2.0,
            vec![run],
            HAlign::Center,
        );
        self.hits.push(Hit {
            cmd,
            rect: b,
            tip: off.unwrap_or(tip).to_string(),
        });
    }

    /// Controls side by side, wrapping to the next line.
    pub(crate) fn chips(&mut self, items: &[(Cmd, String, bool, Option<&str>, String)]) {
        let mut at = self.x;
        for (cmd, label, on, off, tip) in items {
            let width = (self.p.text_width(label, 11.5, *on) + 18.0).min(self.w);
            if at + width > self.x + self.w + 0.5 {
                at = self.x;
                self.y += 27.0;
            }
            let b = rect(at, self.y, width, 23.0);
            self.control(*cmd, b, label, *on, *off, tip);
            at += width + 4.0;
        }
        if !items.is_empty() {
            self.y += 29.0;
        }
    }

    pub(crate) fn pair(&mut self, label: &str, value: &str) {
        let th = self.p.th;
        let lw = self.p.text_width(label, 11.5, false) + 10.0;
        let vw = self.p.text_width(value, 11.5, true);
        if lw + vw <= self.w {
            self.p.text(
                self.x,
                self.y + 7.0,
                label,
                11.5,
                false,
                th.muted,
                HAlign::Left,
            );
            self.p.text(
                self.x + self.w,
                self.y + 7.0,
                value,
                11.5,
                true,
                th.text,
                HAlign::Right,
            );
            self.y += 18.0;
        } else {
            self.text(label, 11.5, false, true);
            self.text(value, 11.5, true, false);
        }
    }

    /// The first column and the columns the table says to show.
    pub(crate) fn table(&mut self, t: &analysis::Table) {
        let th = self.p.th;
        self.text(&t.title, 12.0, true, true);
        self.y += 2.0;
        let show: Vec<usize> = t
            .show
            .iter()
            .copied()
            .filter(|&i| i < t.head.len())
            .collect();
        if show.is_empty() {
            for row in &t.rows {
                for v in row {
                    self.text(&v.shown(), 11.5, false, false);
                }
            }
            return;
        }
        let label = self
            .p
            .text_width(&t.head[0], 11.0, true)
            .max(
                t.rows
                    .iter()
                    .take(MAX_ROWS)
                    .filter_map(|r| r.first())
                    .map(|v| self.p.text_width(&v.shown(), 11.5, false))
                    .fold(0.0, f64::max),
            )
            .min(self.w * 0.45)
            + 8.0;
        let cw = (self.w - label) / show.len() as f64;
        let cell = |d: &mut Self, s: &str, i: usize, bold: bool, muted: bool| {
            let color = if muted { th.muted } else { th.text };
            let (width, at, align) = match i {
                0 => (label - 6.0, d.x, HAlign::Left),
                k => (cw - 4.0, d.x + label + k as f64 * cw, HAlign::Right),
            };
            let run = d.p.fit_run(sans(s, 11.5, bold, color), width);
            d.p.runs(at, d.y + 7.0, vec![run], align);
        };
        cell(self, &t.head[0], 0, false, true);
        for (k, &i) in show.iter().enumerate() {
            cell(self, &t.head[i], k + 1, false, true);
        }
        self.y += 18.0;
        for row in t.rows.iter().take(MAX_ROWS) {
            cell(
                self,
                &row.first().map_or(String::new(), |v| v.shown()),
                0,
                false,
                false,
            );
            for (k, &i) in show.iter().enumerate() {
                let mut s = row.get(i).map_or(String::new(), |v| v.shown());
                if let Some(analysis::Val::N(v)) = row.get(i) {
                    for digits in (3..5).rev() {
                        if self.p.text_width(&s, 11.5, false) <= cw - 4.0 {
                            break;
                        }
                        s = numfmt::sig(*v, digits);
                    }
                }
                cell(self, &s, k + 1, false, false);
            }
            self.y += 17.0;
        }
        if t.rows.len() > MAX_ROWS {
            self.text(
                &format!(
                    "and {} more rows (Add to project writes all)",
                    t.rows.len() - MAX_ROWS
                ),
                11.0,
                false,
                true,
            );
        }
        self.y += 6.0;
    }
}

impl Viewer {
    /// The switch beside the caption: Column, Describe, Compare.
    pub fn draw_analysis_tabs(&mut self, p: &mut Painter<'_>, ins: Rect) {
        let right = ins.x + ins.width - INSPECTOR_PAD;
        let mut at = right;
        let tab = self.analysis.tab;
        let items = [
            (
                Tab::Quality,
                "Quality",
                "Control charts and process capability",
            ),
            (
                Tab::Compare,
                "Compare",
                "Test whether the columns differ or are related",
            ),
            (
                Tab::Describe,
                "Describe",
                "Statistics and distribution of the columns. Q1 and Q3: Origin's empirical distribution with averaging",
            ),
            (Tab::Column, "Column", "The column's labels and statistics"),
        ];
        let hover = match self.hover {
            Hover::Analysis(i) => Some(i),
            _ => None,
        };
        for (t, label, tip) in items {
            let w = p.text_width(label, 11.0, true) + 9.0;
            at -= w;
            let b = rect(at, ins.y + INSPECTOR_PAD - 4.0, w, 20.0);
            crate::inspector::segment(p, b, t == tab, hover == Some(self.analysis.hits.len()));
            let th = p.th;
            p.text(
                b.x + w / 2.0,
                b.y + 10.0,
                label,
                11.0,
                t == tab,
                if t == tab { th.text } else { th.muted },
                HAlign::Center,
            );
            self.analysis.hits.push(Hit {
                cmd: Cmd::Tab(t),
                rect: b,
                tip: tip.into(),
            });
        }
    }

    /// The selection the panel is about: book row, sheet, columns and rows.
    fn analysis_block(&self) -> Option<(usize, usize, Vec<usize>, std::ops::Range<usize>)> {
        let (b, s, sel) = self.cells_sel()?;
        let ws = self.worksheet(b, s)?;
        let block = sel.block(sheetedit::rows(ws), ws.columns.len());
        let cols: Vec<usize> = block
            .cols
            .clone()
            .filter(|&c| c < ws.columns.len())
            .take(MAX_COLS)
            .collect();
        Some((b, s, cols, block.rows.clone()))
    }

    /// The computed panel for the selection, started if it is new.
    fn analysis_out(&mut self) -> Option<Arc<Out>> {
        let (book, sheet, cols, rows) = self.analysis_block()?;
        let ui = &self.analysis;
        let key = Key {
            book,
            sheet,
            cols,
            rows: (rows.start, rows.end),
            rev: self.data_rev,
            tab: ui.tab,
            question: ui.question,
            test: ui.test,
            options: ui.options,
            distribution: ui.distribution,
        };
        let large = key.cols.len() * rows.len() > THREAD_CELLS;
        let mut job = std::mem::take(&mut self.analysis.job);
        let ws = self.worksheet(book, sheet);
        let have = job
            .get(&key, large, || {
                let input = Input {
                    columns: ws.map_or(Vec::new(), |ws| {
                        key.cols.iter().map(|&c| ws.columns[c].clone()).collect()
                    }),
                    designations: ws.map_or(Vec::new(), |ws| {
                        key.cols
                            .iter()
                            .map(|&c| ws.columns[c].designation)
                            .collect()
                    }),
                    rows,
                    key: key.clone(),
                };
                move || Arc::new(compute(input))
            })
            .cloned();
        self.analysis.stale = have.is_none();
        let out = have.or_else(|| job.last().cloned());
        self.analysis.job = job;
        out
    }

    /// The panel in place of the column inspector.
    pub fn draw_analysis(&mut self, p: &mut Painter<'_>, ins: Rect) {
        let out = self.analysis_out();
        let th = p.th;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let mut y = ins.y + INSPECTOR_PAD;
        let tab = self.analysis.tab;
        let compare = tab == Tab::Compare;
        let title = out.as_ref().map_or(String::new(), |o| {
            format!(
                "Column{} {}",
                if o.names.len() == 1 { "" } else { "s" },
                o.names.join(", ")
            )
        });
        // No caption: the switch beside it already says which view this is.
        crate::draw::heading(p, x, &mut y, "", &title);
        self.draw_analysis_tabs(p, ins);
        let mut d = Draw {
            p,
            x,
            w,
            y,
            hover: match self.hover {
                Hover::Analysis(i) => i.checked_sub(self.analysis.hits.len()),
                _ => None,
            },
            hits: Vec::new(),
        };
        if self.analysis.stale {
            d.text("Computing...", 12.0, true, true);
            d.y += 4.0;
        }
        let Some(out) = out else {
            if !self.analysis.job.pending() && !self.analysis.stale {
                d.p.text(
                    x,
                    d.y + 7.0,
                    "Select columns.",
                    12.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
            }
            self.analysis.hits.append(&mut d.hits);
            return;
        };
        let mut edit_at = None;
        if tab == Tab::Quality {
            self.draw_quality(&mut d, &out, &mut edit_at);
        } else {
            if compare {
                self.draw_questions(&mut d, &out, &mut edit_at);
            }
            match &out.report {
                Some(Err(why)) => {
                    let lines = wrap_width(why, w, &|t| d.p.text_width(t, 12.5, false));
                    for l in lines {
                        d.p.text(x, d.y + 8.0, &l, 12.5, false, th.warn, HAlign::Left);
                        d.y += 18.0;
                    }
                }
                Some(Ok(report)) => {
                    self.draw_result(&mut d, report, compare);
                    if let Some(c) = &report.compared {
                        self.draw_brackets(&mut d, &out, c);
                    }
                }
                None => {}
            }
            if !compare {
                self.draw_distribution(&mut d, &out, &mut edit_at);
            }
        }
        self.analysis.hits.append(&mut d.hits);
        self.analysis.edit_at = edit_at;
        if let Some(b) = edit_at
            && let Some(e) = self.analysis.edit.clone()
        {
            self.edit_box(p, b, &e, self.analysis.refused.is_some());
        }
    }

    fn draw_questions(&self, d: &mut Draw<'_, '_>, out: &Out, edit_at: &mut Option<Rect>) {
        if out.refusals.is_empty() {
            return;
        }
        let o = self.analysis.options;
        d.text("What are these data?", 12.0, true, true);
        d.y += 3.0;
        let chips: Vec<_> = Question::ALL
            .iter()
            .zip(&out.refusals)
            .map(|(&q, &why)| {
                (
                    Cmd::Question(q),
                    q.name().to_string(),
                    q == out.question && out.test.is_some(),
                    why,
                    q.tip().to_string(),
                )
            })
            .collect();
        d.chips(&chips);
        let Some(test) = out.test else {
            return;
        };
        let chip =
            |cmd, label: &str, on, tip: &str| (cmd, label.to_string(), on, None, tip.to_string());
        if out.question == Question::Groups && out.names.len() == 2 {
            d.chips(&[
                chip(
                    Cmd::Long(false),
                    "A group per column",
                    !out.long,
                    "Each column holds the values of one group",
                ),
                chip(
                    Cmd::Long(true),
                    "Values and group names",
                    out.long,
                    "One column holds the values, the other says which group each row is in",
                ),
            ]);
        }
        if out.question == Question::Value {
            self.draw_field(
                d,
                Field::Mu,
                "Value",
                &numfmt::value(o.mu),
                "The value to compare with; click to type",
                edit_at,
            );
            d.y += 2.0;
            if let Some(why) = self.analysis.refused {
                d.text(why, 11.0, false, false);
            }
        }
        if out.tests.len() > 1 {
            d.text("Test", 12.0, true, true);
            d.y += 3.0;
            for (i, &t) in out.tests.iter().enumerate() {
                let b = rect(d.x, d.y, d.w, 22.0);
                let label = if i == 0 {
                    format!("{} (recommended)", t.name())
                } else {
                    t.name().to_string()
                };
                let tip = format!("Use the {}", t.name());
                d.control(Cmd::Test(t), b, &label, t == test, None, &tip);
                d.y += 25.0;
            }
        } else {
            d.text(test.name(), 12.0, true, false);
        }
        d.text(out.reason, 11.0, false, true);
        d.y += 4.0;
        if test.one_sided() {
            d.chips(&[
                chip(
                    Cmd::Alternative(Alternative::TwoSided),
                    "Two-sided",
                    o.alternative == Alternative::TwoSided,
                    "Test for a difference in either direction",
                ),
                chip(
                    Cmd::Alternative(Alternative::Less),
                    "First smaller",
                    o.alternative == Alternative::Less,
                    "One-sided: the first is smaller",
                ),
                chip(
                    Cmd::Alternative(Alternative::Greater),
                    "First larger",
                    o.alternative == Alternative::Greater,
                    "One-sided: the first is larger",
                ),
            ]);
        }
        if out.question == Question::Groups
            && out.shape.groups >= 3
            && matches!(test, TestId::Anova | TestId::WelchAnova)
        {
            let label = format!("Pairs: {}", posthoc_name(o.posthoc, test));
            d.chips(&[chip(
                Cmd::Posthoc,
                &label,
                false,
                "The method of the pairwise comparisons; click for the next one. Dunnett compares with the first group",
            )]);
        }
        if test == TestId::Matrix {
            d.chips(&[chip(
                Cmd::Rank,
                &format!("Coefficient: {:?}", o.rank),
                false,
                "Pearson, Spearman or Kendall; click for the next one",
            )]);
        }
        if matches!(test, TestId::Pca | TestId::KMeans) {
            d.chips(&[chip(
                Cmd::Standardize,
                "Standardized columns",
                o.standardize,
                "Give every column mean 0 and SD 1 first, so units do not decide",
            )]);
        }
        if test == TestId::KMeans {
            let label = format!("k = {}", o.k);
            d.chips(&[
                chip(Cmd::Fewer, "Fewer", false, "One cluster fewer"),
                chip(Cmd::More, &label, false, "One cluster more"),
                chip(Cmd::More, "More", false, "One cluster more"),
            ]);
        }
        if test == TestId::Roc {
            d.chips(&[
                chip(
                    Cmd::Higher,
                    if o.higher {
                        "High score is positive"
                    } else {
                        "Low score is positive"
                    },
                    false,
                    "Which end of the score points to the positive class; click to flip",
                ),
                chip(
                    Cmd::Swap,
                    "Swap positive class",
                    o.swap,
                    "Count the other class as positive",
                ),
            ]);
        }
        d.rule();
    }

    fn draw_result(&self, d: &mut Draw<'_, '_>, r: &Report, compare: bool) {
        if compare {
            d.text(&r.sentence, 13.0, true, false);
            d.y += 4.0;
        }
        let graph = r.plot.is_some();
        d.chips(&[
            (
                Cmd::Add,
                if graph {
                    "Add to project with graph".into()
                } else {
                    "Add to project".into()
                },
                false,
                None,
                "Write the result as a new workbook; one undo step".into(),
            ),
            (
                Cmd::Copy,
                "Copy".into(),
                false,
                None,
                "Copy the sentence and the tables as text".into(),
            ),
        ]);
        for (k, v) in &r.facts {
            d.pair(k, &v.shown());
        }
        if !r.facts.is_empty() {
            d.y += 6.0;
        }
        if let Some(m) = &r.matrix {
            d.matrix(m);
        }
        for t in &r.tables {
            match t.name {
                "More" => {
                    d.chips(&[(
                        Cmd::Details,
                        if self.analysis.details {
                            "Less".into()
                        } else {
                            "More statistics".into()
                        },
                        self.analysis.details,
                        None,
                        "Sum, range, spread, shape and mode".into(),
                    )]);
                    if self.analysis.details {
                        d.table(t);
                    }
                }
                // Written to the sheet; too long for the inspector.
                "Life table" | "p values" => {}
                _ => d.table(t),
            }
        }
        if !r.checks.is_empty() || !r.advice.is_empty() {
            d.text("Checks", 12.0, true, true);
            d.y += 2.0;
            for c in &r.checks {
                d.text(c, 11.5, false, false);
            }
            for a in &r.advice {
                d.text(a, 11.5, true, false);
            }
        }
    }

    fn draw_distribution(&self, d: &mut Draw<'_, '_>, out: &Out, edit_at: &mut Option<Rect>) {
        if out.number_columns.is_empty() {
            return;
        }
        d.rule();
        let open = self.analysis.distribution;
        d.chips(&[(
            Cmd::Distribution,
            if open {
                "Hide distribution".into()
            } else {
                "Distribution".into()
            },
            open,
            None,
            "Normality tests, outlier tests, histogram and Q-Q plot".into(),
        )]);
        if !open {
            return;
        }
        let chosen = column_of(&out.number_columns, self.analysis.options.column);
        if out.number_columns.len() > 1 {
            let chips: Vec<_> = out
                .number_columns
                .iter()
                .map(|(i, name)| {
                    (
                        Cmd::Column(*i),
                        name.clone(),
                        Some(*i) == chosen,
                        None,
                        format!("Show the distribution of {name}"),
                    )
                })
                .collect();
            d.chips(&chips);
        }
        let Some(report) = &out.distribution else {
            return;
        };
        d.text(&report.sentence, 12.0, true, false);
        d.y += 4.0;
        for t in &report.tables {
            d.table(t);
        }
        let bins: Vec<_> = Bins::ALL
            .iter()
            .map(|&(b, name)| {
                (
                    Cmd::Bins(b),
                    name.to_string(),
                    b == self.analysis.options.bins,
                    None,
                    "The rule the histogram takes its bins from".to_string(),
                )
            })
            .collect();
        d.chips(&bins);
        self.draw_density(d, out, edit_at);
        d.chips(&[
            (
                Cmd::Histogram,
                "Add histogram".into(),
                false,
                None,
                "Write the bins as columns and draw them; one undo step".into(),
            ),
            (
                Cmd::Qq,
                "Add Q-Q plot".into(),
                false,
                None,
                "Write the quantiles as columns and draw them; one undo step".into(),
            ),
        ]);
    }

    /// The tooltip of the control at `pos`.
    pub fn analysis_tip(&self, pos: Point) -> Option<String> {
        self.analysis
            .hits
            .iter()
            .find(|h| contains(h.rect, pos))
            .map(|h| h.tip.clone())
    }

    /// Analysis > Describe Columns and Compare Columns: the panel of the selected cells,
    /// with the inspector shown.
    pub fn open_analysis(&mut self, tab: Tab) {
        if self.cells_in_focus().is_none() {
            return;
        }
        if self.chrome().inspector.is_none() {
            self.toggle_inspector();
        }
        self.analysis_do(Cmd::Tab(tab));
    }

    /// Opens tree row `row` beside the focused data, without moving the focus there.
    pub fn show_result(&mut self, row: usize) {
        let data = self.ws.focus;
        match self.analysis.result_pane {
            Some(p) if p != data && self.ws.panes.contains_key(&p) => self.ws.tab_behind(p, row),
            _ => {
                self.analysis.result_pane = Some(self.ws.split(data, Edge::Right, row));
                self.ws.focus = data;
            }
        }
        self.ensure_graph(row);
    }

    pub fn analysis_at(&self, pos: Point) -> Option<usize> {
        self.analysis
            .hits
            .iter()
            .position(|h| contains(h.rect, pos))
    }

    /// A press in the inspector while cells are selected. Returns whether a control took it.
    pub fn press_analysis(&mut self, pos: Point) -> bool {
        if self.analysis.edit.is_some() {
            if self.analysis.edit_at.is_some_and(|r| contains(r, pos)) {
                return true;
            }
            self.commit_value();
        }
        let Some(cmd) = self
            .analysis
            .hits
            .iter()
            .find(|h| contains(h.rect, pos))
            .map(|h| h.cmd)
        else {
            return self.analysis.tab != Tab::Column;
        };
        self.analysis_do(cmd);
        true
    }

    fn analysis_do(&mut self, cmd: Cmd) {
        // A control that is off says why in its tooltip and does nothing.
        if let Cmd::Question(q) = cmd
            && self.analysis.job.last().is_some_and(|o| {
                Question::ALL
                    .iter()
                    .zip(&o.refusals)
                    .any(|(&a, why)| a == q && why.is_some())
            })
        {
            return;
        }
        let ui = &mut self.analysis;
        let o = &mut ui.options;
        match cmd {
            Cmd::Tab(t) => {
                ui.tab = t;
                ui.edit = None;
                ui.refused = None;
                self.studio.details.offset = 0.0;
                if t != Tab::Column {
                    self.set_values = None;
                }
            }
            Cmd::Question(q) => {
                ui.question = Some(q);
                ui.test = None;
                o.posthoc = None;
                o.alternative = Alternative::TwoSided;
                o.ticked = 0;
            }
            Cmd::Test(t) => {
                ui.test = Some(t);
                o.ticked = 0;
            }
            Cmd::Long(long) => {
                o.long = Some(long);
                o.ticked = 0;
            }
            Cmd::Field(field) => {
                let q = o.quality;
                let now = match field {
                    Field::Mu => numfmt::value(o.mu),
                    Field::Size => q.size.to_string(),
                    Field::Lsl => q.lsl.map_or(String::new(), numfmt::value),
                    Field::Usl => q.usl.map_or(String::new(), numfmt::value),
                    Field::Bandwidth => match o.bandwidth {
                        Bandwidth::Given(h) => numfmt::value(h),
                        _ => String::new(),
                    },
                };
                ui.editing = field;
                ui.edit = Some(TextEdit::new(&now));
                ui.refused = None;
            }
            Cmd::Grouping(g) => o.quality.grouping = Some(g),
            Cmd::Rules(limits_only) => o.quality.limits_only = limits_only,
            Cmd::Tick(i) => o.ticked ^= 1 << i,
            Cmd::Stars(stars) => o.stars = stars,
            Cmd::Density => {
                o.density = !o.density;
                ui.refused = None;
            }
            Cmd::Bandwidth(silverman) => {
                o.bandwidth = if silverman {
                    Bandwidth::Silverman
                } else {
                    Bandwidth::Scott
                };
                ui.refused = None;
            }
            Cmd::GroupGraph => self.add_bracket_graph(),
            Cmd::BracketsOn => {
                if let Some(c) = self.current_out().and_then(|out| {
                    out.report
                        .as_ref()
                        .and_then(|r| r.as_ref().ok())
                        .and_then(|r| r.compared.clone())
                }) {
                    self.add_brackets_on(&c);
                }
            }
            Cmd::Alternative(a) => o.alternative = a,
            Cmd::Posthoc => {
                let now = ui
                    .job
                    .last()
                    .and_then(|out| out.test)
                    .map_or("", |t| posthoc_name(o.posthoc, t));
                o.ticked = 0;
                let all = analysis::POSTHOCS;
                let i = all.iter().position(|m| m.1 == now).unwrap_or(0);
                o.posthoc = Some(all[(i + 1) % all.len()].0);
            }
            Cmd::Fewer => o.k = o.k.saturating_sub(1).max(1),
            Cmd::More => o.k = (o.k + 1).min(12),
            Cmd::Standardize => o.standardize = !o.standardize,
            Cmd::Rank => {
                o.rank = match o.rank {
                    Correlation::Pearson => Correlation::Spearman,
                    Correlation::Spearman => Correlation::Kendall,
                    Correlation::Kendall => Correlation::Pearson,
                }
            }
            Cmd::Higher => o.higher = !o.higher,
            Cmd::Swap => o.swap = !o.swap,
            Cmd::Details => ui.details = !ui.details,
            Cmd::Distribution => ui.distribution = !ui.distribution,
            Cmd::Column(i) => o.column = i,
            Cmd::Bins(b) => o.bins = b,
            Cmd::Add => self.add_result(),
            Cmd::Copy => self.copy_result(),
            Cmd::Histogram => self.add_distribution_graph(false),
            Cmd::Qq => self.add_distribution_graph(true),
        }
    }

    pub fn commit_value(&mut self) {
        let Some(e) = self.analysis.edit.take() else {
            return;
        };
        let text = e.text.trim();
        let number = text.parse::<f64>().ok().filter(|v| v.is_finite());
        let field = self.analysis.editing;
        let o = &mut self.analysis.options;
        let refused = match (field, number) {
            (Field::Mu, Some(v)) => {
                o.mu = v;
                None
            }
            (Field::Size, Some(v)) if (1.0..=100.0).contains(&v) && v.fract() == 0.0 => {
                o.quality.size = v as usize;
                None
            }
            (Field::Size, _) => Some("A subgroup holds a whole number of values from 1 to 100."),
            (Field::Lsl, v) if v.is_some() || text.is_empty() => {
                o.quality.lsl = v;
                None
            }
            (Field::Usl, v) if v.is_some() || text.is_empty() => {
                o.quality.usl = v;
                None
            }
            (Field::Bandwidth, Some(v)) if v > 0.0 => {
                o.bandwidth = Bandwidth::Given(v);
                None
            }
            (Field::Bandwidth, _) if text.is_empty() => None,
            (Field::Bandwidth, _) => Some("A bandwidth is a number above 0."),
            _ => Some("That is not a number; the value was not changed."),
        };
        self.analysis.refused = refused;
    }

    pub fn analysis_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let Some(e) = self.analysis.edit.as_mut() else {
            return false;
        };
        match e.key(text, key, mods.shift, mods.cmd) {
            KeyOutcome::Edited => true,
            KeyOutcome::Ignored => false,
            KeyOutcome::Commit | KeyOutcome::Next { .. } => {
                self.commit_value();
                true
            }
            KeyOutcome::Cancel => {
                self.analysis.edit = None;
                true
            }
        }
    }

    /// The result on screen, only when it belongs to the selection as it is now.
    fn current_out(&mut self) -> Option<Arc<Out>> {
        let out = self.analysis_out();
        if self.analysis.stale {
            self.flash = Some("Still computing".into());
            return None;
        }
        out
    }

    fn copy_result(&mut self) {
        let Some(out) = self.current_out() else {
            return;
        };
        let Some(Ok(r)) = &out.report else {
            return;
        };
        self.save.requests.push(Request::CopyText(r.text()));
        self.flash = Some("Copied the result".into());
    }

    fn add_result(&mut self) {
        let Some(out) = self.current_out() else {
            return;
        };
        if let Some(Ok(r)) = &out.report {
            self.add_report(r, &out.about);
        }
    }

    fn add_distribution_graph(&mut self, qq: bool) {
        let Some(out) = self.current_out() else {
            return;
        };
        let Some((book, sheet, cols, rows)) = self.analysis_block() else {
            return;
        };
        let bins = self.analysis.options.bins;
        let Some(column) = column_of(&out.number_columns, self.analysis.options.column) else {
            return;
        };
        let Some(c) = self
            .worksheet(book, sheet)
            .and_then(|ws| ws.columns.get(*cols.get(column)?))
        else {
            return;
        };
        let v = Var::of(c, rows);
        let o = self.analysis.options;
        let report = if qq {
            analysis::qq(&v)
        } else {
            analysis::histogram(&v, bins, o.density.then_some(o.bandwidth))
        };
        match report {
            Ok(r) => {
                let about = format!("{}; column {}", r.title, v.name);
                self.add_report(&r, &about);
            }
            Err(why) => self.flash = Some(why),
        }
    }

    fn add_bracket_graph(&mut self) {
        let Some(out) = self.current_out() else {
            return;
        };
        if let Some(r) = &out.brackets {
            self.add_report(r, &out.about);
        }
    }

    /// Adds the result as a workbook, with its graphs where it has them, as one undo step.
    fn add_report(&mut self, r: &Report, about: &str) {
        let mut folder = self.folder.clone();
        // The fits' folder is rebuilt whole by their steps.
        if let Some(i) = self.fits.folder
            && folder.first() == Some(&i)
        {
            folder.clear();
        }
        let mut f = &self.project.root;
        for &i in &folder {
            match f.folders.get(i) {
                Some(x) => f = x,
                None => return,
            }
        }
        let index = f.windows.len();
        let id = self.project.next_window_id();
        let name = self.free_book_name();
        let sheets: Vec<Worksheet> = r
            .sheets(about)
            .into_iter()
            .map(|(name, columns)| Worksheet { name, columns })
            .collect();
        let count = usize::from(r.plot.is_some()) + r.figures.len();
        let mut free = newgraph::unique_names(&self.project, count).into_iter();
        let mut graphs = Vec::new();
        if let Some((plot, x_title, y_title)) = &r.plot
            && let Some(data) = sheets.iter().rev().nth(r.figures.len())
            && let Some(graph_name) = free.next()
        {
            let src = newgraph::Source {
                book: &name,
                book_id: id,
                sheet: &data.name,
                columns: &data.columns,
            };
            if let Some(mut g) = result_graph(plot, &src, &graph_name) {
                g.label = r.title.clone();
                if let Some(layer) = g.layers.first_mut() {
                    layer.x.title = x_title.clone();
                    layer.y.title = y_title.clone();
                }
                graphs.push(g);
            }
        }
        for f in &r.figures {
            let Some(data) = sheets.iter().find(|s| s.name == f.sheet) else {
                continue;
            };
            let Some(graph_name) = free.next() else {
                break;
            };
            let src = newgraph::Source {
                book: &name,
                book_id: id,
                sheet: &data.name,
                columns: &data.columns,
            };
            graphs.push(f.graph(&src, &graph_name, false));
        }
        for (k, g) in graphs.iter_mut().enumerate() {
            g.id = exodus_model::WindowId(id.0 + 1 + k as u32);
        }
        let change = GraphChange {
            folder,
            index,
            books: vec![Workbook {
                id,
                name: name.clone(),
                label: r.title.clone(),
                sheets,
            }],
            graphs,
            matrices: Vec::new(),
            rescale: None,
        };
        let drawn = change
            .graphs
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let from = self
            .analysis_block()
            .and_then(|(b, ..)| match self.window(b) {
                Some(Window::Workbook(wb)) => Some(shown_name(&self.project, wb.id, &wb.name)),
                _ => None,
            })
            .unwrap_or_default();
        let cmd = Command {
            label: format!("Add {}", r.title),
            changes: Vec::new(),
            fit: None,
            sheet: None,
            graph: Some(Box::new(change.clone())),
            style: None,
            tree: None,
        };
        let mut store = crate::interact::ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.graph_changed(&change, true);
        self.flash = Some(if drawn.is_empty() {
            format!("{name}: {} from {from}", r.title)
        } else {
            format!("{name} and {drawn}: {} from {from}", r.title)
        });
    }

    /// Waits for the thread behind the panel (scripts and tests).
    pub fn analysis_wait(&mut self) {
        self.analysis.job.wait();
        self.analysis.stats.wait();
    }

    pub fn analysis_pending(&self) -> bool {
        self.analysis.job.pending() || self.analysis.stats.pending()
    }

    /// Takes a finished result. Returns whether the window has to redraw.
    pub fn analysis_poll(&mut self) -> bool {
        let panel = self.analysis.job.poll();
        self.analysis.stats.poll() || panel
    }

    /// The panel's result as text, for scripts.
    pub fn analysis_info(&mut self) -> String {
        match self.analysis_out() {
            _ if self.analysis.stale => "computing".into(),
            Some(o) => {
                let mut s = format!(
                    "tab {:?}; test {:?}; {}\n",
                    self.analysis.tab, o.test, o.about
                );
                match &o.report {
                    Some(Ok(r)) => s.push_str(&r.text()),
                    Some(Err(e)) => s.push_str(e),
                    None => {}
                }
                for d in o.distribution.iter().chain(&o.histogram) {
                    s.push('\n');
                    s.push_str(&d.text());
                }
                s
            }
            None => "no panel".into(),
        }
    }
}

/// The graph of a result's data sheet: Origin's default look, then what the plot needs.
fn result_graph(
    plot: &Plot,
    src: &newgraph::Source<'_>,
    name: &str,
) -> Option<exodus_model::Graph> {
    let kind = match plot {
        Plot::Qq | Plot::Scores | Plot::Clusters => PlotKind::Scatter,
        Plot::Roc | Plot::Survival => PlotKind::Line,
    };
    // The columns that are plotted: from the first X to the last Y.
    let first = src
        .columns
        .iter()
        .position(|c| c.designation == Designation::X)?;
    let end = match plot {
        Plot::Scores => (first + 2).min(src.columns.len()),
        _ => src.columns.len(),
    };
    let plan = newgraph::plan(src.columns, first..end).ok()?;
    let mut g = newgraph::build(src, &plan, kind, name);
    let layer = g.layers.first_mut()?;
    match plot {
        Plot::Qq => {
            if let Some(line) = layer.plots.get_mut(1) {
                line.kind = PlotKind::Line;
                line.style.symbol = exodus_model::Symbol::None;
            }
        }
        Plot::Survival => {
            for p in &mut layer.plots {
                p.style.connect = Connect::StepHorizontal;
            }
            layer.y.from = 0.0;
            layer.y.to = 1.05;
        }
        Plot::Roc => {
            for a in [&mut layer.x, &mut layer.y] {
                (a.from, a.to) = (0.0, 1.0);
            }
            if let Some(chance) = layer.plots.get_mut(1) {
                chance.style.color = newgraph::COLORS[1];
                // Origin's "dash" at this width, so Save can write the graph into the file.
                let w = chance.style.line_width;
                let unit = if w > 0.0 { w.max(0.5) } else { 1.0 };
                chance.style.dash = vec![4.0 * unit, 2.0 * unit];
            }
            layer.legend = None;
        }
        Plot::Scores => layer.legend = None,
        Plot::Clusters => {}
    }
    Some(g)
}
