//! The inspector's parts that show statistics as pictures: quality control, the brackets of
//! a comparison, the density over a histogram and the correlation matrix.

use crate::analysis::{Compared, Matrix, Report, Val, p_text};
use crate::analysisview::{Cmd, Draw, Out};
use crate::numfmt;
use crate::paint::{sans, with_alpha};
use crate::quality::Grouping;
use crate::statgraph::{self, Bracket};
use crate::studio::rect;
use crate::view::Viewer;
use exodus_scene::{Color, HAlign, Item, Scene};
use exodus_stats::Bandwidth;

/// A value typed into the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Field {
    /// The value of "Against a value".
    #[default]
    Mu,
    /// Values per subgroup.
    Size,
    Lsl,
    Usl,
    Bandwidth,
}

/// Pairs that can be ticked for a bracket.
pub const MAX_TICKS: usize = 64;
/// Broken rules the panel lists.
const MAX_BROKEN: usize = 12;

/// The graph of the groups with a bracket for each ticked pair, as a report to add.
pub fn bracket_report(c: &Compared, ticked: u64, stars: bool, sentence: &str) -> Report {
    let brackets: Vec<Bracket> = c
        .pairs
        .iter()
        .take(MAX_TICKS)
        .enumerate()
        .filter(|(i, _)| ticked >> i & 1 == 1)
        .map(|(_, &(a, b, p))| Bracket {
            a: a + 1,
            b: b + 1,
            text: if stars {
                statgraph::stars(p).to_string()
            } else {
                format!("p = {}", p_text(p))
            },
        })
        .collect();
    let title = format!("Groups {}", c.names.join(", "));
    let title = match title.char_indices().nth(60) {
        Some((at, _)) => format!("{} ...", &title[..at]),
        None => title,
    };
    let mut facts = vec![("p values from".to_string(), Val::T(c.method.clone()))];
    if stars {
        facts.push((
            "Stars".into(),
            Val::T("* p < 0.05, ** p < 0.01, *** p < 0.001, **** p < 0.0001, ns not".into()),
        ));
    }
    let figure = statgraph::groups(&c.names, &c.values, &brackets, &c.title, &title);
    Report {
        title,
        sentence: sentence.to_string(),
        facts,
        figures: vec![figure],
        ..Report::default()
    }
}

/// An opaque colour.
const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

/// Blue for -1, white for 0, red for 1.
fn heat(r: f64) -> Color {
    let end = if r < 0.0 {
        rgb(33, 102, 172)
    } else {
        rgb(178, 24, 43)
    };
    let t = r.abs().min(1.0);
    let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    rgb(mix(247, end.r), mix(247, end.g), mix(247, end.b))
}

impl Draw<'_, '_> {
    /// A graph as it will look, on white paper, as wide as the panel.
    pub(crate) fn graph(&mut self, scene: &Scene) {
        if scene.width <= 0.0 || scene.height <= 0.0 {
            return;
        }
        let s = self.w / scene.width;
        let r = rect(self.x, self.y, self.w, scene.height * s);
        let line = self.p.th.line;
        self.p.round(r, 6.0, Some(Color::WHITE), Some(line));
        self.p.clip(r);
        // The page background is the paper just drawn.
        let items: &[Item] = &scene.items;
        self.p.document(items, s, r.x, r.y);
        self.p.unclip();
        self.y += r.height + 8.0;
    }

    fn warning(&mut self, text: &str) {
        let th = self.p.th;
        let lines =
            crate::paint::wrap_width(text, self.w - 16.0, &|t| self.p.text_width(t, 11.5, false));
        let height = 16.0 * lines.len() as f64 + 10.0;
        let b = rect(self.x, self.y, self.w, height);
        self.p
            .round(b, 7.0, Some(with_alpha(th.warn, 0.12)), Some(th.warn));
        for (i, l) in lines.iter().enumerate() {
            let at = self.y + 13.0 + 16.0 * i as f64;
            self.p
                .text(self.x + 8.0, at, l, 11.5, false, th.text, HAlign::Left);
        }
        self.y += height + 6.0;
    }

