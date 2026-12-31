//! The axis format section of the inspector, below the range fields: how the tick labels are
//! written, their sizes, the tick marks, the opposite axis, grid lines, reversing, rescaling
//! and axis breaks. Every click is one command (`Viewer::run_axis`), so it applies live, undoes
//! in one step and reaches the file through the writer (`save.rs`). What the writer cannot
//! store is disabled, with its reason as the tooltip (`exodus_opj::AxisSupport`).

use crate::edit::AxisId;
use crate::figure::AxisKind;
use crate::layout::{INSPECTOR_PAD, Slot};
use crate::paint::{Painter, inset, with_alpha};
use crate::platform::Modifiers;
use crate::textedit::{Outcome as KeyOutcome, TextEdit};
use crate::view::Viewer;
use exodus_model::{Axis, AxisBreak, Font, GridLine, Notation, Rgba, TickDir, Window};
use exodus_opj::{AxisSupport, GraphAxis};
use exodus_scene::{Color, HAlign, Point, Rect};

const ROW_H: f64 = 28.0;
const BOX_H: f64 = 22.0;
const LABEL_W: f64 = 72.0;
/// Grid line colours the file can hold (Origin's palette indices 18, 19, 23, 0, 1, 3).
const GRID_COLORS: [u8; 6] = [18, 19, 23, 0, 1, 3];
/// Grid line styles offered: solid, dash, dot, dash dot (Origin's codes 0 to 3).
const GRID_STYLES: [(u8, &str); 4] = [(0, "Solid"), (1, "Dash"), (2, "Dot"), (3, "Dash dot")];
const DEFAULT_LABEL: f64 = 10.0;
const DEFAULT_TITLE: f64 = 12.0;
const DEFAULT_TICK: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ctl {
    Notation(Notation),
    DecMinus,
    DecPlus,
    FactorMinus,
    FactorPlus,
    LabelMinus,
    LabelPlus,
    AngleMinus,
    AnglePlus,
    WidthMinus,
    WidthPlus,
    /// A palette swatch for the line, the tick labels or the title.
    Paint(Part, u8),
    TitleMinus,
    TitlePlus,
    /// The font of the axis title and of the tick labels; `None` is the default font.
    TitleFont(Option<Font>),
    LabelFont(Option<Font>),
    Major(TickDir),
    Minor(TickDir),
    LengthMinus,
    LengthPlus,
    Opposite(bool),
    GridShown {
        major: bool,
    },
    GridStyle {
        major: bool,
    },
    GridColor {
        major: bool,
    },
    Reverse,
    Rescale,
    AddBreak,
    RemoveBreak(usize),
    BreakFrom,
    BreakTo,
    BreakApply,
    /// A reference line at a typed value (`refline.rs`).
    AddLine,
    LineValue,
    LineApply,
}

/// What a colour swatch of an axis colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Line,
    Labels,
    Title,
}

/// Origin's palette colours offered for an axis, as for texts and drawn objects.
const PAINTS: u8 = 12;
/// Widths offered by the stepper, in points.
const WIDTHS: [f64; 8] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0];

