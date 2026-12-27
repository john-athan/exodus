//! The Image panel of the inspector: what a matrix measures (region, histogram, line profile),
//! the operations with a live preview, and Apply. Apply never changes the matrix it reads: it
//! adds a new matrix, or a workbook with the numbers, as one undo step, saying in the new
//! window how it was made. Controls are `img:NAME`, drawn and pressed like those of the
//! Process panel (`processview.rs`).

use crate::edit::Command;
use crate::imageview::{DragKind, Picture};
use crate::job::Job;
use crate::newgraph::{self, GraphChange, Rescale};
use crate::paint::{self, Painter, stroke};
use crate::processview::{Flow, hash, rect};
use crate::view::Viewer;
use exodus_image::{
    Arithmetic, Histogram, Image, Object, ProfilePoint, Region, Statistics, Turn, is_missing,
    present,
};
use exodus_model::{
    Column, ColumnData, Designation, MatrixBook, MatrixSheet, PlotKind, Window, WindowId, Workbook,
    Worksheet,
};
use exodus_scene::{HAlign, PathCommand, Point, Rect};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Gaussian,
    Median,
    Mean,
    Plane,
    Ball,
    Threshold,
    Objects,
    Crop,
    TurnRight,
    TurnLeft,
    TurnHalf,
    FlipAcross,
    FlipDown,
    Bin,
    Subtract,
    Divide,
    Spectrum,
}

/// In the order of the buttons: `img:op:N`.
pub const OPS: [(Op, &str); 17] = [
    (Op::Gaussian, "Gaussian"),
    (Op::Median, "Median"),
    (Op::Mean, "Mean"),
    (Op::Plane, "Plane"),
    (Op::Ball, "Rolling ball"),
    (Op::Threshold, "Threshold"),
    (Op::Objects, "Objects"),
    (Op::Crop, "Crop"),
    (Op::TurnRight, "Turn right"),
    (Op::TurnLeft, "Turn left"),
    (Op::TurnHalf, "Turn 180"),
    (Op::FlipAcross, "Flip left-right"),
    (Op::FlipDown, "Flip up-down"),
    (Op::Bin, "Bin"),
    (Op::Subtract, "Subtract"),
    (Op::Divide, "Divide"),
    (Op::Spectrum, "FFT power"),
];

/// The operations by what they are for, in the order of the buttons: `img:group:N`.
pub const GROUPS: [(&str, &[Op]); 6] = [
    ("Smooth", &[Op::Gaussian, Op::Median, Op::Mean]),
    ("Background", &[Op::Plane, Op::Ball]),
    ("Objects", &[Op::Threshold, Op::Objects]),
    (
        "Shape",
        &[
            Op::Crop,
            Op::Bin,
            Op::TurnRight,
            Op::TurnLeft,
            Op::TurnHalf,
            Op::FlipAcross,
            Op::FlipDown,
        ],
    ),
    ("Combine", &[Op::Subtract, Op::Divide]),
    ("Fourier", &[Op::Spectrum]),
];

/// A heading of the panel.
fn section(p: &mut Painter<'_>, f: &mut Flow, title: &str) {
    f.y += 6.0;
    let color = p.th.text;
    p.text(f.x, f.y + 8.0, title, 13.0, true, color, HAlign::Left);
    f.y += 24.0;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub sigma: f64,
    pub radius: usize,
    pub ball: f64,
    pub dark: bool,
    /// Keep the background itself, not the data without it.
    pub background: bool,
    /// The threshold; `None` takes Otsu's.
    pub level: Option<f64>,
    pub corners: bool,
    pub min_pixels: usize,
    pub bin: usize,
    pub sum: bool,
    pub width: usize,
    pub bins: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            sigma: 2.0,
            radius: 1,
            ball: 50.0,
            dark: false,
            background: false,
            level: None,
            corners: true,
            min_pixels: 1,
            bin: 2,
            sum: false,
            width: 1,
            bins: 64,
        }
    }
}

/// What an operation gave.
#[derive(Debug)]
pub enum Out {
    Matrix(Image, String),
    Objects { list: Vec<Object>, about: String },
}

#[derive(Clone)]
struct Measures {
    key: u64,
    stats: Result<Statistics, String>,
    histogram: Option<Histogram>,
    profile: Option<Vec<ProfilePoint>>,
}

#[derive(Default)]
pub struct Images {
    pub picture: Picture,
    /// The open group of operations.
    pub group: Option<usize>,
    pub op: Option<Op>,
    pub params: Params,
    /// The second matrix of Subtract and Divide: window and sheet.
    pub other: Option<(WindowId, usize)>,
    pub job: Job<u64, (u64, Result<Arc<Out>, String>)>,
    /// The input of the preview now wanted.
    key: u64,
    /// The matrix on screen read into the shape the operations take.
    source: Option<(u64, Arc<Image>)>,
    measures: Option<Measures>,
    pub refusal: Option<String>,
    /// Names of the matrix windows made in Exodus (`matrixstore.rs`).
    pub made: Vec<String>,
    /// Matrices made here that the written file holds: they are not kept beside it.
    pub in_file: std::collections::BTreeSet<String>,
    /// The last answer to whether the file can take a matrix: (file, matrix) and why not.
    home: Option<((usize, usize, String), Option<String>)>,
    /// Why the matrices companion is left alone: it could not be read.
    pub frozen: Option<String>,
    /// The last write of the companion failed.
    pub failed: bool,
    /// Pictures of image matrices decoded from the file, by window and sheet.
    pub stored: crate::imageimport::StoredPictures,
}

/// The pixels of a matrix sheet; `None` when it has none.
pub fn image_of(s: &MatrixSheet) -> Option<Image> {
    let mut img = Image::new(s.columns, s.rows, s.values.clone()).ok()?;
    img.x = s.x;
    img.y = s.y;
    Some(img)
}

pub fn sheet_of(name: &str, img: Image) -> MatrixSheet {
    MatrixSheet {
        name: name.into(),
        rows: img.height,
        columns: img.width,
        values: img.data,
        x: img.x,
        y: img.y,
    }
}

fn num(v: f64) -> String {
    crate::table::number(v)
}