    /// The correlation coefficients as coloured cells.
    pub(crate) fn matrix(&mut self, m: &Matrix) {
        let k = m.names.len();
        if k == 0 {
            return;
        }
        let th = self.p.th;
        let label = m
            .names
            .iter()
            .map(|n| self.p.text_width(n, 11.0, false))
            .fold(0.0, f64::max)
            .min(self.w * 0.3)
            + 6.0;
        let cell = ((self.w - label) / k as f64).min(46.0);
        let high = cell.min(30.0);
        self.text(&format!("{} as colours", m.symbol), 12.0, true, true);
        self.y += 2.0;
        // Column names, or their numbers when the cells are too narrow for them.
        for (j, name) in m.names.iter().enumerate() {
            let at = self.x + label + cell * j as f64;
            let fits = self.p.text_width(name, 11.0, false) <= cell - 4.0;
            let text = if fits {
                name.clone()
            } else {
                (j + 1).to_string()
            };
            self.p.text(
                at + cell / 2.0,
                self.y + 7.0,
                &text,
                11.0,
                false,
                th.muted,
                HAlign::Center,
            );
        }
        self.y += 17.0;
        let narrow = m
            .names
            .iter()
            .any(|n| self.p.text_width(n, 11.0, false) > cell - 4.0);
        for (i, name) in m.names.iter().enumerate() {
            let name = if narrow {
                format!("{} {name}", i + 1)
            } else {
                name.clone()
            };
            let run = self
                .p
                .fit_run(sans(&name, 11.0, false, th.muted), label - 4.0);
            self.p
                .runs(self.x, self.y + high / 2.0, vec![run], HAlign::Left);
            for (j, &r) in m.r[i].iter().enumerate().take(k) {
                let b = rect(
                    self.x + label + cell * j as f64,
                    self.y,
                    cell - 1.0,
                    high - 1.0,
                );
                self.p.fill(b, r.map_or(th.inset, heat));
                if cell >= 26.0 {
                    let text = r.map_or("?".into(), |r| format!("{r:.2}"));
                    let ink = match r {
                        Some(r) if r.abs() > 0.55 => Color::WHITE,
                        Some(_) => Color::BLACK,
                        None => th.muted,
                    };
                    self.p.text(
                        b.x + b.width / 2.0,
                        b.y + b.height / 2.0,
                        &text,
                        10.5,
                        false,
                        ink,
                        HAlign::Center,
                    );
                }
            }
            self.y += high;
        }
        self.y += 4.0;
        self.text(
            "Red positive, blue negative, pairwise complete rows. A picture of this panel: a colour map cannot be written into a new graph yet.",
            11.0,
            false,
            true,
        );
        self.y += 4.0;
    }
}

impl Viewer {
    /// A labelled field that is typed into. `edit_at` is set to the one being typed in.
    pub(crate) fn draw_field(
        &self,
        d: &mut Draw<'_, '_>,
        field: Field,
        label: &str,
        value: &str,
        tip: &str,
        edit_at: &mut Option<exodus_scene::Rect>,
    ) {
        let th = d.p.th;
        let at = (d.p.text_width(label, 12.0, false) + 12.0).max(62.0);
        let b = rect(d.x + at, d.y, d.w - at, 23.0);
        d.p.text(d.x, d.y + 11.5, label, 12.0, false, th.muted, HAlign::Left);
        d.control(Cmd::Field(field), b, value, false, None, tip);
        if self.analysis.editing == field {
            *edit_at = Some(b);
        }
        d.y += 27.0;
    }