/// An angle in degrees as one from -180 up to 180.
fn signed_angle(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

impl Ctl {
    pub fn named(s: &str) -> Option<Ctl> {
        let dir = |t: &str| match t {
            "in" => Some(TickDir::In),
            "out" => Some(TickDir::Out),
            "both" => Some(TickDir::Both),
            "none" => Some(TickDir::None),
            _ => None,
        };
        Some(match s {
            "dec" => Ctl::Notation(Notation::Decimal),
            "sci" => Ctl::Notation(Notation::Scientific),
            "eng" => Ctl::Notation(Notation::Engineering),
            "thou" => Ctl::Notation(Notation::DecimalThousands),
            "e" => Ctl::Notation(Notation::ScientificE),
            "dec-" => Ctl::DecMinus,
            "dec+" => Ctl::DecPlus,
            "factor-" => Ctl::FactorMinus,
            "factor+" => Ctl::FactorPlus,
            "label-" => Ctl::LabelMinus,
            "label+" => Ctl::LabelPlus,
            "angle-" => Ctl::AngleMinus,
            "angle+" => Ctl::AnglePlus,
            "width-" => Ctl::WidthMinus,
            "width+" => Ctl::WidthPlus,
            "title-" => Ctl::TitleMinus,
            "title+" => Ctl::TitlePlus,
            "titlefont-default" => Ctl::TitleFont(None),
            "titlefont-arial" => Ctl::TitleFont(Some(Font::Arial)),
            "titlefont-times" => Ctl::TitleFont(Some(Font::TimesNewRoman)),
            "labelfont-default" => Ctl::LabelFont(None),
            "labelfont-arial" => Ctl::LabelFont(Some(Font::Arial)),
            "labelfont-times" => Ctl::LabelFont(Some(Font::TimesNewRoman)),
            "len-" => Ctl::LengthMinus,
            "len+" => Ctl::LengthPlus,
            "opp-on" => Ctl::Opposite(true),
            "opp-off" => Ctl::Opposite(false),
            "grid-major" => Ctl::GridShown { major: true },
            "grid-minor" => Ctl::GridShown { major: false },
            "gridstyle-major" => Ctl::GridStyle { major: true },
            "gridstyle-minor" => Ctl::GridStyle { major: false },
            "gridcolor-major" => Ctl::GridColor { major: true },
            "gridcolor-minor" => Ctl::GridColor { major: false },
            "reverse" => Ctl::Reverse,
            "rescale" => Ctl::Rescale,
            "addbreak" => Ctl::AddBreak,
            "breakfrom" => Ctl::BreakFrom,
            "breakto" => Ctl::BreakTo,
            "breakapply" => Ctl::BreakApply,
            "addline" => Ctl::AddLine,
            "linevalue" => Ctl::LineValue,
            "lineapply" => Ctl::LineApply,
            _ => {
                if let Some(i) = s.strip_prefix("rmbreak") {
                    return Some(Ctl::RemoveBreak(i.parse().ok()?));
                }
                for (name, part) in [
                    ("line:", Part::Line),
                    ("numbers:", Part::Labels),
                    ("titlecolor:", Part::Title),
                ] {
                    if let Some(k) = s.strip_prefix(name) {
                        return Some(Ctl::Paint(part, k.parse().ok()?));
                    }
                }
                let (side, d) = s.split_once('-')?;
                return match side {
                    "major" => Some(Ctl::Major(dir(d)?)),
                    "minor" => Some(Ctl::Minor(dir(d)?)),
                    _ => None,
                };
            }
        })
    }
}

/// The two fields of a break being added.
#[derive(Clone, Debug)]
pub struct AddBreakForm {
    pub id: AxisId,
    pub from: TextEdit,
    pub to: TextEdit,
    /// 0: From has the keyboard, 1: To.
    pub focus: u8,
}

#[derive(Debug, Default)]
pub struct FmtUi {
    pub add: Option<AddBreakForm>,
    /// The value of a reference line being typed.
    pub line: Option<(AxisId, TextEdit)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cell,
    Button,
    Value,
    Swatch(Rgba),
    /// One colour of a row of swatches.
    Paint(Rgba),
    Remove,
    Field,
}

struct Ctrl {
    ctl: Ctl,
    rect: Rect,
    text: String,
    on: bool,
    kind: Kind,
}

struct Layout {
    labels: Vec<(f64, String)>,
    ctrls: Vec<Ctrl>,
    /// Text lines of the breaks (their row's y centre).
    break_texts: Vec<(f64, String)>,
    note_y: f64,
    bottom: f64,
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn col(c: Rgba) -> Color {
    Color {
        r: c.0,
        g: c.1,
        b: c.2,
        a: c.3,
    }
}

fn pt(v: f64) -> String {
    let t = format!("{v:.1}");
    t.strip_suffix(".0").unwrap_or(&t).to_string()
}

fn factor_text(f: Option<f64>) -> String {
    match f {
        None => "1".into(),
        Some(v) => {
            let e = v.log10();
            if (e - e.round()).abs() < 1e-9 && e.abs() >= 3.0 {
                format!("1e{}", e.round() as i32)
            } else {
                crate::table::number(v)
            }
        }
    }
}

fn graph_axis(kind: AxisKind) -> GraphAxis {
    match kind {
        AxisKind::X => GraphAxis::X,
        AxisKind::Y => GraphAxis::Y,
    }
}

fn dir_name(d: TickDir) -> &'static str {
    match d {
        TickDir::In => "In",
        TickDir::Out => "Out",
        TickDir::Both => "Both",
        TickDir::None => "None",
    }
}

fn font_name(f: Option<Font>) -> &'static str {
    match f {
        None => "the default font, drawn as Arial",
        Some(Font::Arial) => "Arial",
        Some(Font::TimesNewRoman) => "Times New Roman",
    }
}

fn notation_name(n: Notation) -> &'static str {
    match n {
        Notation::Decimal => "Dec",
        Notation::Scientific => "Sci",
        Notation::Engineering => "Eng",
        Notation::DecimalThousands => "1,000",
        Notation::ScientificE => "E",
        _ => "",
    }
}

const NOTATIONS: [Notation; 5] = [
    Notation::Decimal,
    Notation::Scientific,
    Notation::Engineering,
    Notation::DecimalThousands,
    Notation::ScientificE,
];
const FONTS: [(Option<Font>, &str); 3] = [
    (None, "Default"),
    (Some(Font::Arial), "Arial"),
    (Some(Font::TimesNewRoman), "Times"),
];
const DIRS: [TickDir; 4] = [TickDir::In, TickDir::Out, TickDir::Both, TickDir::None];

/// The next of `GRID_COLORS` after `c`, and the colour at an index.
fn grid_color(i: u8) -> Rgba {
    exodus_model::indexed_color(i).unwrap_or_default()
}

fn next_grid_color(c: Rgba) -> Rgba {
    let at = GRID_COLORS.iter().position(|&i| grid_color(i) == c);
    grid_color(GRID_COLORS[at.map_or(0, |k| (k + 1) % GRID_COLORS.len())])
}

fn next_grid_style(s: u8) -> u8 {
    let at = GRID_STYLES.iter().position(|(c, _)| *c == s);
    GRID_STYLES[at.map_or(0, |k| (k + 1) % GRID_STYLES.len())].0
}

fn style_name(s: u8) -> &'static str {
    GRID_STYLES
        .iter()
        .find(|(c, _)| *c == s)
        .map_or("Style", |(_, n)| n)
}

impl Viewer {
    /// What the document's file can store for axis `id` (`None`: no file to ask, everything is
    /// offered).
    pub fn fmt_support(&mut self, id: AxisId) -> Option<AxisSupport> {
        let graph = self.window_id(id.graph);
        self.save
            .axis_support(&self.project, graph, id.layer, graph_axis(id.kind))
    }