fn compute(
    op: Op,
    img: &Image,
    p: &Params,
    region: Option<Region>,
    other: Option<&(Image, String)>,
) -> Result<Out, String> {
    use exodus_image as ex;
    let say = |e: ex::Error| e.to_string();
    let matrix =
        |r: Result<Image, ex::Error>, about: String| r.map(|i| Out::Matrix(i, about)).map_err(say);
    let background = |bg: Image, what: String| {
        if p.background {
            Ok(Out::Matrix(bg, format!("{what}: the background")))
        } else {
            matrix(
                ex::combine(img, &bg, Arithmetic::Subtract),
                format!("{what} subtracted"),
            )
        }
    };
    let level = || match p.level {
        Some(v) => Ok((v, format!("threshold {}", num(v)))),
        None => ex::otsu_threshold(img)
            .map(|v| (v, format!("Otsu threshold {}", num(v))))
            .map_err(say),
    };
    match op {
        Op::Gaussian => matrix(
            ex::gaussian(img, p.sigma),
            format!("Gaussian smoothing, sigma {} px", num(p.sigma)),
        ),
        Op::Median => {
            let side = 2 * p.radius + 1;
            matrix(
                ex::median(img, p.radius),
                format!("Median filter {side} x {side} px"),
            )
        }
        Op::Mean => {
            let side = 2 * p.radius + 1;
            matrix(
                ex::mean(img, p.radius),
                format!("Mean filter {side} x {side} px"),
            )
        }
        Op::Plane => {
            let plane = ex::fit_plane(img).map_err(say)?;
            let what = format!(
                "Fitted plane {} + {} per column + {} per row",
                num(plane.offset),
                num(plane.per_column),
                num(plane.per_row)
            );
            background(ex::plane_background(img).map_err(say)?, what)
        }
        Op::Ball => {
            let unit = ex::rolling_ball_unit(img);
            let what = format!(
                "Rolling ball background (paraboloid), radius {} px, one height step {}{}",
                num(p.ball),
                num(unit),
                if p.dark { ", dark on light" } else { "" }
            );
            let bg = ex::rolling_ball(img, p.ball, unit, p.dark).map_err(say)?;
            background(bg, what)
        }
        Op::Threshold => {
            let (v, what) = level()?;
            matrix(
                ex::threshold(img, v),
                format!("1 where the value is above the {what}, else 0"),
            )
        }
        Op::Objects => {
            let (v, what) = level()?;
            let mask = ex::threshold(img, v).map_err(say)?;
            let list = ex::objects(&mask, img, p.corners, p.min_pixels).map_err(say)?;
            let about = format!(
                "Connected objects above the {what}, {} neighbours, at least {} px",
                if p.corners { 8 } else { 4 },
                p.min_pixels
            );
            Ok(Out::Objects { list, about })
        }
        Op::Crop => {
            let r = region.ok_or("Drag a box on the picture to say what to keep")?;
            matrix(
                ex::crop(img, r),
                format!(
                    "Cropped to columns {} to {}, rows {} to {}",
                    r.left + 1,
                    r.right.min(img.width),
                    r.top + 1,
                    r.bottom.min(img.height)
                ),
            )
        }
        Op::TurnRight => matrix(
            Ok(ex::turn(img, Turn::Clockwise)),
            "Turned 90 degrees clockwise".into(),
        ),
        Op::TurnLeft => matrix(
            Ok(ex::turn(img, Turn::Counterclockwise)),
            "Turned 90 degrees counterclockwise".into(),
        ),
        Op::TurnHalf => matrix(Ok(ex::turn(img, Turn::Half)), "Turned 180 degrees".into()),
        Op::FlipAcross => matrix(Ok(ex::flip(img, true)), "Flipped left to right".into()),
        Op::FlipDown => matrix(Ok(ex::flip(img, false)), "Flipped top to bottom".into()),
        Op::Bin => matrix(
            ex::bin(img, p.bin, p.sum),
            format!(
                "Binned {n} x {n}, {}",
                if p.sum { "sum" } else { "mean" },
                n = p.bin
            ),
        ),
        Op::Subtract | Op::Divide => {
            let (b, name) = other.ok_or("Choose the second matrix")?;
            let (how, word) = if op == Op::Subtract {
                (Arithmetic::Subtract, "Minus")
            } else {
                (Arithmetic::Divide, "Divided by")
            };
            matrix(ex::combine(img, b, how), format!("{word} {name}"))
        }
        Op::Spectrum => matrix(
            ex::power_spectrum(img),
            "Fourier power spectrum |F|^2 / N^2, zero frequency in the middle".into(),
        ),
    }
}

/// A numeric column of a result.
fn column(i: usize, long: &str, d: Designation, data: Vec<f64>) -> Column {
    Column {
        name: char::from(b'A' + i as u8).to_string(),
        long_name: long.into(),
        designation: d,
        data: ColumnData::Numeric(data),
        ..Column::default()
    }
}

impl Viewer {
    /// The matrix the panel is about: the one the focused pane shows.
    fn panel_matrix(&self) -> Option<(usize, (WindowId, usize))> {
        let row = self.ws.focused().current()?;
        Some((row, self.matrix_of(row)?))
    }

    fn matrix_sheet(&self, on: (WindowId, usize)) -> Option<(&MatrixBook, &MatrixSheet)> {
        match self.project.root.window(on.0)? {
            Window::Matrix(m) => Some((m, m.sheets.get(on.1)?)),
            _ => None,
        }
    }

    /// Changes when the values of any matrix may have changed.
    pub(crate) fn picture_key(&self) -> u64 {
        hash((self.data_rev, self.history.revision(), self.images.key))
    }

    fn source_key(&self, on: (WindowId, usize)) -> u64 {
        hash((on, self.data_rev, self.history.revision()))
    }

    /// The matrix `on` as the operations read it.
    pub(crate) fn source(&mut self, on: (WindowId, usize)) -> Option<Arc<Image>> {
        let key = self.source_key(on);
        if let Some((k, img)) = &self.images.source
            && *k == key
        {
            return Some(Arc::clone(img));
        }
        let img = match self.matrix_sheet(on) {
            Some((_, s)) if s.rows > 0 => Arc::new(image_of(s)?),
            _ => return None,
        };
        self.images.source = Some((key, Arc::clone(&img)));
        Some(img)
    }

    fn picture_name(&self, on: (WindowId, usize)) -> String {
        let Some((m, s)) = self.matrix_sheet(on) else {
            return String::new();
        };
        if m.sheets.len() > 1 {
            format!("{} {}", m.name, s.name)
        } else {
            m.name.clone()
        }
    }

    /// The region the box on this matrix stands for.
    fn marked_region(&self, on: (WindowId, usize)) -> Option<Region> {
        self.images
            .picture
            .mark
            .filter(|m| m.on == on && m.kind == DragKind::Region)
            .map(|m| m.region())
    }