    pub(crate) fn draw_quality(
        &self,
        d: &mut Draw<'_, '_>,
        out: &Out,
        edit_at: &mut Option<exodus_scene::Rect>,
    ) {
        let s = self.analysis.options.quality;
        let chosen = out.quality.as_ref().map(|q| q.grouping);
        let chosen = chosen.or(s.grouping).or(out.default_grouping);
        d.text("Subgroups", 12.0, true, true);
        d.y += 3.0;
        let mut chips = vec![(
            Cmd::Grouping(Grouping::Size),
            "By size".to_string(),
            chosen == Some(Grouping::Size),
            None,
            "Every so many rows in order are one subgroup; 1 charts single values".to_string(),
        )];
        if out.names.len() > 1 {
            for (i, name) in out.names.iter().enumerate() {
                if !out.group_columns.contains(&i) && chosen != Some(Grouping::Column(i)) {
                    continue;
                }
                chips.push((
                    Cmd::Grouping(Grouping::Column(i)),
                    format!("Named by {name}"),
                    chosen == Some(Grouping::Column(i)),
                    None,
                    format!("Rows with the same value in {name} are one subgroup"),
                ));
            }
        }
        chips.push((
            Cmd::Grouping(Grouping::Rows),
            "Each row".to_string(),
            chosen == Some(Grouping::Rows),
            (out.number_columns.len() < 2).then_some("Needs two or more columns of numbers"),
            "Each row is one subgroup, the selected columns are its values".to_string(),
        ));
        d.chips(&chips);
        if chosen == Some(Grouping::Size) {
            self.draw_field(
                d,
                Field::Size,
                "Size",
                &s.size.to_string(),
                "Values per subgroup, 1 to 100; click to type",
                edit_at,
            );
        }
        d.text("Specification limits", 12.0, true, true);
        d.y += 3.0;
        for (field, label, v, tip) in [
            (
                Field::Lsl,
                "Lower",
                s.lsl,
                "The lower specification limit (LSL); click to type, empty for none",
            ),
            (
                Field::Usl,
                "Upper",
                s.usl,
                "The upper specification limit (USL); click to type, empty for none",
            ),
        ] {
            let shown = v.map_or("none".to_string(), numfmt::value);
            self.draw_field(d, field, label, &shown, tip, edit_at);
        }
        if let Some(why) = self.analysis.refused {
            d.text(why, 11.0, false, false);
        }
        d.y += 2.0;
        d.chips(&[
            (
                Cmd::Rules(false),
                "Nelson's 8 rules".to_string(),
                !s.limits_only,
                None,
                "Also mark runs, trends and zone patterns (Nelson 1984). More rules give more false alarms".to_string(),
            ),
            (
                Cmd::Rules(true),
                "Limits only".to_string(),
                s.limits_only,
                None,
                "Mark only points outside the 3 sigma limits".to_string(),
            ),
        ]);
        d.rule();
        let (Some(q), Some(Ok(report))) = (&out.quality, &out.report) else {
            if let Some(Err(why)) = &out.report {
                d.warning(why);
            }
            return;
        };
        d.text(&report.sentence, 13.0, true, false);
        d.text(&q.why, 11.0, false, true);
        d.y += 6.0;
        for w in &q.warnings {
            d.warning(w);
        }
        for c in &report.checks {
            if c != &q.why && !q.warnings.contains(c) {
                d.text(c, 11.5, false, true);
            }
        }
        d.y += 4.0;
        d.chips(&[
            (
                Cmd::Add,
                "Add to project with graphs".to_string(),
                false,
                None,
                "Write the chart data and the charts; one undo step".to_string(),
            ),
            (
                Cmd::Copy,
                "Copy".to_string(),
                false,
                None,
                "Copy the sentence and the tables as text".to_string(),
            ),
        ]);
        if out.pictures.is_empty() {
            d.text(
                "Too many points for a preview here; Add draws them all.",
                11.0,
                false,
                true,
            );
        }
        let mut pictures = out.pictures.iter();
        for scene in pictures.by_ref().take(2) {
            d.graph(scene);
        }
        if !q.broken.is_empty() {
            d.text("Broken rules", 12.0, true, true);
            d.y += 2.0;
            for b in q.broken.iter().take(MAX_BROKEN) {
                d.text(b, 11.5, false, false);
            }
            if q.broken.len() > MAX_BROKEN {
                d.text(
                    &format!(
                        "and {} more (Add to project writes all)",
                        q.broken.len() - MAX_BROKEN
                    ),
                    11.0,
                    false,
                    true,
                );
            }
            d.y += 6.0;
        }
        if let Some(t) = report.tables.iter().find(|t| t.name == "Capability") {
            d.table(t);
            d.text(
                "Intervals: chi-square for Cp and Pp, Bissell for Cpk and Ppk.",
                11.0,
                false,
                true,
            );
            d.y += 4.0;
        }
        for scene in pictures {
            d.graph(scene);
        }
        for (k, v) in &report.facts {
            d.pair(k, &v.shown());
        }
    }