    fn fmt_layout(&self, ins: Rect, id: AxisId) -> Option<Layout> {
        let axis = self.axis_of(id)?;
        let panel = self.axis_panel_rects(ins, id);
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let x0 = x + LABEL_W;
        let cw = w - LABEL_W;
        let mut y = panel.bottom + 4.0;
        let mut lay = Layout {
            labels: Vec::new(),
            ctrls: Vec::new(),
            break_texts: Vec::new(),
            note_y: 0.0,
            bottom: 0.0,
        };
        let add = |lay: &mut Layout, ctl, r: Rect, text: &str, on, kind| {
            lay.ctrls.push(Ctrl {
                ctl,
                rect: r,
                text: text.to_string(),
                on,
                kind,
            });
        };
        // `n` equal cells across the control column.
        let seg = |lay: &mut Layout, y: f64, cells: Vec<(Ctl, String, bool)>| {
            let n = cells.len() as f64;
            let cwid = ((cw - 3.0 * (n - 1.0)) / n).floor();
            for (i, (ctl, text, on)) in cells.into_iter().enumerate() {
                let r = rect(x0 + i as f64 * (cwid + 3.0), y, cwid, BOX_H);
                add(lay, ctl, r, &text, on, Kind::Cell);
            }
        };
        let stepper = |lay: &mut Layout, y: f64, minus: Ctl, plus: Ctl, value: String| {
            add(
                lay,
                minus,
                rect(x0, y, 26.0, BOX_H),
                "-",
                false,
                Kind::Button,
            );
            add(
                lay,
                minus,
                rect(x0 + 29.0, y, cw - 58.0, BOX_H),
                &value,
                false,
                Kind::Value,
            );
            add(
                lay,
                plus,
                rect(x0 + cw - 26.0, y, 26.0, BOX_H),
                "+",
                false,
                Kind::Button,
            );
        };
        let row = |lay: &mut Layout, y: &mut f64, label: &str| -> f64 {
            lay.labels.push((*y + BOX_H / 2.0, label.to_string()));
            let top = *y;
            *y += ROW_H;
            top
        };

        let t = row(&mut lay, &mut y, "Labels");
        seg(
            &mut lay,
            t,
            NOTATIONS
                .iter()
                .map(|n| {
                    (
                        Ctl::Notation(*n),
                        notation_name(*n).to_string(),
                        axis.format.notation == *n,
                    )
                })
                .collect(),
        );
        let t = row(&mut lay, &mut y, "Decimals");
        stepper(
            &mut lay,
            t,
            Ctl::DecMinus,
            Ctl::DecPlus,
            axis.format
                .decimals
                .map_or("Auto".to_string(), |d| d.to_string()),
        );
        let t = row(&mut lay, &mut y, "Divide by");
        stepper(
            &mut lay,
            t,
            Ctl::FactorMinus,
            Ctl::FactorPlus,
            factor_text(axis.factor),
        );
        let t = row(&mut lay, &mut y, "Label size");
        stepper(
            &mut lay,
            t,
            Ctl::LabelMinus,
            Ctl::LabelPlus,
            if axis.label_size > 0.0 {
                pt(axis.label_size)
            } else {
                format!("{} (auto)", pt(DEFAULT_LABEL))
            },
        );
        let t = row(&mut lay, &mut y, "Label font");
        seg(
            &mut lay,
            t,
            FONTS
                .iter()
                .map(|(f, n)| (Ctl::LabelFont(*f), n.to_string(), axis.label_font == *f))
                .collect(),
        );
        let t = row(&mut lay, &mut y, "Label angle");
        stepper(
            &mut lay,
            t,
            Ctl::AngleMinus,
            Ctl::AnglePlus,
            format!("{}\u{b0}", signed_angle(axis.label_rotation)),
        );
        let t = row(&mut lay, &mut y, "Line width");
        stepper(
            &mut lay,
            t,
            Ctl::WidthMinus,
            Ctl::WidthPlus,
            if axis.line_width > 0.0 {
                pt((axis.line_width * 100.0).round() / 100.0)
            } else {
                "1 pt (auto)".to_string()
            },
        );
        for (part, name, now) in [
            (Part::Line, "Line colour", axis.color),
            (Part::Labels, "Numbers", axis.label_color),
            (Part::Title, "Title colour", axis.title_color),
        ] {
            let t = row(&mut lay, &mut y, name);
            let step = ((cw + 2.0) / f64::from(PAINTS)).floor();
            for k in 0..PAINTS {
                let c = exodus_model::indexed_color(k).unwrap_or_default();
                add(
                    &mut lay,
                    Ctl::Paint(part, k),
                    rect(x0 + f64::from(k) * step, t + 2.0, step - 2.0, BOX_H - 4.0),
                    "",
                    c == now,
                    Kind::Paint(c),
                );
            }
        }
        let t = row(&mut lay, &mut y, "Title size");
        stepper(
            &mut lay,
            t,
            Ctl::TitleMinus,
            Ctl::TitlePlus,
            if axis.title_size > 0.0 {
                pt(axis.title_size)
            } else {
                format!("{} (auto)", pt(DEFAULT_TITLE))
            },
        );
        let t = row(&mut lay, &mut y, "Title font");
        seg(
            &mut lay,
            t,
            FONTS
                .iter()
                .map(|(f, n)| (Ctl::TitleFont(*f), n.to_string(), axis.title_font == *f))
                .collect(),
        );
        let t = row(&mut lay, &mut y, "Major ticks");
        seg(
            &mut lay,
            t,
            DIRS.iter()
                .map(|d| {
                    (
                        Ctl::Major(*d),
                        dir_name(*d).to_string(),
                        axis.line.major == *d,
                    )
                })
                .collect(),
        );
        let t = row(&mut lay, &mut y, "Minor ticks");
        seg(
            &mut lay,
            t,
            DIRS.iter()
                .map(|d| {
                    (
                        Ctl::Minor(*d),
                        dir_name(*d).to_string(),
                        axis.line.minor == *d,
                    )
                })
                .collect(),
        );
        let t = row(&mut lay, &mut y, "Tick length");
        stepper(
            &mut lay,
            t,
            Ctl::LengthMinus,
            Ctl::LengthPlus,
            pt(if axis.tick_length > 0.0 {
                axis.tick_length
            } else {
                DEFAULT_TICK
            }),
        );
        let t = row(&mut lay, &mut y, "Opposite");
        seg(
            &mut lay,
            t,
            vec![
                (Ctl::Opposite(false), "Hidden".into(), !axis.opposite.shown),
                (Ctl::Opposite(true), "Shown".into(), axis.opposite.shown),
            ],
        );
        for (major, name, g) in [
            (true, "Major grid", axis.grid_major),
            (false, "Minor grid", axis.grid_minor),
        ] {
            let t = row(&mut lay, &mut y, name);
            let third = ((cw - 6.0) / 3.0).floor();
            add(
                &mut lay,
                Ctl::GridShown { major },
                rect(x0, t, third - 14.0, BOX_H),
                if g.shown { "On" } else { "Off" },
                g.shown,
                Kind::Cell,
            );
            add(
                &mut lay,
                Ctl::GridStyle { major },
                rect(x0 + third - 11.0, t, third + 14.0, BOX_H),
                style_name(g.style),
                false,
                Kind::Button,
            );
            add(
                &mut lay,
                Ctl::GridColor { major },
                rect(x0 + 2.0 * third + 6.0, t, cw - 2.0 * third - 6.0, BOX_H),
                "",
                false,
                Kind::Swatch(g.color),
            );
        }
        let t = y;
        y += ROW_H;
        let third = ((cw + LABEL_W - 6.0) / 3.0).floor();
        for (i, (ctl, text)) in [
            (Ctl::Reverse, "Reverse"),
            (Ctl::Rescale, "Rescale to data"),
            (Ctl::AddBreak, "Add break"),
        ]
        .into_iter()
        .enumerate()
        {
            let wd = if i == 1 { third + 14.0 } else { third - 7.0 };
            let bx = match i {
                0 => x,
                1 => x + third - 3.0,
                _ => x + w - wd,
            };
            let on = ctl == Ctl::AddBreak && self.fmt.add.is_some();
            add(
                &mut lay,
                ctl,
                rect(bx, t, wd, BOX_H),
                text,
                on,
                Kind::Button,
            );
        }
        if self.fmt.add.as_ref().is_some_and(|f| f.id == id) {
            let t = row(&mut lay, &mut y, "New break");
            let fw = ((cw - 6.0 - 48.0) / 2.0).floor();
            add(
                &mut lay,
                Ctl::BreakFrom,
                rect(x0, t, fw, BOX_H),
                "",
                false,
                Kind::Field,
            );
            add(
                &mut lay,
                Ctl::BreakTo,
                rect(x0 + fw + 3.0, t, fw, BOX_H),
                "",
                false,
                Kind::Field,
            );
            add(
                &mut lay,
                Ctl::BreakApply,
                rect(x0 + cw - 42.0, t, 42.0, BOX_H),
                "Add",
                false,
                Kind::Button,
            );
        }
        for (i, b) in axis.breaks.iter().enumerate() {
            lay.break_texts.push((
                y + BOX_H / 2.0,
                format!(
                    "Break {}: {} to {}",
                    i + 1,
                    crate::table::number(b.from),
                    crate::table::number(b.to)
                ),
            ));
            add(
                &mut lay,
                Ctl::RemoveBreak(i),
                rect(x + w - BOX_H, y, BOX_H, BOX_H),
                "x",
                false,
                Kind::Remove,
            );
            y += ROW_H - 4.0;
        }
        let t = row(&mut lay, &mut y, "Line at");
        match self.fmt.line.as_ref().filter(|f| f.0 == id) {
            Some(_) => {
                add(
                    &mut lay,
                    Ctl::LineValue,
                    rect(x0, t, cw - 48.0, BOX_H),
                    "",
                    false,
                    Kind::Field,
                );
                add(
                    &mut lay,
                    Ctl::LineApply,
                    rect(x0 + cw - 42.0, t, 42.0, BOX_H),
                    "Add",
                    false,
                    Kind::Button,
                );
            }
            None => add(
                &mut lay,
                Ctl::AddLine,
                rect(x0, t, cw, BOX_H),
                "Add line at value",
                false,
                Kind::Button,
            ),
        }
        lay.note_y = y;
        lay.bottom = y;
        Some(lay)
    }