    /// Starts or looks up the preview of the chosen operation.
    fn preview_image(&mut self, on: (WindowId, usize)) -> Option<Result<Arc<Out>, String>> {
        let op = self.images.op?;
        let img = self.source(on)?;
        let region = (op == Op::Crop).then(|| self.marked_region(on)).flatten();
        let other_on = matches!(op, Op::Subtract | Op::Divide)
            .then_some(self.images.other)
            .flatten();
        let p = self.images.params.clone();
        let key = hash((
            self.source_key(on),
            op,
            region.map(|r| (r.left, r.top, r.right, r.bottom)),
            other_on,
            (
                p.sigma.to_bits(),
                p.radius,
                p.ball.to_bits(),
                p.dark,
                p.background,
            ),
            (
                p.level.map(f64::to_bits),
                p.corners,
                p.min_pixels,
                p.bin,
                p.sum,
            ),
        ));
        self.images.key = key;
        let other = other_on
            .filter(|_| self.images.job.fresh(&key).is_none())
            .and_then(|o| {
                let name = self.picture_name(o);
                Some((image_of(self.matrix_sheet(o)?.1)?, name))
            });
        let large = img.data.len() > 300_000;
        self.images
            .job
            .get(&key, large, || {
                move || {
                    (
                        key,
                        compute(op, &img, &p, region, other.as_ref()).map(Arc::new),
                    )
                }
            })
            .map(|v| v.1.clone())
    }

    /// What the picture of a matrix pane shows: the preview of the chosen operation when it is
    /// about this matrix and gives a picture, else the matrix itself.
    pub(crate) fn picture_of(
        &mut self,
        on: (WindowId, usize),
    ) -> Option<(Arc<Image>, Option<String>)> {
        let img = self.source(on)?;
        if self.panel_matrix().is_some_and(|(_, o)| o == on)
            // A box to crop is drawn on the matrix itself.
            && self.images.op != Some(Op::Crop)
            && let Some(Ok(out)) = self.preview_image(on)
            && let Out::Matrix(shown, _) = &*out
        {
            let name = OPS.iter().find(|o| Some(o.0) == self.images.op);
            let caption = format!("Preview: {}", name.map_or("", |o| o.1));
            return Some((Arc::new(shown.clone()), Some(caption)));
        }
        Some((img, None))
    }