    /// The pairs to tick and the graph of the groups with their brackets.
    pub(crate) fn draw_brackets(&self, d: &mut Draw<'_, '_>, out: &Out, c: &Compared) {
        let o = self.analysis.options;
        d.rule();
        d.text("Graph of the groups", 12.0, true, true);
        d.y += 3.0;
        d.text(
            "Tick the pairs that get a bracket. Choose them before you look at the p values.",
            11.0,
            false,
            true,
        );
        d.y += 3.0;
        let chips: Vec<_> = c
            .pairs
            .iter()
            .take(MAX_TICKS)
            .enumerate()
            .map(|(i, &(a, b, p))| {
                (
                    Cmd::Tick(i),
                    format!("{} - {}", c.names[a], c.names[b]),
                    o.ticked >> i & 1 == 1,
                    None,
                    format!("p = {} ({})", p_text(p), c.method),
                )
            })
            .collect();
        d.chips(&chips);
        d.chips(&[
            (
                Cmd::Stars(true),
                "Stars".to_string(),
                o.stars,
                None,
                "* p < 0.05, ** p < 0.01, *** p < 0.001, **** p < 0.0001, ns otherwise".to_string(),
            ),
            (
                Cmd::Stars(false),
                "p values".to_string(),
                !o.stars,
                None,
                "Write each p value over its bracket".to_string(),
            ),
        ]);
        d.text(&format!("p values: {}.", c.method), 11.0, false, true);
        d.y += 4.0;
        if let Some(scene) = out.pictures.first() {
            d.graph(scene);
        }
        let target = self.bracket_target(c);
        let (on, off, tip) = match &target {
            Ok(t) => (
                format!("Put on {}", t.graph),
                None,
                format!("Draw the ticked brackets on {}; one undo step", t.graph),
            ),
            Err(why) => (
                "Put on a graph".to_string(),
                Some(why.as_str()),
                why.clone(),
            ),
        };
        d.chips(&[
            (
                Cmd::GroupGraph,
                "Add this graph".to_string(),
                false,
                None,
                "Write the points and draw them with the brackets; one undo step".to_string(),
            ),
            (Cmd::BracketsOn, on, false, off, tip),
        ]);
    }

    /// The density curve's controls and the picture of histogram and curve.
    pub(crate) fn draw_density(
        &self,
        d: &mut Draw<'_, '_>,
        out: &Out,
        edit_at: &mut Option<exodus_scene::Rect>,
    ) {
        let o = self.analysis.options;
        let off = (!o.density).then_some("Turn the density curve on first");
        d.chips(&[(
            Cmd::Density,
            "Density curve".to_string(),
            o.density,
            None,
            "Draw a Gaussian kernel density over the histogram".to_string(),
        )]);
        if o.density {
            d.chips(&[
                (
                    Cmd::Bandwidth(false),
                    "Scott".to_string(),
                    o.bandwidth == Bandwidth::Scott,
                    off,
                    "Bandwidth SD x n^(-1/5) (Scott)".to_string(),
                ),
                (
                    Cmd::Bandwidth(true),
                    "Silverman".to_string(),
                    o.bandwidth == Bandwidth::Silverman,
                    off,
                    "Bandwidth SD x (3n/4)^(-1/5) (Silverman, as SciPy)".to_string(),
                ),
            ]);
            let shown = out
                .histogram
                .as_ref()
                .and_then(|r| r.facts.iter().find(|f| f.0 == "Bandwidth"))
                .map_or("type one".to_string(), |f| f.1.shown());
            self.draw_field(
                d,
                Field::Bandwidth,
                "Bandwidth",
                &shown,
                "The bandwidth of the curve, in the unit of the data; click to type your own",
                edit_at,
            );
            if let Some(why) = self.analysis.refused {
                d.text(why, 11.0, false, false);
            }
            d.text(
                "A wider bandwidth smooths more; these rules suit one hump and can blur two.",
                11.0,
                false,
                true,
            );
            d.y += 4.0;
        }
        if let Some(why) = &out.histogram_refused {
            d.text(why, 11.5, false, false);
        }
        if let Some(scene) = &out.histogram_picture {
            d.graph(scene);
        }
    }
}