    /// Why the file cannot take `ctl` on the axis, from what the writer proved; `None` when it
    /// can (or there is no file).
    fn fmt_reason(&self, ctl: Ctl, axis: &Axis, sup: Option<&AxisSupport>) -> Option<String> {
        if ctl == Ctl::Reverse && !axis.breaks.is_empty() {
            return Some(
                "An axis with a break cannot be reversed: the break follows the range.".into(),
            );
        }
        if matches!(ctl, Ctl::AddBreak | Ctl::BreakApply) && axis.from > axis.to {
            return Some(
                "A break cannot be added to a reversed axis: reverse it back first.".into(),
            );
        }
        let s = sup?;
        match ctl {
            Ctl::Notation(_) => s.notation.clone(),
            Ctl::DecMinus | Ctl::DecPlus => s.decimals.clone(),
            Ctl::FactorMinus | Ctl::FactorPlus => s.factor.clone(),
            Ctl::LabelMinus | Ctl::LabelPlus => s.label_size.clone(),
            // The same record as the size.
            Ctl::AngleMinus | Ctl::AnglePlus => s.label_size.clone(),
            Ctl::WidthMinus | Ctl::WidthPlus => s.line_width.clone(),
            Ctl::Paint(Part::Line, _) => s.line_color.clone(),
            Ctl::Paint(Part::Labels, _) => s.label_color.clone(),
            Ctl::Paint(Part::Title, _) => s.title_color.clone(),
            Ctl::TitleMinus | Ctl::TitlePlus => s.title_size.clone(),
            Ctl::TitleFont(_) => s.title_font.clone(),
            Ctl::LabelFont(_) => s.label_font.clone(),
            Ctl::Major(_) | Ctl::Minor(_) => s.ticks.clone(),
            Ctl::LengthMinus | Ctl::LengthPlus => s.tick_length.clone(),
            Ctl::Opposite(_) => s.opposite.clone(),
            Ctl::GridShown { major: true }
            | Ctl::GridStyle { major: true }
            | Ctl::GridColor { major: true } => s.grid_major.clone(),
            Ctl::GridShown { major: false }
            | Ctl::GridStyle { major: false }
            | Ctl::GridColor { major: false } => s.grid_minor.clone(),
            Ctl::AddBreak | Ctl::BreakFrom | Ctl::BreakTo | Ctl::BreakApply => s.break_add.clone(),
            Ctl::RemoveBreak(_) => s.break_remove.clone(),
            Ctl::Reverse | Ctl::Rescale | Ctl::AddLine | Ctl::LineValue | Ctl::LineApply => None,
        }
    }