    /// Centres of the objects of the preview, in pixels.
    pub(crate) fn picture_objects(&self, on: (WindowId, usize)) -> Vec<(f64, f64)> {
        if self.panel_matrix().is_none_or(|(_, o)| o != on) || self.images.op != Some(Op::Objects) {
            return Vec::new();
        }
        match self.images.job.fresh(&self.images.key) {
            Some((_, Ok(out))) => match &**out {
                Out::Objects { list, .. } => list.iter().take(2000).map(|o| o.centre).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn measures(&mut self, on: (WindowId, usize)) -> Option<Measures> {
        let img = self.source(on)?;
        let mark = self.images.picture.mark.filter(|m| m.on == on);
        let p = &self.images.params;
        let key = hash((
            self.source_key(on),
            mark.map(|m| {
                (
                    m.kind == DragKind::Line,
                    [m.from.0, m.from.1, m.to.0, m.to.1].map(f64::to_bits),
                )
            }),
            p.width,
            p.bins,
        ));
        if let Some(m) = &self.images.measures
            && m.key == key
        {
            return Some(m.clone());
        }
        let line = mark.filter(|m| m.kind == DragKind::Line);
        let region = self.marked_region(on).unwrap_or_else(|| Region::all(&img));
        let m = Measures {
            key,
            stats: exodus_image::statistics(&img, region).map_err(|e| e.to_string()),
            histogram: exodus_image::histogram(&img, region, p.bins).ok(),
            profile: line
                .and_then(|m| exodus_image::line_profile(&img, m.from, m.to, p.width).ok()),
        };
        self.images.measures = Some(m.clone());
        Some(m)
    }

    // -- the panel ---------------------------------------------------------------------------

    pub(crate) fn draw_image_panel(&mut self, p: &mut Painter<'_>, x: f64, y: &mut f64, w: f64) {
        let Some((_, on)) = self.panel_matrix() else {
            return;
        };
        let th = p.th;
        let mut f = Flow { x, w, y: *y + 6.0 };
        let numbers = self.images.picture.numbers.contains(&on.0);
        let made = self
            .matrix_sheet(on)
            .is_some_and(|(m, _)| self.images.made.contains(&m.name));
        if made && let Some((m, _)) = self.matrix_sheet(on) {
            let label = m.label.clone();
            self.an_text(p, &mut f, &label, th.text);
        }
        self.an_choices(
            p,
            &mut f,
            "img:view",
            &["Picture", "Numbers"],
            Some(usize::from(numbers)),
            2,
        );
        let Some(img) = self.source(on) else {
            let why = self.no_picture_text(on);
            self.an_text(p, &mut f, &why, th.muted);
            if let Some(r) = self.images.refusal.clone() {
                self.an_text(p, &mut f, &r, th.notice);
            }
            self.stored_picture_controls(p, &mut f, on);
            *y = f.y;
            return;
        };
        let look = self.images.picture.look;
        self.an_choices(
            p,
            &mut f,
            "img:colour",
            &["Grey", "Colour"],
            Some(usize::from(look.colour)),
            2,
        );
        self.an_choices(
            p,
            &mut f,
            "img:range",
            &["Full range", "Clip 0.5 %"],
            Some(usize::from(look.clipped)),
            2,
        );

        // Processing first: the group, its operations, then the settings and Apply right
        // under the chosen one.
        section(p, &mut f, "Process");
        let groups: Vec<&str> = GROUPS.iter().map(|g| g.0).collect();
        self.an_choices(p, &mut f, "img:group", &groups, self.images.group, 3);
        if let Some(ops) = self.images.group.and_then(|g| GROUPS.get(g)) {
            let w = f.w / 2.0;
            for (i, op) in ops.1.iter().enumerate() {
                let Some(k) = OPS.iter().position(|o| o.0 == *op) else {
                    continue;
                };
                let b = rect(
                    f.x + (i % 2) as f64 * w,
                    f.y + (i / 2) as f64 * 26.0,
                    w - 4.0,
                    23.0,
                );
                let chosen = self.images.op == Some(*op);
                self.an_button(p, &format!("img:op:{k}"), b, OPS[k].1, (chosen, true));
            }
            f.y += ops.1.len().div_ceil(2) as f64 * 26.0 + 4.0;
            self.draw_op_part(p, &mut f, on, &img);
        }

        section(p, &mut f, "Measure");
        let drag = usize::from(self.images.picture.drag == DragKind::Line);
        self.an_choices(
            p,
            &mut f,
            "img:drag",
            &["Region", "Line profile"],
            Some(drag),
            2,
        );
        self.draw_measure_part(p, &mut f, on, &img);
        if made {
            let size = num(img.step_x().abs());
            self.an_number(p, &mut f, "img:pixel", "Pixel size", &size, false);
            let note = self.made_note(on);
            self.an_text(p, &mut f, &note, th.muted);
        }
        *y = f.y;
    }

    pub(crate) fn save_path(&self) -> Option<std::path::PathBuf> {
        self.save.doc.as_ref().map(|d| d.path.clone())
    }

    /// Where a matrix made here is kept, said before anybody saves.
    /// What Save will do with the matrix made here: write it into the file, or keep it
    /// beside, and why.
    pub(crate) fn made_note(&mut self, on: (WindowId, usize)) -> String {
        let Some(name) = self.matrix_sheet(on).map(|(m, _)| m.name.clone()) else {
            return String::new();
        };
        if self.images.in_file.contains(&name) {
            return "Made in Exodus and written into the file.".into();
        }
        let Some(why) = self.matrix_home_refusal(&name) else {
            return "Made in Exodus. Save writes it into the file.".into();
        };
        let why = why
            .split_once("edit refused: ")
            .map_or(why.as_str(), |x| x.1)
            .to_string();
        let kept = match &self.save_path() {
            Some(path) if !crate::platform::WEB => format!(
                "Save keeps it in {} beside the project",
                crate::matrixstore::path_for(path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            _ => "It lasts for this session".into(),
        };
        format!("Made in Exodus. {kept}: {why}.")
    }

    /// Why the document's file cannot take the matrix called `name`. Asked once per file and
    /// name: the answer needs the file read for writing.
    fn matrix_home_refusal(&mut self, name: &str) -> Option<String> {
        let Some(doc) = &self.save.doc else {
            return Some("the window has no file".into());
        };
        let key = (
            doc.bytes.as_ptr() as usize,
            doc.bytes.len(),
            name.to_string(),
        );
        if let Some((k, why)) = &self.images.home
            && *k == key
        {
            return why.clone();
        }
        let made = self.made_matrices();
        let m = made.iter().find(|m| m.book.name == name)?;
        let why = match exodus_opj::ProjectEdit::open(doc.bytes.clone()) {
            Ok(pe) => pe.matrix_refusal(&m.book, &m.folder),
            Err(e) => Some(e.to_string()),
        };
        self.images.home = Some((key, why.clone()));
        why
    }

    fn draw_measure_part(
        &mut self,
        p: &mut Painter<'_>,
        f: &mut Flow,
        on: (WindowId, usize),
        img: &Image,
    ) {
        let th = p.th;
        let Some(m) = self.measures(on) else {
            return;
        };
        let line = self
            .images
            .picture
            .mark
            .filter(|k| k.on == on && k.kind == DragKind::Line);
        if let Some(mark) = line {
            let width = self.images.params.width.to_string();
            self.an_number(p, f, "img:width", "Width, pixels", &width, true);
            if let Some(profile) = &m.profile {
                let pts: Vec<(f64, f64)> = profile.iter().map(|q| (q.distance, q.value)).collect();
                plot(p, rect(f.x, f.y, f.w, 100.0), &pts, false);
                f.y += 106.0;
                let text = format!(
                    "From column {} row {} to column {} row {}: length {}, {} points",
                    num(mark.from.0.round() + 1.0),
                    num(mark.from.1.round() + 1.0),
                    num(mark.to.0.round() + 1.0),
                    num(mark.to.1.round() + 1.0),
                    num(profile.last().map_or(0.0, |q| q.distance)),
                    profile.len()
                );
                self.an_text(p, f, &text, th.muted);
                let b = rect(f.x, f.y, f.w, 26.0);
                self.an_button(
                    p,
                    "img:add-profile",
                    b,
                    "Add profile to project",
                    (false, true),
                );
                f.y += 32.0;
            }
            return;
        }
        let region = self.marked_region(on);
        let title = match region {
            Some(r) => {
                let r = Region {
                    right: r.right.min(img.width),
                    bottom: r.bottom.min(img.height),
                    ..r
                };
                format!(
                    "Region: columns {} to {}, rows {} to {}",
                    r.left + 1,
                    r.right,
                    r.top + 1,
                    r.bottom
                )
            }
            None => "All pixels".to_string(),
        };
        self.an_text(p, f, &title, th.text);
        match &m.stats {
            Err(why) => self.an_text(p, f, why, th.muted),
            Ok(s) => {
                let mut line = |label: &str, v: String| {
                    p.text(f.x, f.y + 8.0, label, 11.5, false, th.muted, HAlign::Left);
                    p.text(
                        f.x + f.w,
                        f.y + 8.0,
                        &v,
                        11.5,
                        false,
                        th.text,
                        HAlign::Right,
                    );
                    f.y += 16.0;
                };
                line("Mean", num(s.mean));
                line("Standard deviation", sd(s.sd));
                line("Minimum", num(s.min));
                line("Maximum", num(s.max));
                line("Sum", num(s.sum));
                line("Pixels with a value", s.count.to_string());
                if s.missing > 0 {
                    line("Pixels without", s.missing.to_string());
                }
                line("Area, axis units", num(s.area));
                f.y += 4.0;
            }
        }
        if let Some(h) = &m.histogram {
            let pts: Vec<(f64, f64)> = h
                .centres()
                .into_iter()
                .zip(h.counts.iter().map(|&c| c as f64))
                .collect();
            plot(p, rect(f.x, f.y, f.w, 60.0), &pts, true);
            f.y += 66.0;
            let bins = self.images.params.bins.to_string();
            self.an_number(p, f, "img:bins", "Histogram bins", &bins, true);
            let half = (f.w - 6.0) / 2.0;
            let b = rect(f.x, f.y, half, 26.0);
            self.an_button(p, "img:add-stats", b, "Add statistics", (false, true));
            let b = rect(f.x + half + 6.0, f.y, half, 26.0);
            self.an_button(p, "img:add-histogram", b, "Add histogram", (false, true));
            f.y += 32.0;
        }
    }

    fn draw_op_part(
        &mut self,
        p: &mut Painter<'_>,
        f: &mut Flow,
        on: (WindowId, usize),
        img: &Image,
    ) {
        let th = p.th;
        let Some(op) = self.images.op else {
            return;
        };
        let par = self.images.params.clone();
        let onoff = |b: bool| Some(usize::from(b));
        let level = |v: &Viewer| match v.images.params.level {
            Some(l) => num(l),
            None => exodus_image::otsu_threshold(img).map_or("Otsu".into(), num),
        };
        match op {
            Op::Gaussian => {
                self.an_number(p, f, "img:sigma", "Sigma, pixels", &num(par.sigma), true);
            }
            Op::Median | Op::Mean => {
                let side = 2 * par.radius + 1;
                let v = par.radius.to_string();
                self.an_number(p, f, "img:radius", "Radius, pixels", &v, true);
                self.an_text(
                    p,
                    f,
                    &format!("A window of {side} x {side} pixels"),
                    th.muted,
                );
            }
            Op::Plane | Op::Ball => {
                if op == Op::Ball {
                    self.an_number(p, f, "img:ball", "Radius, pixels", &num(par.ball), true);
                    self.an_choices(
                        p,
                        f,
                        "img:dark",
                        &["Light on dark", "Dark on light"],
                        onoff(par.dark),
                        2,
                    );
                }
                self.an_choices(
                    p,
                    f,
                    "img:keep",
                    &["Data minus it", "The background"],
                    onoff(par.background),
                    2,
                );
            }
            Op::Threshold | Op::Objects => {
                let v = level(self);
                self.an_number(p, f, "img:level", "Threshold", &v, false);
                let chosen = onoff(par.level.is_some());
                self.an_choices(p, f, "img:auto", &["Otsu", "Typed"], chosen, 2);
                if op == Op::Objects {
                    self.an_choices(
                        p,
                        f,
                        "img:corners",
                        &["4 neighbours", "8 neighbours"],
                        onoff(par.corners),
                        2,
                    );
                    let v = par.min_pixels.to_string();
                    self.an_number(p, f, "img:min", "Smallest, pixels", &v, true);
                }
            }
            Op::Bin => {
                let v = par.bin.to_string();
                self.an_number(p, f, "img:bin", "Pixels per side", &v, true);
                self.an_choices(p, f, "img:sum", &["Mean", "Sum"], onoff(par.sum), 2);
            }
            Op::Subtract | Op::Divide => {
                let others = self.other_matrices(on, (img.width, img.height));
                if others.is_empty() {
                    let why = format!(
                        "No other matrix of {} x {} pixels is in the project",
                        img.width, img.height
                    );
                    self.an_text(p, f, &why, th.muted);
                } else {
                    let names: Vec<String> = others.iter().map(|&o| self.picture_name(o)).collect();
                    let labels: Vec<&str> = names.iter().map(String::as_str).collect();
                    let at = others.iter().position(|&o| Some(o) == self.images.other);
                    self.an_choices(p, f, "img:other", &labels, at, 2);
                }
            }
            _ => {}
        }
        let (ready, say) = match self.preview_image(on) {
            None => (false, "Computing".to_string()),
            Some(Err(why)) => (false, why),
            Some(Ok(out)) => match &*out {
                Out::Matrix(i, _) => (
                    true,
                    format!("New matrix of {} x {} pixels", i.width, i.height),
                ),
                Out::Objects { list, .. } => {
                    let area: f64 = list.iter().map(|o| o.area).sum();
                    let n = list.len().max(1) as f64;
                    (
                        !list.is_empty(),
                        format!(
                            "{}, mean area {}",
                            crate::draw::plural(list.len(), "object", "objects"),
                            num(area / n)
                        ),
                    )
                }
            },
        };
        self.an_text(p, f, &say, if ready { th.text } else { th.muted });
        if let Some(r) = self.images.refusal.clone() {
            self.an_text(p, f, &r, th.notice);
        }
        let half = (f.w - 6.0) / 2.0;
        let b = rect(f.x, f.y, half, 28.0);
        self.an_button(p, "img:cancel", b, "Cancel", (false, true));
        let b = rect(f.x + half + 6.0, f.y, half, 28.0);
        self.an_button(p, "img:apply", b, "Apply", (ready, ready));
        f.y += 36.0;
    }

    fn other_matrices(
        &self,
        on: (WindowId, usize),
        size: (usize, usize),
    ) -> Vec<(WindowId, usize)> {
        let mut out = Vec::new();
        for w in self.project.root.all_windows() {
            if let Window::Matrix(m) = w {
                for (k, s) in m.sheets.iter().enumerate() {
                    if (m.id, k) != on && (s.columns, s.rows) == size {
                        out.push((m.id, k));
                    }
                }
            }
        }
        out.truncate(40);
        out
    }

    /// The matrix windows a graph draws as a colour map or picture.
    fn matrices_of_graph(&self, row: usize) -> Vec<(WindowId, String)> {
        let Some(Window::Graph(g)) = self.window(row) else {
            return Vec::new();
        };
        let mut out: Vec<(WindowId, String)> = Vec::new();
        let plots = g.layers.iter().flat_map(|l| &l.plots);
        for plot in plots.filter(|p| p.kind == PlotKind::ColorMap && p.cells.is_none()) {
            for w in self.project.root.all_windows() {
                if let Window::Matrix(m) = w
                    && m.name == plot.y.book
                    && !out.iter().any(|o| o.0 == m.id)
                {
                    out.push((m.id, m.name.clone()));
                }
            }
        }
        out
    }

    /// Under the facts of a graph that shows a matrix: the way to the matrix and its panel.
    pub(crate) fn draw_graph_matrices(
        &mut self,
        p: &mut Painter<'_>,
        row: usize,
        x: f64,
        y: &mut f64,
        w: f64,
    ) {
        for (id, name) in self.matrices_of_graph(row) {
            *y += 8.0;
            let b = rect(x, *y, w, 28.0);
            let label = format!("Image: measure and process {name}");
            self.an_button(p, &format!("img:open:{}", id.0), b, &label, (false, true));
            *y += 28.0;
        }
    }

    // -- presses -----------------------------------------------------------------------------

    /// A press on the control `img:name`.
    pub(crate) fn image_click(&mut self, name: &str) {
        let (name, arg) = name.split_once(':').unwrap_or((name, ""));
        let pick: Option<usize> = arg.parse().ok();
        let second = pick == Some(1);
        if name == "open" {
            let id = arg.parse().ok().map(WindowId);
            if let Some(row) = id.and_then(|id| self.row_of(id)) {
                self.open_row(row, false);
            }
            return;
        }
        let Some((_, on)) = self.panel_matrix() else {
            return;
        };
        self.images.refusal = None;
        match name {
            "view" if second => {
                self.images.picture.numbers.insert(on.0);
                self.images.op = None;
            }
            "view" => {
                self.images.picture.numbers.remove(&on.0);
            }
            "colour" => self.images.picture.look.colour = second,
            "range" => self.images.picture.look.clipped = second,
            "drag" => {
                self.images.picture.drag = if second {
                    DragKind::Line
                } else {
                    DragKind::Region
                };
            }
            "group" => {
                // A second press closes the group.
                self.images.group = pick.filter(|&g| Some(g) != self.images.group);
                self.images.op = None;
            }
            "op" => self.images.op = pick.and_then(|i| OPS.get(i)).map(|o| o.0),
            "cancel" => self.images.op = None,
            "apply" => self.apply_image(on),
            "dark" => self.images.params.dark = second,
            "keep" => self.images.params.background = second,
            "corners" => self.images.params.corners = second,
            "sum" => self.images.params.sum = second,
            "auto" => {
                self.images.params.level = if second {
                    self.source(on)
                        .and_then(|i| exodus_image::otsu_threshold(&i).ok())
                } else {
                    None
                };
            }
            "other" => {
                let size = self
                    .matrix_sheet(on)
                    .map_or((0, 0), |(_, s)| (s.columns, s.rows));
                self.images.other =
                    pick.and_then(|i| self.other_matrices(on, size).get(i).copied());
            }
            "add-stats" => self.add_statistics(on),
            "add-histogram" => self.add_histogram(on),
            "add-profile" => self.add_profile(on),
            "read" => self.read_stored_picture(on),
            "sigma" | "radius" | "ball" | "level" | "min" | "bin" | "width" | "bins" | "pixel" => {
                let at = format!("img:{name}");
                let value = self.param(name, on);
                let text = value.map_or_else(String::new, |v| format!("{v}"));
                self.curves.edit = Some((at, crate::textedit::TextEdit::new(&text)));
            }
            _ => {
                if let Some(base) = name.strip_suffix(['-', '+']) {
                    let up = name.ends_with('+');
                    let Some(v) = self.param(base, on) else {
                        return;
                    };
                    let next = match base {
                        "sigma" | "ball" => {
                            if up {
                                v * 1.5
                            } else {
                                v / 1.5
                            }
                        }
                        _ => v + if up { 1.0 } else { -1.0 },
                    };
                    let next = match base {
                        "sigma" => (next * 10.0).round() / 10.0,
                        "ball" => next.round(),
                        _ => next,
                    };
                    self.set_param(base, next);
                }
            }
        }
    }

    fn param(&mut self, name: &str, on: (WindowId, usize)) -> Option<f64> {
        let p = &self.images.params;
        Some(match name {
            "sigma" => p.sigma,
            "radius" => p.radius as f64,
            "ball" => p.ball,
            "min" => p.min_pixels as f64,
            "bin" => p.bin as f64,
            "width" => p.width as f64,
            "bins" => p.bins as f64,
            "pixel" => self.source(on)?.step_x().abs(),
            "level" => match p.level {
                Some(v) => v,
                None => exodus_image::otsu_threshold(&*self.source(on)?).ok()?,
            },
            _ => return None,
        })
    }

    pub(crate) fn set_param(&mut self, name: &str, v: f64) {
        let p = &mut self.images.params;
        let whole = |v: f64, lo: usize, hi: usize| (v.max(0.0).round() as usize).clamp(lo, hi);
        match name {
            "sigma" => p.sigma = v.clamp(0.1, exodus_image::MAX_SIGMA),
            "radius" => p.radius = whole(v, 1, exodus_image::MAX_MEDIAN_RADIUS),
            "ball" => p.ball = v.clamp(1.0, 1e5),
            "level" => p.level = Some(v),
            "min" => p.min_pixels = whole(v, 1, 1 << 30),
            "bin" => p.bin = whole(v, 2, 1024),
            "width" => p.width = whole(v, 1, 1000),
            "bins" => p.bins = whole(v, 2, 1024),
            "pixel" => self.set_pixel_size(v),
            _ => {}
        }
    }

    /// Gives the matrix on screen square pixels of `size`, its first pixel at 0: an undo step.
    fn set_pixel_size(&mut self, size: f64) {
        let Some((_, on)) = self.panel_matrix() else {
            return;
        };
        if !(size.is_finite() && size > 0.0) {
            self.images.refusal = Some("The pixel size must be above 0".into());
            return;
        }
        let Some((m, s)) = self.matrix_sheet(on) else {
            return;
        };
        let span = |n: usize| (0.0, size * (n.max(2) - 1) as f64);
        let change = GraphChange {
            folder: Vec::new(),
            index: 0,
            books: Vec::new(),
            graphs: Vec::new(),
            matrices: Vec::new(),
            rescale: Some(Rescale {
                matrix: m.name.clone(),
                sheet: on.1,
                before: (s.x, s.y),
                after: (span(s.columns), span(s.rows)),
            }),
        };
        self.run_add(change, format!("Pixel size {}", num(size)));
    }

    /// The tooltip of the control `img:name`.
    pub(crate) fn image_tip(&self, name: &str) -> String {
        let (name, arg) = name.split_once(':').unwrap_or((name, ""));
        let base = name.trim_end_matches(['+', '-']);
        let second = arg == "1";
        let text = match base {
            "view" if second => "Show the values in a grid",
            "view" => "Show the matrix as a picture",
            "colour" if second => {
                "Draw with colours from dark blue to yellow; values are unchanged"
            }
            "colour" => "Draw in grey levels; values are unchanged",
            "range" if second => {
                "Let the lowest and highest half percent saturate on screen; values are unchanged"
            }
            "range" => "Draw from the smallest to the largest value",
            "drag" if second => "Drag a line on the picture to read the values along it",
            "drag" => "Drag a box on the picture to measure that region",
            "op" => match arg
                .parse()
                .ok()
                .and_then(|i: usize| OPS.get(i))
                .map(|o| o.0)
            {
                Some(Op::Gaussian) => "Smooth with a Gaussian; the edge uses the pixels it has",
                Some(Op::Median) => "Remove single bright or dark pixels, keeping edges",
                Some(Op::Mean) => "Replace each pixel by the mean of the window around it",
                Some(Op::Plane) => "Fit a tilted plane to all pixels and take it away",
                Some(Op::Ball) => "Background under peaks and spots by a rolling ball",
                Some(Op::Threshold) => "1 above a value, 0 below it",
                Some(Op::Objects) => "Count connected pixels above a value and measure them",
                Some(Op::Crop) => "Keep the box dragged on the picture",
                Some(Op::TurnRight) => "Turn a quarter clockwise; rows and columns swap",
                Some(Op::TurnLeft) => "Turn a quarter counterclockwise; rows and columns swap",
                Some(Op::TurnHalf) => "Turn by half a turn",
                Some(Op::FlipAcross) => "Mirror the columns",
                Some(Op::FlipDown) => "Mirror the rows",
                Some(Op::Bin) => "Combine blocks of pixels into one",
                Some(Op::Subtract) => "Subtract another matrix of the same size, pixel by pixel",
                Some(Op::Divide) => "Divide by another matrix; division by 0 gives a missing value",
                Some(Op::Spectrum) => "Power of the two-dimensional Fourier transform",
                None => "An operation on the matrix",
            },
            "group" => "Show the operations of this kind",
            "width" => "Pixels across the line that are averaged at each point",
            "bins" => "Number of classes of the histogram",
            "sigma" => "Standard deviation of the Gaussian in pixels",
            "radius" => "Pixels on each side of the middle one",
            "ball" => "Radius of the ball in pixels: larger than the things to keep",
            "dark" => "Whether the things to keep are lighter or darker than the background",
            "keep" => "What the new matrix holds",
            "level" => "Pixels above this value count",
            "auto" if second => "Use the typed threshold",
            "auto" => "Take the threshold by Otsu's method",
            "corners" => "Whether pixels touching at a corner are one object",
            "min" => "Objects with fewer pixels are left out",
            "bin" => "Pixels on each side of a block",
            "sum" => "Whether a block gives the mean or the sum of its pixels",
            "other" => "The second matrix",
            "pixel" => "Width and height of a pixel in your unit; rows and columns start at 0",
            "apply" => "Add the result as a new window, one undo step; the matrix stays as it is",
            "cancel" => "Leave the matrix as it is",
            "add-stats" => "Add these statistics to the project as a workbook",
            "add-histogram" => "Add the histogram as a workbook with a graph",
            "add-profile" => "Add the profile as a workbook with a graph",
            "read" => "Make a matrix of the picture's pixel values",
            "open" => "Show the matrix and its Image panel",
            _ => "A control of the Image panel",
        };
        text.into()
    }

    // -- apply -------------------------------------------------------------------------------

    fn apply_image(&mut self, on: (WindowId, usize)) {
        let out = match self.preview_image(on) {
            Some(Ok(out)) => out,
            Some(Err(why)) => {
                self.images.refusal = Some(why);
                return;
            }
            None => return,
        };
        let from = self.picture_name(on);
        match &*out {
            Out::Matrix(img, about) => {
                let label = format!("{about}, of {from}");
                self.add_matrix(vec![("MSheet1".into(), img.clone())], &label);
            }
            Out::Objects { list, about, .. } => {
                let col = |i, long: &str, d, f: &dyn Fn(&Object) -> f64| {
                    column(i, long, d, list.iter().map(f).collect())
                };
                let numbers = (1..=list.len()).map(|i| i as f64).collect();
                let mut first = column(0, "Object", Designation::X, numbers);
                first.comments = format!("{about}, of {from}");
                let columns = vec![
                    first,
                    col(1, "Area", Designation::Y, &|o| o.area),
                    col(2, "Equivalent diameter", Designation::Y, &|o| o.diameter),
                    col(3, "Centre X", Designation::Y, &|o| o.position.0),
                    col(4, "Centre Y", Designation::Y, &|o| o.position.1),
                    col(5, "Mean value", Designation::Y, &|o| o.mean),
                    col(6, "Sum of values", Designation::Y, &|o| o.sum),
                    col(7, "Pixels", Designation::Y, &|o| o.pixels as f64),
                    col(8, "Touches the edge", Designation::Y, &|o| {
                        f64::from(u8::from(o.touches_edge))
                    }),
                ];
                let label = format!("Objects of {from}");
                self.add_table(columns, &label, None);
            }
        }
        self.images.op = None;
    }

    fn add_statistics(&mut self, on: (WindowId, usize)) {
        let Some(Measures { stats: Ok(s), .. }) = self.measures(on) else {
            return;
        };
        let from = self.picture_name(on);
        let what = match self.marked_region(on) {
            Some(r) => format!(
                "columns {} to {}, rows {} to {}",
                r.left + 1,
                r.right,
                r.top + 1,
                r.bottom
            ),
            None => "all pixels".into(),
        };
        let names = [
            "Mean",
            "Standard deviation",
            "Minimum",
            "Maximum",
            "Sum",
            "Pixels with a value",
            "Pixels without a value",
            "Area",
        ];
        let mut first = Column {
            name: "A".into(),
            long_name: "Quantity".into(),
            designation: Designation::X,
            data: ColumnData::Text(names.map(String::from).to_vec()),
            ..Column::default()
        };
        first.comments = format!("Statistics of {from}, {what}");
        let values = vec![
            s.mean,
            s.sd,
            s.min,
            s.max,
            s.sum,
            s.count as f64,
            s.missing as f64,
            s.area,
        ];
        let columns = vec![first, column(1, "Value", Designation::Y, values)];
        self.add_table(columns, &format!("Statistics of {from}"), None);
    }

    fn add_histogram(&mut self, on: (WindowId, usize)) {
        let Some(Measures {
            histogram: Some(h), ..
        }) = self.measures(on)
        else {
            return;
        };
        let from = self.picture_name(on);
        let mut x = column(0, "Value", Designation::X, h.centres());
        x.comments = format!("Histogram of {from}, {} bins", h.counts.len());
        let counts = h.counts.iter().map(|&c| c as f64).collect();
        let columns = vec![x, column(1, "Pixels", Designation::Y, counts)];
        self.add_table(
            columns,
            &format!("Histogram of {from}"),
            Some(PlotKind::Column),
        );
    }

    fn add_profile(&mut self, on: (WindowId, usize)) {
        let Some(Measures {
            profile: Some(profile),
            ..
        }) = self.measures(on)
        else {
            return;
        };
        let Some(mark) = self.images.picture.mark else {
            return;
        };
        let from = self.picture_name(on);
        let at = |(c, r): (f64, f64)| format!("column {} row {}", num(c + 1.0), num(r + 1.0));
        let mut x = column(
            0,
            "Distance",
            Designation::X,
            profile.iter().map(|q| q.distance).collect(),
        );
        x.comments = format!(
            "Line profile of {from} from {} to {}, width {} px, bilinear",
            at(mark.from),
            at(mark.to),
            self.images.params.width
        );
        let y = profile.iter().map(|q| q.value).collect();
        let columns = vec![x, column(1, "Value", Designation::Y, y)];
        self.add_table(columns, &format!("Profile of {from}"), Some(PlotKind::Line));
    }

    /// The folder new windows go to: the one on show, or the root when that is the fits'.
    fn result_folder(&self) -> Option<(Vec<usize>, usize)> {
        let mut folder = self.folder.clone();
        if let Some(i) = self.fits.folder
            && folder.first() == Some(&i)
        {
            folder.clear();
        }
        let mut f = &self.project.root;
        for &i in &folder {
            f = f.folders.get(i)?;
        }
        Some((folder, f.windows.len()))
    }

    fn free_matrix_name(&self) -> String {
        let taken: Vec<String> = self
            .project
            .root
            .all_windows()
            .iter()
            .map(|w| w.name().to_ascii_lowercase())
            .collect();
        (1..)
            .map(|n| format!("MBook{n}"))
            .find(|n| !taken.contains(&n.to_ascii_lowercase()))
            .expect("an unused name exists")
    }

    /// Adds a matrix window with `sheets` as one undo step, and shows it beside its source.
    pub(crate) fn add_matrix(
        &mut self,
        sheets: Vec<(String, Image)>,
        label: &str,
    ) -> Option<WindowId> {
        let (folder, index) = self.result_folder()?;
        let name = self.free_matrix_name();
        let id = self.project.next_window_id();
        let book = MatrixBook {
            id,
            name: name.clone(),
            label: label.into(),
            sheets: sheets.into_iter().map(|(n, i)| sheet_of(&n, i)).collect(),
        };
        let change = GraphChange {
            folder,
            index,
            books: Vec::new(),
            graphs: Vec::new(),
            matrices: vec![book],
            rescale: None,
        };
        self.run_add(change, format!("Add {name}"));
        let kept = match self.matrix_home_refusal(&name) {
            None => "Save writes it into the file",
            Some(_) if crate::platform::WEB || self.save_path().is_none() => {
                "kept for this session"
            }
            Some(_) => "Save keeps it beside the file, not in it",
        };
        self.flash = Some(format!("{name}: {label} ({kept})"));
        Some(id)
    }

    /// Adds a workbook of `columns`, with a graph of its first two when `graph` says which.
    fn add_table(&mut self, columns: Vec<Column>, label: &str, graph: Option<PlotKind>) {
        let Some((folder, index)) = self.result_folder() else {
            return;
        };
        let id = self.project.next_window_id();
        let name = self.free_book_name();
        let sheet = "Sheet1";
        let mut graphs = Vec::new();
        if let Some(kind) = graph
            && let Ok(plan) = newgraph::plan(&columns, 0..2)
        {
            let src = newgraph::Source {
                book: &name,
                book_id: id,
                sheet,
                columns: &columns,
            };
            let mut g = newgraph::build(&src, &plan, kind, &newgraph::unique_name(&self.project));
            g.id = WindowId(id.0 + 1);
            g.label = label.into();
            graphs.push(g);
        }
        let change = GraphChange {
            folder,
            index,
            books: vec![Workbook {
                id,
                name: name.clone(),
                label: label.into(),
                sheets: vec![Worksheet {
                    name: sheet.into(),
                    columns,
                }],
            }],
            graphs,
            matrices: Vec::new(),
            rescale: None,
        };
        self.run_add(change, format!("Add {label}"));
        self.flash = Some(format!("Added {label} as {name}"));
    }

    fn run_add(&mut self, change: GraphChange, label: String) {
        let cmd = Command {
            label,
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
    }
}

fn sd(v: f64) -> String {
    if is_missing(v) { "--".into() } else { num(v) }
}

/// A small plot in the panel: a line, or bars. A point without a value breaks the line.
fn plot(p: &mut Painter<'_>, b: Rect, points: &[(f64, f64)], bars: bool) {
    let th = p.th;
    p.round(b, 4.0, Some(th.field), Some(th.line));
    let good = || points.iter().filter(|q| present(q.1) && q.0.is_finite());
    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(x, y) in good() {
        (x0, x1) = (x0.min(x), x1.max(x));
        (y0, y1) = (y0.min(y), y1.max(y));
    }
    if x0 > x1 {
        return;
    }
    if bars {
        y0 = 0.0;
    }
    let mut inner = paint::inset(b, 5.0);
    if !bars {
        // Room for the largest value above the curve and the smallest below it.
        inner.y += 11.0;
        inner.height -= 22.0;
    }
    let sx = |x: f64| inner.x + if x1 > x0 { (x - x0) / (x1 - x0) } else { 0.5 } * inner.width;
    let sy = |y: f64| {
        inner.y + inner.height - if y1 > y0 { (y - y0) / (y1 - y0) } else { 0.5 } * inner.height
    };
    let mut path = Vec::new();
    let mut pen = false;
    let w = inner.width / points.len().max(1) as f64;
    for &(x, y) in points {
        if !present(y) {
            pen = false;
            continue;
        }
        let q = Point { x: sx(x), y: sy(y) };
        if bars {
            let at = sx(x);
            path.extend(paint::rect_path(rect(
                at - w * 0.4,
                q.y,
                w * 0.8,
                (inner.y + inner.height - q.y).max(0.0),
            )));
        } else if pen {
            path.push(PathCommand::LineTo(q));
        } else {
            path.push(PathCommand::MoveTo(q));
            pen = true;
        }
    }
    if bars {
        p.path(path, Some(th.accent), None);
    } else {
        p.path(path, None, Some(stroke(th.accent, 1.2)));
        p.text(
            b.x + 7.0,
            b.y + 10.0,
            &num(y1),
            10.0,
            false,
            th.muted,
            HAlign::Left,
        );
        p.text(
            b.x + 7.0,
            b.y + b.height - 9.0,
            &crate::imageview::label(y0, y1 - y0),
            10.0,
            false,
            th.muted,
            HAlign::Left,
        );
    }
}