    /// The text of what `ctl` does.
    fn fmt_help(ctl: Ctl) -> String {
        match ctl {
            Ctl::Notation(n) => match n {
                Notation::Decimal => "Tick labels as plain decimals: 0.001, 1000.",
                Notation::Scientific => "Tick labels in scientific notation: 5.0\u{d7}10\u{207b}\u{b3}.",
                Notation::Engineering => "Tick labels with SI prefixes: 20k, 1.5m.",
                Notation::DecimalThousands => "Decimals with a thousands separator: 250,000.",
                _ => "A mantissa and a power of ten after E: 1.14E+9.",
            }
            .into(),
            Ctl::DecMinus => "One decimal place fewer; the lowest step is Auto.".into(),
            Ctl::DecPlus => "One decimal place more.".into(),
            Ctl::FactorMinus => "Divide the tick labels by a ten times smaller factor.".into(),
            Ctl::FactorPlus => "Divide the tick labels by a ten times larger factor (1e-9 labels seconds as ns by dividing by 1e-9; the file needs the axis's factor text).".into(),
            Ctl::LabelMinus => "Tick label font 1 pt smaller.".into(),
            Ctl::LabelPlus => "Tick label font 1 pt larger.".into(),
            Ctl::AngleMinus => "Turn the tick labels 15 degrees clockwise.".into(),
            Ctl::AnglePlus => "Turn the tick labels 15 degrees counter-clockwise.".into(),
            Ctl::WidthMinus => "Thinner axis line and ticks.".into(),
            Ctl::WidthPlus => "Thicker axis line and ticks.".into(),
            Ctl::Paint(Part::Line, _) => "Colour of the axis line and its ticks.".into(),
            Ctl::Paint(Part::Labels, _) => "Colour of the numbers along the axis.".into(),
            Ctl::Paint(Part::Title, _) => "Colour of the axis title.".into(),
            Ctl::TitleMinus => "Axis title font 1 pt smaller.".into(),
            Ctl::TitlePlus => "Axis title font 1 pt larger.".into(),
            Ctl::TitleFont(f) => format!("Axis title in {}.", font_name(f)),
            Ctl::LabelFont(f) => format!("Tick labels in {}.", font_name(f)),
            Ctl::Major(d) => format!("Major tick marks: {}.", dir_name(d).to_lowercase()),
            Ctl::Minor(d) => format!("Minor tick marks: {}.", dir_name(d).to_lowercase()),
            Ctl::LengthMinus => "Shorter tick marks (Origin's unit; 8 is the default).".into(),
            Ctl::LengthPlus => "Longer tick marks (Origin's unit; 8 is the default).".into(),
            Ctl::Opposite(true) => "Show the line and ticks on the opposite side of the frame.".into(),
            Ctl::Opposite(false) => "Hide the line and ticks on the opposite side of the frame.".into(),
            Ctl::GridShown { major } => format!(
                "Show or hide grid lines at the {} ticks.",
                if major { "major" } else { "minor" }
            ),
            Ctl::GridStyle { .. } => "Grid line style: click for the next.".into(),
            Ctl::GridColor { .. } => "Grid line colour: click for the next of the file's palette.".into(),
            Ctl::Reverse => "Swap From and To: the axis runs the other way.".into(),
            Ctl::Rescale => "Set From and To to the data of this layer's plots, rounded outward.".into(),
            Ctl::AddBreak => "Cut a range out of the axis: type From and To.".into(),
            Ctl::BreakFrom | Ctl::BreakTo => "Value at the edge of the break: type, Return adds.".into(),
            Ctl::BreakApply => "Add the break.".into(),
            Ctl::RemoveBreak(_) => "Remove this break.".into(),
            Ctl::AddLine => "Draw a line across the graph at a value of this axis. For the mean or median of a plot, select the plot.".into(),
            Ctl::LineValue => "The value on this axis: type, Return draws the line.".into(),
            Ctl::LineApply => "Draw the line.".into(),
        }
    }

    /// The tooltip of the axis format controls under `p`: the reason one is disabled, else what
    /// it does.
    pub fn fmt_tooltip(&mut self, ins: Rect, p: Point) -> Option<String> {
        let id = self.selected_axis()?;
        let lay = self.fmt_layout(ins, id)?;
        let c = lay
            .ctrls
            .iter()
            .find(|c| crate::layout::contains(c.rect, p))?;
        let ctl = c.ctl;
        let axis = self.axis_of(id)?.clone();
        let sup = self.fmt_support(id);
        Some(
            self.fmt_reason(ctl, &axis, sup.as_ref())
                .unwrap_or_else(|| Viewer::fmt_help(ctl)),
        )
    }

    /// The box of control `ctl` of the selected axis (scripts).
    pub fn fmt_box(&self, ins: Rect, ctl: Ctl) -> Option<Rect> {
        let id = self.selected_axis()?;
        self.fmt_layout(ins, id)?
            .ctrls
            .iter()
            .find(|c| c.ctl == ctl && c.kind != Kind::Value)
            .map(|c| c.rect)
    }

    /// Draws the section from the end of the range fields; returns the y below it.
    pub fn draw_axis_format(&mut self, p: &mut Painter<'_>, ins: Rect, id: AxisId) -> f64 {
        let Some(lay) = self.fmt_layout(ins, id) else {
            return ins.y;
        };
        let Some(axis) = self.axis_of(id).cloned() else {
            return lay.bottom;
        };
        let sup = self.fmt_support(id);
        let th = p.th;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        for (y, l) in &lay.labels {
            p.text(x, *y, l, 11.0, false, th.muted, HAlign::Left);
        }
        let form = self.fmt.add.clone().filter(|f| f.id == id);
        for c in &lay.ctrls {
            let b = c.rect;
            let off = self.fmt_reason(c.ctl, &axis, sup.as_ref()).is_some();
            let cy = b.y + b.height / 2.0;
            match c.kind {
                Kind::Field => {
                    if c.ctl == Ctl::LineValue {
                        if let Some((_, e)) = &self.fmt.line {
                            self.edit_box(p, b, e, false);
                        }
                    } else if let Some(f) = &form {
                        let (e, mine) = if c.ctl == Ctl::BreakFrom {
                            (&f.from, f.focus == 0)
                        } else {
                            (&f.to, f.focus == 1)
                        };
                        if mine {
                            self.edit_box(p, b, e, false);
                        } else {
                            p.round(b, 5.0, Some(th.field), Some(th.line));
                            p.text(b.x + 7.0, cy, &e.text, 12.0, false, th.text, HAlign::Left);
                        }
                    }
                    continue;
                }
                Kind::Paint(rgba) => {
                    let ring = if c.on { th.accent } else { th.line };
                    p.round(b, 3.0, Some(col(rgba)), Some(ring));
                    if c.on {
                        p.round(inset(b, -2.0), 4.0, None, Some(th.accent));
                    }
                }
                Kind::Swatch(rgba) => {
                    p.round(b, 5.0, Some(th.field), Some(th.line));
                    p.round(inset(b, 4.0), 3.0, Some(col(rgba)), Some(th.line));
                }
                Kind::Remove => {
                    p.round(b, 5.0, Some(th.field), Some(th.line));
                    p.text(
                        b.x + b.width / 2.0,
                        cy,
                        "x",
                        12.0,
                        false,
                        th.text,
                        HAlign::Center,
                    );
                }
                Kind::Value => {
                    p.round(b, 5.0, Some(th.field), Some(th.line));
                    p.text(
                        b.x + b.width / 2.0,
                        cy,
                        &c.text,
                        12.0,
                        false,
                        th.text,
                        HAlign::Center,
                    );
                }
                Kind::Button | Kind::Cell => {
                    let on = c.on;
                    p.round(
                        b,
                        5.0,
                        Some(if on { th.soft } else { th.field }),
                        Some(if on { th.accent } else { th.line }),
                    );
                    p.text(
                        b.x + b.width / 2.0,
                        cy,
                        &c.text,
                        if c.text == "-" || c.text == "+" {
                            14.0
                        } else {
                            12.0
                        },
                        on,
                        th.text,
                        HAlign::Center,
                    );
                }
            }
            if off {
                p.round(b, 5.0, Some(with_alpha(th.side, 0.55)), None);
            }
        }
        for (y, t) in &lay.break_texts {
            p.text(x, *y, t, 12.0, false, th.text, HAlign::Left);
        }
        let mut bottom = lay.bottom;
        if let Some(rf) = self
            .refusal
            .clone()
            .filter(|r| r.axis == id && r.slot == Slot::Format)
        {
            for (i, l) in self.note_lines(&rf.text, w).iter().enumerate() {
                p.text(
                    x,
                    lay.note_y + 8.0 + i as f64 * crate::layout::NOTE_LINE,
                    l,
                    11.0,
                    false,
                    th.warn,
                    HAlign::Left,
                );
                bottom = lay.note_y + 14.0 + (i + 1) as f64 * crate::layout::NOTE_LINE;
            }
        }
        bottom
    }

    /// A click at `p` in the inspector on an axis format control. `true` when it was one.
    pub fn fmt_press(&mut self, ins: Rect, p: Point) -> bool {
        let Some(id) = self.selected_axis() else {
            return false;
        };
        let Some(lay) = self.fmt_layout(ins, id) else {
            return false;
        };
        let Some(c) = lay
            .ctrls
            .iter()
            .find(|c| crate::layout::contains(c.rect, p))
        else {
            return false;
        };
        let ctl = c.ctl;
        if c.kind == Kind::Value {
            return true;
        }
        self.fmt_do(id, ctl)
    }

    /// A click on control `ctl` of axis `id`: the refusal of the writer shown under the
    /// controls, else the command. The context menu of an axis comes here too. `true` when the
    /// axis exists.
    pub fn fmt_do(&mut self, id: AxisId, ctl: Ctl) -> bool {
        let Some(axis) = self.axis_of(id).cloned() else {
            return false;
        };
        let sup = self.fmt_support(id);
        if let Some(why) = self.fmt_reason(ctl, &axis, sup.as_ref()) {
            self.refusal = Some(crate::interact::Refusal {
                axis: id,
                slot: Slot::Format,
                text: why,
            });
            return true;
        }
        self.fmt_apply(id, ctl);
        true
    }

    /// Applies control `ctl` to axis `id`.
    pub fn fmt_apply(&mut self, id: AxisId, ctl: Ctl) {
        let Some(axis) = self.axis_of(id).cloned() else {
            return;
        };
        let mut a = axis.clone();
        let what: &str = match ctl {
            Ctl::Notation(n) => {
                a.format.notation = n;
                "tick label format"
            }
            Ctl::DecMinus => {
                a.format.decimals = match a.format.decimals {
                    Some(0) | None => None,
                    Some(d) => Some(d - 1),
                };
                "decimal places"
            }
            Ctl::DecPlus => {
                a.format.decimals = Some(a.format.decimals.map_or(0, |d| (d + 1).min(15)));
                "decimal places"
            }
            Ctl::FactorMinus | Ctl::FactorPlus => {
                let f = axis.factor.unwrap_or(1.0);
                let n = if ctl == Ctl::FactorPlus {
                    f * 10.0
                } else {
                    f / 10.0
                };
                let n = (n.log10() * 1e9).round() / 1e9;
                let n = 10f64.powf(n);
                a.factor = if (n - 1.0).abs() < 1e-12 {
                    None
                } else {
                    Some(n)
                };
                "divide by"
            }
            Ctl::LabelMinus | Ctl::LabelPlus => {
                let base = if axis.label_size > 0.0 {
                    axis.label_size
                } else {
                    DEFAULT_LABEL
                };
                a.label_size =
                    (base + if ctl == Ctl::LabelPlus { 1.0 } else { -1.0 }).clamp(4.0, 72.0);
                "tick label size"
            }
            Ctl::AngleMinus | Ctl::AnglePlus => {
                let by = if ctl == Ctl::AnglePlus { 15.0 } else { -15.0 };
                // Stored as Origin does, from 0 up to 360; stepped between -90 and 90.
                let now = signed_angle(axis.label_rotation);
                a.label_rotation = (now + by).clamp(-90.0, 90.0).rem_euclid(360.0);
                "tick label angle"
            }
            Ctl::WidthMinus | Ctl::WidthPlus => {
                let now = if axis.line_width > 0.0 {
                    axis.line_width
                } else {
                    1.0
                };
                let next = if ctl == Ctl::WidthPlus {
                    WIDTHS.iter().find(|&&w| w > now + 0.01)
                } else {
                    WIDTHS.iter().rev().find(|&&w| w < now - 0.01)
                };
                let Some(&next) = next else { return };
                a.line_width = next;
                a.settle_opposite();
                "axis width"
            }
            Ctl::Paint(part, k) => {
                let c = exodus_model::indexed_color(k).unwrap_or_default();
                let (to, what) = match part {
                    Part::Line => (&mut a.color, "axis colour"),
                    Part::Labels => (&mut a.label_color, "number colour"),
                    Part::Title => (&mut a.title_color, "title colour"),
                };
                *to = c;
                // An axis without a title has its line's colour for one.
                if part == Part::Line && axis.title.is_empty() && axis.title_size == 0.0 {
                    a.title_color = c;
                }
                a.settle_opposite();
                what
            }
            Ctl::TitleMinus | Ctl::TitlePlus => {
                let base = if axis.title_size > 0.0 {
                    axis.title_size
                } else {
                    DEFAULT_TITLE
                };
                a.title_size =
                    (base + if ctl == Ctl::TitlePlus { 1.0 } else { -1.0 }).clamp(4.0, 72.0);
                "title size"
            }
            Ctl::TitleFont(f) => {
                a.title_font = f;
                "title font"
            }
            Ctl::LabelFont(f) => {
                a.label_font = f;
                "tick label font"
            }
            Ctl::Major(d) => {
                a.line.major = d;
                "major ticks"
            }
            Ctl::Minor(d) => {
                a.line.minor = d;
                "minor ticks"
            }
            Ctl::LengthMinus | Ctl::LengthPlus => {
                let base = if axis.tick_length > 0.0 {
                    axis.tick_length
                } else {
                    DEFAULT_TICK
                };
                a.tick_length =
                    (base + if ctl == Ctl::LengthPlus { 1.0 } else { -1.0 }).clamp(1.0, 50.0);
                "tick length"
            }
            Ctl::Opposite(on) => {
                a.opposite.shown = on;
                "opposite axis"
            }
            Ctl::GridShown { major } => {
                let g = Viewer::grid_mut(&mut a, major);
                g.shown = !g.shown;
                "grid"
            }
            Ctl::GridStyle { major } => {
                let g = Viewer::grid_mut(&mut a, major);
                g.style = next_grid_style(g.style);
                "grid style"
            }
            Ctl::GridColor { major } => {
                let g = Viewer::grid_mut(&mut a, major);
                g.color = next_grid_color(g.color);
                "grid colour"
            }
            Ctl::Reverse => {
                std::mem::swap(&mut a.from, &mut a.to);
                "reverse"
            }
            Ctl::Rescale => {
                let Some((lo, hi)) = self.data_range(id) else {
                    self.refusal = Some(crate::interact::Refusal {
                        axis: id,
                        slot: Slot::Format,
                        text: "This layer has no data to rescale to.".into(),
                    });
                    return;
                };
                let (lo, hi) = if axis.scale != exodus_model::Scale::Linear {
                    // A log axis is rounded in its own decades.
                    (lo / 1.5, hi * 1.5)
                } else {
                    crate::newgraph::auto_range(lo, hi, false)
                };
                if axis.from > axis.to {
                    a.from = hi;
                    a.to = lo;
                } else {
                    a.from = lo;
                    a.to = hi;
                }
                "rescale"
            }
            Ctl::AddLine => {
                let middle = crate::table::number((axis.from + axis.to) / 2.0);
                self.fmt.line = Some((id, TextEdit::new(&middle)));
                self.fmt.add = None;
                self.refusal = None;
                return;
            }
            Ctl::LineValue => return,
            Ctl::LineApply => {
                self.fmt_commit_line();
                return;
            }
            Ctl::AddBreak => {
                self.fmt.line = None;
                if self.fmt.add.as_ref().is_some_and(|f| f.id == id) {
                    self.fmt.add = None;
                } else {
                    let (lo, hi) = (axis.from.min(axis.to), axis.from.max(axis.to));
                    let at = |f: f64| crate::table::number(lo + (hi - lo) * f);
                    self.fmt.add = Some(AddBreakForm {
                        id,
                        from: TextEdit::new(&at(0.45)),
                        to: TextEdit::new(&at(0.55)),
                        focus: 0,
                    });
                    self.refusal = None;
                }
                return;
            }
            Ctl::BreakFrom | Ctl::BreakTo => {
                if let Some(f) = self.fmt.add.as_mut() {
                    f.focus = u8::from(ctl == Ctl::BreakTo);
                }
                return;
            }
            Ctl::BreakApply => {
                self.fmt_commit_break();
                return;
            }
            Ctl::RemoveBreak(i) => {
                if i >= a.breaks.len() {
                    return;
                }
                a.breaks.remove(i);
                "remove break"
            }
        };
        self.run_axis(id, a, what, Slot::Format);
    }

    fn grid_mut(a: &mut Axis, major: bool) -> &mut GridLine {
        if major {
            &mut a.grid_major
        } else {
            &mut a.grid_minor
        }
    }

    /// The data of the layer's plots along axis `id`: smallest and largest finite value (above
    /// 0 on a log axis).
    fn data_range(&self, id: AxisId) -> Option<(f64, f64)> {
        let Some(Window::Graph(g)) = self.window(id.graph) else {
            return None;
        };
        let layer = g.layers.get(id.layer)?;
        let axis = self.axis_of(id)?;
        let log = !matches!(axis.scale, exodus_model::Scale::Linear);
        let data = exodus_plot::ProjectData::from_project(&self.project);
        use exodus_plot::DataSource;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut see = |v: f64| {
            if v.is_finite() && (!log || v > 0.0) {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        };
        for pl in &layer.plots {
            // The layer's Y axis is not the one a right-axis plot is drawn against.
            if id.kind == AxisKind::Y && pl.style.right_y {
                continue;
            }
            if let Some(f) = &pl.function {
                let v = if id.kind == AxisKind::X { &f.x } else { &f.y };
                v.iter().for_each(|v| see(*v));
                continue;
            }
            let (a, b) = pl.rows.unwrap_or((0, usize::MAX));
            let slice = |v: &[f64]| {
                v.iter()
                    .skip(a)
                    .take(b.saturating_sub(a))
                    .copied()
                    .collect::<Vec<_>>()
            };
            // A bar plot runs its x values along the layer's y axis and its y values along the x
            // axis, so the axis that shows the plot's x is the other one.
            if (id.kind == AxisKind::X) != (pl.kind == exodus_model::PlotKind::Bar) {
                match &pl.x {
                    Some(c) => {
                        if let Some(v) = data.values(c) {
                            slice(&v).into_iter().for_each(|v| see(v + pl.x_offset));
                        }
                    }
                    None => {
                        let n = data.values(&pl.y).map_or(0, |v| v.len());
                        (a..n.min(b)).for_each(|i| see(pl.row_x(i) + pl.x_offset));
                    }
                }
            } else if let Some(v) = data.values(&pl.y) {
                slice(&v).into_iter().for_each(|v| see(pl.drawn_y(v)));
            }
        }
        (lo <= hi).then_some((lo, hi))
    }

    /// The break being added is applied: its values must lie inside the axis.
    fn fmt_commit_break(&mut self) {
        let Some(f) = self.fmt.add.clone() else {
            return;
        };
        let id = f.id;
        let Some(axis) = self.axis_of(id).cloned() else {
            return;
        };
        let fail = |v: &mut Viewer, text: String| {
            v.refusal = Some(crate::interact::Refusal {
                axis: id,
                slot: Slot::Format,
                text,
            });
        };
        let (a, b) = match (
            crate::edit::parse_number(&f.from.text),
            crate::edit::parse_number(&f.to.text),
        ) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => return fail(self, e),
        };
        let (lo, hi) = (axis.from.min(axis.to), axis.from.max(axis.to));
        if !(a < b && lo < a && b < hi) {
            return fail(
                self,
                format!(
                    "A break needs From below To, both inside the axis ({} to {})",
                    crate::table::number(lo),
                    crate::table::number(hi)
                ),
            );
        }
        let to_frac = |v: f64| {
            if matches!(axis.scale, exodus_model::Scale::Linear) || lo <= 0.0 {
                (v - lo) / (hi - lo)
            } else {
                (v.ln() - lo.ln()) / (hi.ln() - lo.ln())
            }
        };
        let mut after = axis.clone();
        after.breaks.push(AxisBreak {
            from: a,
            to: b,
            position: to_frac((a + b) / 2.0).clamp(0.0, 1.0),
            step_after: None,
            minor_after: None,
        });
        after.breaks.sort_by(|x, y| x.from.total_cmp(&y.from));
        if self.run_axis(id, after, "add break", Slot::Format) {
            self.fmt.add = None;
        }
    }

    /// The typed value of a reference line is applied.
    fn fmt_commit_line(&mut self) {
        let Some((id, field)) = self.fmt.line.clone() else {
            return;
        };
        let done = crate::edit::parse_number(&field.text)
            .and_then(|v| self.add_reference_line(id, v, "value"));
        match done {
            Ok(()) => self.fmt.line = None,
            Err(text) => {
                // The note under the controls can be below the fold.
                self.flash = Some(text.clone());
                self.refusal = Some(crate::interact::Refusal {
                    axis: id,
                    slot: Slot::Format,
                    text,
                });
            }
        }
    }

    /// Is a break or a line being typed for the selected axis?
    pub(crate) fn axis_form_open(&self) -> bool {
        let id = self.selected_axis();
        self.tree.rename.is_none()
            && (self.fmt.add.as_ref().is_some_and(|f| Some(f.id) == id)
                || self.fmt.line.as_ref().is_some_and(|f| Some(f.0) == id))
    }

    /// Keys for the break and line forms; `true` when one took the key.
    pub fn fmt_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        let selected = self.selected_axis();
        if let Some((_, e)) = self.fmt.line.as_mut().filter(|f| Some(f.0) == selected) {
            return match e.key(text, key, mods.shift, mods.cmd) {
                KeyOutcome::Edited | KeyOutcome::Next { .. } => true,
                KeyOutcome::Ignored => false,
                KeyOutcome::Commit => {
                    self.fmt_commit_line();
                    true
                }
                KeyOutcome::Cancel => {
                    self.fmt.line = None;
                    true
                }
            };
        }
        let Some(f) = self.fmt.add.as_mut() else {
            return false;
        };
        let e = if f.focus == 0 { &mut f.from } else { &mut f.to };
        match e.key(text, key, mods.shift, mods.cmd) {
            KeyOutcome::Edited => true,
            KeyOutcome::Ignored => false,
            KeyOutcome::Commit => {
                self.fmt_commit_break();
                true
            }
            KeyOutcome::Next { .. } => {
                f.focus ^= 1;
                true
            }
            KeyOutcome::Cancel => {
                self.fmt.add = None;
                true
            }
        }
    }
}
