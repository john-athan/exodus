//! File > Import... (Cmd-I) and files dropped on the window: the sheet drawn over the window
//! that previews the first rows of a file as they will land, with every guess (encoding,
//! delimiter, decimal separator, header lines, the type of each column) shown and open to a
//! click, and what happens after: the new workbook, sheet or columns. The reading is
//! `exodus-import`; `docs/mac-app.md` ("Import") describes the sheet.
//!
//! Imported workbooks and sheets are not written into the Origin file: the writer edits the
//! windows a file holds and cannot create one. Save says so, naming each, and closing asks
//! first ([`ImportState::unsaved`]). Columns appended to a sheet the file holds are an ordinary
//! undoable edit that Save writes.

use crate::paint::{Painter, sans, with_alpha};
use crate::platform::{Event, MouseButton, Redraw};
use crate::reimport::{Ctx, Origin};
use crate::rows::{self, Kind};
use crate::save::Refused;
use crate::sheetedit::{self, Op};
use crate::textedit::{KEY_ENTER, KEY_ESC, KEY_RETURN};
use crate::view::Viewer;
use exodus_import::{
    ColType, Decimal, Delimiter, Encoding, HeaderRole, Limit, Loaded, Settings, Shown, Table,
};
use exodus_model::{Cell, ColumnData, Folder, Project, Window, WindowId, Workbook, Worksheet};
use exodus_scene::{Color, HAlign, Point, Rect, TextMetrics};
use std::path::{Path, PathBuf};

const LINE: f64 = 17.0;
const CHIP_H: f64 = 24.0;
const ROW_H: f64 = 18.0;
const GUTTER: f64 = 92.0;
/// The most files one import takes in one go.
pub const MAX_FILES: usize = 500;

/// Where the imported data goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    NewBook,
    NewSheet,
    Append,
}

/// A table to append: its file, its number in it, its name and the table.
type AppendTable<'a> = (&'a PathBuf, usize, &'a str, &'a Table);

/// With several files: one workbook each, or one sheet each in one workbook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Multi {
    BookPerFile,
    SheetPerFile,
}

/// What a click on the sheet sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Enc(Encoding),
    Delim(Delimiter),
    Dec(Decimal),
    Comments,
    Headers(i32),
    Role(usize),
    Type(usize),
    Dest(Dest),
    Multi(Multi),
    File(usize),
    Sheet(usize),
    Cancel,
    Import,
}

/// The open sheet.
pub struct ImportSheet {
    pub files: Vec<PathBuf>,
    pub settings: Settings,
    /// The file and (of a workbook) the sheet the table shows.
    pub shown: usize,
    pub sheet: usize,
    pub loaded: Result<Loaded, String>,
    /// First data row shown.
    pub scroll: usize,
}

/// What an import made that the Origin file does not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    Book {
        id: WindowId,
        source: String,
    },
    Sheet {
        id: WindowId,
        sheet: String,
        source: String,
    },
    Dates {
        id: WindowId,
        sheet: String,
        column: String,
        source: String,
    },
}

#[derive(Default)]
pub struct ImportState {
    pub open: Option<ImportSheet>,
    pub made: Vec<Made>,
    /// The last choices, kept for the next import.
    pub dest: Option<Dest>,
    pub multi: Option<Multi>,
    /// The files imported sheets remember, to be offered again when they change.
    pub links: Vec<crate::reimport::Link>,
    /// When the files were last looked at, on the window's clock.
    pub checked: Option<f64>,
}

const DATES_WHY: &str = "the file writer cannot store a column's date format yet: the dates would come back as plain day numbers";

impl ImportState {
    /// Whether an import made something Save writes without what the import set on it (the
    /// date format of a column).
    pub fn has_unsaved(&self, p: &Project) -> bool {
        !self.unsaved(p).is_empty()
    }

    /// Everything an import made that Save cannot write, each with its reason.
    pub fn unsaved(&self, p: &Project) -> Vec<Refused> {
        let name = |id: WindowId| p.root.window(id).map(|w| w.name().to_string());
        let mut out = Vec::new();
        for m in &self.made {
            match m {
                // A new workbook or sheet is written (`ProjectEdit::add_workbook`).
                Made::Book { .. } | Made::Sheet { .. } => {}
                Made::Dates {
                    id,
                    sheet,
                    column,
                    source,
                } => {
                    let there = matches!(p.root.window(*id), Some(Window::Workbook(b))
                        if b.sheets.iter().any(|s| s.name == *sheet && s.columns.iter().any(|c| c.name == *column)));
                    if let (true, Some(n)) = (there, name(*id)) {
                        out.push(Refused {
                            subject: format!("Column {column} in {n}, {sheet}"),
                            change: format!("date column imported from {source}"),
                            why: DATES_WHY.into(),
                        });
                    }
                }
            }
        }
        out
    }
}

// -- layout ---------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Text,
    Muted,
    Warn,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    /// The file's own guess, in force.
    Guess,
    /// Set by the person.
    Set,
    Off,
}

enum Paint {
    Text {
        x: f64,
        y: f64,
        s: String,
        size: f64,
        bold: bool,
        tone: Tone,
        align: HAlign,
    },
    Chip {
        r: Rect,
        s: String,
        look: Look,
        size: f64,
    },
    Line {
        x0: f64,
        x1: f64,
        y: f64,
    },
}

pub struct ImportGeom {
    pub panel: Rect,
    paints: Vec<Paint>,
    pub hits: Vec<(Chip, Rect)>,
    /// Data rows the table has room for.
    pub rows_fit: usize,
}

fn inside(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}

pub(crate) fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn shown_text(c: Shown<'_>) -> (String, bool) {
    match c {
        Shown::Empty => (String::new(), false),
        Shown::Missing => ("--".into(), false),
        Shown::Number(x) => (crate::numfmt::value(x), true),
        Shown::Date(x) => (
            exodus_import::value::format_day(x).unwrap_or_else(|| crate::numfmt::value(x)),
            false,
        ),
        Shown::Text(s) => (s.chars().take(60).collect(), false),
    }
}

impl Viewer {
    pub fn import_open(&self) -> bool {
        self.import.open.is_some()
    }

    /// The workbook sheet the focused pane or the cell selection is in: tree row and sheet.
    pub fn import_target(&self) -> Option<(usize, usize)> {
        if let Some((b, s, _)) = self.cells_sel() {
            return Some((b, s));
        }
        let row = self.ws.focused().current()?;
        (self.rows.get(row)?.kind == Kind::Workbook).then(|| (row, self.sheet_for(row)))
    }

    /// File > Import... or files dropped: opens the sheet on these files (those it can read).
    pub fn open_import(&mut self, paths: Vec<PathBuf>) {
        let total = paths.len();
        let mut files: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| exodus_import::kind_of(p).is_some())
            .collect();
        if files.is_empty() {
            self.flash = Some(
                "Nothing to import: Exodus imports .csv, .tsv, .txt, .dat, .xls and .xlsx files"
                    .into(),
            );
            return;
        }
        if files.len() > MAX_FILES {
            files.truncate(MAX_FILES);
            self.flash = Some(format!(
                "Only the first {MAX_FILES} of {total} files are imported at once"
            ));
        }
        let mut sheet = ImportSheet {
            files,
            settings: Settings::default(),
            shown: 0,
            sheet: 0,
            loaded: Err(String::new()),
            scroll: 0,
        };
        sheet.reload();
        self.import.open = Some(sheet);
    }

    fn import_dest(&self) -> Dest {
        let want = self.import.dest.unwrap_or(Dest::NewBook);
        if want != Dest::NewBook && self.import_target().is_none() {
            Dest::NewBook
        } else {
            want
        }
    }

    fn import_multi(&self) -> Multi {
        self.import.multi.unwrap_or(Multi::BookPerFile)
    }

    pub fn import_geom(&self) -> Option<ImportGeom> {
        let sheet = self.import.open.as_ref()?;
        let c = self.chrome();
        let top = c.title.y + c.title.height;
        let ui = self.ui;
        let tw = |s: &str, size: f64, bold: bool| ui.width(&sans(s, size, bold, Color::BLACK));
        let w = (self.size.width - 48.0).clamp(480.0, 1040.0);
        let h = (self.size.height - top - 22.0).clamp(300.0, 680.0);
        let x0 = ((self.size.width - w) / 2.0).max(0.0);
        let panel = Rect {
            x: x0,
            y: top,
            width: w,
            height: h,
        };
        let mut paints = Vec::new();
        let mut hits = Vec::new();
        let left = x0 + 22.0;
        let right = x0 + w - 22.0;
        let mut y = top + 16.0;

        // Title.
        let many = sheet.files.len() > 1;
        paints.push(Paint::Text {
            x: left,
            y: y + LINE / 2.0,
            s: "Import".into(),
            size: 13.0,
            bold: true,
            tone: Tone::Text,
            align: HAlign::Left,
        });
        let name = file_name(&sheet.files[sheet.shown.min(sheet.files.len() - 1)]);
        let sub = if many {
            format!("{name}  and {} more", sheet.files.len() - 1)
        } else {
            name
        };
        paints.push(Paint::Text {
            x: left + 64.0,
            y: y + LINE / 2.0,
            s: sub,
            size: 12.0,
            bold: false,
            tone: Tone::Muted,
            align: HAlign::Left,
        });
        y += LINE + 10.0;

        let chip_row = |paints: &mut Vec<Paint>,
                        hits: &mut Vec<(Chip, Rect)>,
                        y: f64,
                        cap: &str,
                        items: Vec<(Chip, String, Look)>| {
            paints.push(Paint::Text {
                x: left,
                y: y + CHIP_H / 2.0,
                s: cap.into(),
                size: 12.0,
                bold: false,
                tone: Tone::Muted,
                align: HAlign::Left,
            });
            let mut x = left + 104.0;
            for (chip, s, look) in items {
                let wd = (tw(&s, 12.0, false) + 20.0).max(46.0);
                if x + wd > right {
                    break;
                }
                let r = Rect {
                    x,
                    y,
                    width: wd,
                    height: CHIP_H,
                };
                paints.push(Paint::Chip {
                    r,
                    s,
                    look,
                    size: 12.0,
                });
                hits.push((chip, r));
                x += wd + 6.0;
            }
        };

        let loaded = sheet.loaded.as_ref().ok();
        let table: Option<&Table> = loaded.and_then(|l| {
            l.tables
                .get(sheet.sheet.min(l.tables.len().saturating_sub(1)))
                .map(|t| &t.1)
        });
        let resolved = table.and_then(|t| t.resolved.as_ref());
        let look = |on: bool, auto: bool| match (on, auto) {
            (false, _) => Look::Plain,
            (true, true) => Look::Guess,
            (true, false) => Look::Set,
        };
        if let Some(r) = resolved {
            chip_row(
                &mut paints,
                &mut hits,
                y,
                "Encoding",
                Encoding::ALL
                    .iter()
                    .map(|&e| {
                        (
                            Chip::Enc(e),
                            e.label().to_string(),
                            look(r.encoding == e, r.encoding_auto),
                        )
                    })
                    .collect(),
            );
            y += CHIP_H + 6.0;
            chip_row(
                &mut paints,
                &mut hits,
                y,
                "Delimiter",
                Delimiter::ALL
                    .iter()
                    .map(|&d| {
                        (
                            Chip::Delim(d),
                            d.label().to_string(),
                            look(r.delimiter == d, r.delimiter_auto),
                        )
                    })
                    .collect(),
            );
            y += CHIP_H + 6.0;
            let mut items: Vec<(Chip, String, Look)> = [
                (Decimal::Point, "Point  1.5"),
                (Decimal::Comma, "Comma  1,5"),
            ]
            .iter()
            .map(|&(d, s)| {
                (
                    Chip::Dec(d),
                    s.to_string(),
                    look(r.decimal == d, r.decimal_auto),
                )
            })
            .collect();
            items.push((
                Chip::Comments,
                "Skip # lines".into(),
                if r.skip_comments {
                    Look::Set
                } else {
                    Look::Plain
                },
            ));
            chip_row(&mut paints, &mut hits, y, "Decimal", items);
            y += CHIP_H + 6.0;
            let n = r.header_lines;
            chip_row(
                &mut paints,
                &mut hits,
                y,
                "Header lines",
                vec![
                    (Chip::Headers(-1), "\u{2212}".into(), Look::Plain),
                    (Chip::Headers(0), format!("{n}"), look(true, r.header_auto)),
                    (Chip::Headers(1), "+".into(), Look::Plain),
                ],
            );
            paints.push(Paint::Text {
                x: left + 104.0 + 3.0 * 52.0 + 8.0,
                y: y + CHIP_H / 2.0,
                s: "click a line's role in the table to change it".into(),
                size: 11.0,
                bold: false,
                tone: Tone::Muted,
                align: HAlign::Left,
            });
            y += CHIP_H + 6.0;
        } else if let Some(l) = loaded
            && l.tables.len() > 1
        {
            chip_row(
                &mut paints,
                &mut hits,
                y,
                "Sheet shown",
                l.tables
                    .iter()
                    .enumerate()
                    .map(|(i, (n, _))| {
                        (
                            Chip::Sheet(i),
                            n.clone(),
                            if i == sheet.sheet {
                                Look::Guess
                            } else {
                                Look::Plain
                            },
                        )
                    })
                    .collect(),
            );
            y += CHIP_H + 6.0;
        }
        if many {
            let mut items: Vec<(Chip, String, Look)> = sheet
                .files
                .iter()
                .enumerate()
                .take(6)
                .map(|(i, p)| {
                    (
                        Chip::File(i),
                        file_name(p),
                        if i == sheet.shown {
                            Look::Guess
                        } else {
                            Look::Plain
                        },
                    )
                })
                .collect();
            if sheet.files.len() > 6 {
                items.push((
                    Chip::File(sheet.shown),
                    format!("+{} more", sheet.files.len() - 6),
                    Look::Off,
                ));
            }
            chip_row(&mut paints, &mut hits, y, "Preview of", items);
            y += CHIP_H + 6.0;
        }
        let dest = self.import_dest();
        let can = self.import_target().is_some();
        let dl = |d: Dest, on: bool| {
            if d != Dest::NewBook && !can {
                Look::Off
            } else if on {
                Look::Set
            } else {
                Look::Plain
            }
        };
        chip_row(
            &mut paints,
            &mut hits,
            y,
            "Import into",
            vec![
                (
                    Chip::Dest(Dest::NewBook),
                    "New workbook".into(),
                    dl(Dest::NewBook, dest == Dest::NewBook),
                ),
                (
                    Chip::Dest(Dest::NewSheet),
                    "New sheet of the focused book".into(),
                    dl(Dest::NewSheet, dest == Dest::NewSheet),
                ),
                (
                    Chip::Dest(Dest::Append),
                    "Append to the focused sheet".into(),
                    dl(Dest::Append, dest == Dest::Append),
                ),
            ],
        );
        y += CHIP_H + 6.0;
        if many {
            let m = self.import_multi();
            chip_row(
                &mut paints,
                &mut hits,
                y,
                "Several files",
                vec![
                    (
                        Chip::Multi(Multi::BookPerFile),
                        "One workbook per file".into(),
                        if m == Multi::BookPerFile {
                            Look::Set
                        } else {
                            Look::Plain
                        },
                    ),
                    (
                        Chip::Multi(Multi::SheetPerFile),
                        "One sheet per file in one workbook".into(),
                        if m == Multi::SheetPerFile {
                            Look::Set
                        } else {
                            Look::Plain
                        },
                    ),
                ],
            );
            y += CHIP_H + 6.0;
        }
        y += 4.0;

        // The buttons and the notes under the table.
        let by = top + h - 16.0 - 28.0;
        let notes_h = 3.0 * 15.0 + 6.0;
        let table_bottom = by - notes_h - 6.0;

        // The table.
        paints.push(Paint::Line {
            x0: left,
            x1: right,
            y,
        });
        y += 6.0;
        let mut rows_fit = 0;
        match (&sheet.loaded, table) {
            (Err(e), _) => {
                let mut yy = y + 10.0;
                for l in crate::paint::wrap_width(
                    &format!("This file cannot be imported: {e}"),
                    right - left,
                    &|t| tw(t, 12.0, false),
                ) {
                    paints.push(Paint::Text {
                        x: left,
                        y: yy,
                        s: l,
                        size: 12.0,
                        bold: false,
                        tone: Tone::Warn,
                        align: HAlign::Left,
                    });
                    yy += 16.0;
                }
            }
            (_, Some(t)) => {
                let roles = t.roles();
                // Column widths from what the preview shows.
                let n_head = t.header.len();
                let head_space = n_head as f64 * ROW_H;
                let data_top = y + 20.0 + 22.0 + head_space + 4.0;
                rows_fit = (((table_bottom - data_top) / ROW_H).floor().max(1.0)) as usize;
                let shown_rows = rows_fit.min(t.rows.saturating_sub(sheet.scroll));
                let mut x = left + GUTTER;
                let mut cols_shown = 0;
                for (ci, col) in t.columns.iter().enumerate() {
                    let mut wd = tw(&exodus_import::column_name(ci), 12.0, true)
                        .max(tw("Numeric", 11.0, false))
                        + 6.0;
                    for hl in &t.header {
                        wd = wd.max(tw(hl.get(ci).map_or("", String::as_str), 12.0, false));
                    }
                    for r in sheet.scroll..sheet.scroll + shown_rows {
                        wd = wd.max(tw(&shown_text(t.shown(r, ci)).0, 12.0, false));
                    }
                    let wd = (wd + 18.0).clamp(70.0, 190.0);
                    if x + wd > right {
                        break;
                    }
                    cols_shown += 1;
                    let numeric_right = matches!(col.ty, ColType::Numeric);
                    // Column name and type chip.
                    paints.push(Paint::Text {
                        x: x + wd / 2.0,
                        y: y + 9.0,
                        s: exodus_import::column_name(ci),
                        size: 12.0,
                        bold: true,
                        tone: Tone::Text,
                        align: HAlign::Center,
                    });
                    let cr = Rect {
                        x: x + 3.0,
                        y: y + 19.0,
                        width: wd - 6.0,
                        height: 20.0,
                    };
                    let label = if col.mixed {
                        "Mixed".to_string()
                    } else {
                        col.ty.label().to_string()
                    };
                    paints.push(Paint::Chip {
                        r: cr,
                        s: label,
                        look: if col.auto { Look::Guess } else { Look::Set },
                        size: 11.0,
                    });
                    hits.push((Chip::Type(ci), cr));
                    // Header lines, then the rows.
                    let mut yy = y + 20.0 + 22.0;
                    for hl in &t.header {
                        paints.push(Paint::Text {
                            x: x + 6.0,
                            y: yy + ROW_H / 2.0,
                            s: hl.get(ci).cloned().unwrap_or_default(),
                            size: 12.0,
                            bold: false,
                            tone: Tone::Muted,
                            align: HAlign::Left,
                        });
                        yy += ROW_H;
                    }
                    yy += 4.0;
                    for r in sheet.scroll..sheet.scroll + shown_rows {
                        let (s, num) = shown_text(t.shown(r, ci));
                        let missing = s == "--";
                        let (px, al) = if num || (numeric_right && missing) {
                            (x + wd - 8.0, HAlign::Right)
                        } else {
                            (x + 6.0, HAlign::Left)
                        };
                        paints.push(Paint::Text {
                            x: px,
                            y: yy + ROW_H / 2.0,
                            s,
                            size: 12.0,
                            bold: false,
                            tone: if missing { Tone::Muted } else { Tone::Text },
                            align: al,
                        });
                        yy += ROW_H;
                    }
                    x += wd;
                }
                // The gutter: the role of each header line, the row numbers.
                let mut yy = y + 20.0 + 22.0;
                for (i, role) in roles.iter().enumerate() {
                    let rr = Rect {
                        x: left,
                        y: yy + 1.0,
                        width: GUTTER - 8.0,
                        height: ROW_H - 2.0,
                    };
                    let auto = t.resolved.as_ref().is_none_or(|r| r.header_auto);
                    paints.push(Paint::Chip {
                        r: rr,
                        s: role.label().to_string(),
                        look: if auto { Look::Guess } else { Look::Set },
                        size: 10.0,
                    });
                    hits.push((Chip::Role(i), rr));
                    yy += ROW_H;
                }
                paints.push(Paint::Line {
                    x0: left,
                    x1: x.min(right),
                    y: yy + 2.0,
                });
                yy += 4.0;
                for r in sheet.scroll..sheet.scroll + shown_rows {
                    paints.push(Paint::Text {
                        x: left + GUTTER - 14.0,
                        y: yy + ROW_H / 2.0,
                        s: format!("{}", r + 1),
                        size: 11.0,
                        bold: false,
                        tone: Tone::Muted,
                        align: HAlign::Right,
                    });
                    yy += ROW_H;
                }
                if cols_shown < t.columns.len() {
                    paints.push(Paint::Text {
                        x: right,
                        y: y + 9.0,
                        s: format!("+{} more columns", t.columns.len() - cols_shown),
                        size: 11.0,
                        bold: false,
                        tone: Tone::Muted,
                        align: HAlign::Right,
                    });
                }
                let more = t.rows.saturating_sub(sheet.scroll + shown_rows);
                let tail = if t.truncated {
                    format!(
                        "{} rows read for this preview; the whole file is imported",
                        t.rows
                    )
                } else if more > 0 {
                    format!("{more} more rows (scroll)")
                } else {
                    format!("{} rows", t.rows)
                };
                paints.push(Paint::Text {
                    x: left + GUTTER,
                    y: table_bottom + 2.0,
                    s: tail,
                    size: 11.0,
                    bold: false,
                    tone: Tone::Muted,
                    align: HAlign::Left,
                });
            }
            _ => {}
        }

        // Notes: what the file gave that the person should know.
        let mut notes: Vec<String> = Vec::new();
        if let Ok(l) = &sheet.loaded {
            notes.extend(l.notes.iter().cloned());
            if let Some((_, t)) = l.tables.get(sheet.sheet) {
                notes.extend(
                    t.problems
                        .iter()
                        .filter(|p| !p.starts_with("only the first"))
                        .cloned(),
                );
            }
        }
        let mut ny = table_bottom + 14.0;
        for (i, n) in notes.iter().enumerate() {
            if i == 2 && notes.len() > 3 {
                paints.push(Paint::Text {
                    x: left,
                    y: ny + 7.0,
                    s: format!("and {} more notes", notes.len() - 2),
                    size: 11.0,
                    bold: false,
                    tone: Tone::Muted,
                    align: HAlign::Left,
                });
                break;
            }
            let s: String = crate::paint::wrap_width(n, right - left, &|t| tw(t, 11.0, false))
                .into_iter()
                .next()
                .unwrap_or_default();
            paints.push(Paint::Text {
                x: left,
                y: ny + 7.0,
                s,
                size: 11.0,
                bold: false,
                tone: Tone::Warn,
                align: HAlign::Left,
            });
            ny += 15.0;
        }

        // Buttons.
        let label = if many {
            format!("Import {} files", sheet.files.len())
        } else {
            "Import".to_string()
        };
        let bw = |t: &str| (tw(t, 13.0, false) + 28.0).max(84.0);
        let (iw, cw) = (bw(&label), bw("Cancel"));
        let ir = Rect {
            x: right - iw,
            y: by,
            width: iw,
            height: 28.0,
        };
        let cr = Rect {
            x: right - iw - 10.0 - cw,
            y: by,
            width: cw,
            height: 28.0,
        };
        let ok = sheet.loaded.is_ok();
        paints.push(Paint::Chip {
            r: cr,
            s: "Cancel".into(),
            look: Look::Plain,
            size: 13.0,
        });
        paints.push(Paint::Chip {
            r: ir,
            s: label,
            look: if ok { Look::Set } else { Look::Off },
            size: 13.0,
        });
        hits.push((Chip::Cancel, cr));
        if ok {
            hits.push((Chip::Import, ir));
        }
        paints.push(Paint::Text {
            x: left,
            y: by + 14.0,
            s: "Outlined: guessed from the file. Filled: set by you. Return imports, Esc cancels."
                .into(),
            size: 11.0,
            bold: false,
            tone: Tone::Muted,
            align: HAlign::Left,
        });
        Some(ImportGeom {
            panel,
            paints,
            hits,
            rows_fit,
        })
    }

    pub fn draw_import_sheet(&self, p: &mut Painter<'_>) {
        let Some(g) = self.import_geom() else {
            return;
        };
        let th = p.th;
        p.fill(
            Rect {
                x: 0.0,
                y: g.panel.y,
                width: self.size.width,
                height: (self.size.height - g.panel.y).max(0.0),
            },
            with_alpha(Color::BLACK, if th.text.r > 128 { 0.35 } else { 0.18 }),
        );
        p.shadow(g.panel);
        p.round(g.panel, 10.0, Some(th.side), Some(th.line));
        for item in &g.paints {
            match item {
                Paint::Text {
                    x,
                    y,
                    s,
                    size,
                    bold,
                    tone,
                    align,
                } => {
                    let c = match tone {
                        Tone::Text => th.text,
                        Tone::Muted => th.muted,
                        Tone::Warn => th.warn,
                    };
                    p.text(*x, *y, s, *size, *bold, c, *align);
                }
                Paint::Chip { r, s, look, size } => {
                    let (bg, fg, edge) = match look {
                        Look::Plain => (th.field, th.text, Some(th.line)),
                        Look::Guess => (th.field, th.text, Some(th.accent)),
                        Look::Set => (th.accent, th.on_accent, None),
                        Look::Off => (th.field, th.muted, Some(th.line)),
                    };
                    p.round(*r, 6.0, Some(bg), edge);
                    let shown = p.fit_run(sans(s, *size, false, fg), r.width - 8.0);
                    p.runs(
                        r.x + r.width / 2.0,
                        r.y + r.height / 2.0,
                        vec![shown],
                        HAlign::Center,
                    );
                }
                Paint::Line { x0, x1, y } => p.hline(*x0, *x1, *y, th.line),
            }
        }
    }

    /// While the sheet is open it takes every key and click; the window behind waits.
    pub fn import_sheet_event(&mut self, e: &Event) -> Option<Redraw> {
        self.import.open.as_ref()?;
        match e {
            Event::KeyDown { key, mods, .. } => {
                match *key {
                    KEY_RETURN | KEY_ENTER => self.press_import(Chip::Import),
                    KEY_ESC => self.press_import(Chip::Cancel),
                    _ if mods.cmd => {}
                    _ => {}
                }
                Some(Redraw::Yes)
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(g) = self.import_geom()
                    && let Some((c, _)) = g.hits.iter().find(|(_, r)| inside(*r, *pos))
                {
                    self.press_import(*c);
                }
                Some(Redraw::Yes)
            }
            Event::Scroll { dy, precise, .. } => {
                let rows = self.import_geom().map_or(10, |g| g.rows_fit);
                if let Some(s) = self.import.open.as_mut() {
                    let step = if *precise {
                        (*dy / ROW_H).round()
                    } else {
                        *dy * 3.0
                    };
                    let total = match &s.loaded {
                        Ok(l) => l.tables.get(s.sheet).map_or(0, |t| t.1.rows),
                        Err(_) => 0,
                    };
                    let max = total.saturating_sub(rows);
                    s.scroll = (s.scroll as f64 - step).clamp(0.0, max as f64) as usize;
                }
                Some(Redraw::Yes)
            }
            Event::Files(paths) => {
                let paths = paths.clone();
                self.open_import(paths);
                Some(Redraw::Yes)
            }
            Event::Resize(_)
            | Event::AppearanceChanged(_)
            | Event::ReduceMotionChanged(_)
            | Event::Activated => None,
            _ => Some(Redraw::No),
        }
    }

    /// One click on the sheet (also what a script's `importset` does).
    pub fn press_import(&mut self, chip: Chip) {
        let dest_ok = self.import_target().is_some();
        let Some(s) = self.import.open.as_mut() else {
            return;
        };
        let resolved = s
            .loaded
            .as_ref()
            .ok()
            .and_then(|l| l.tables.get(s.sheet))
            .and_then(|t| t.1.resolved.clone());
        match chip {
            Chip::Enc(e) => s.settings.encoding = toggled(s.settings.encoding, e),
            Chip::Delim(d) => s.settings.delimiter = toggled(s.settings.delimiter, d),
            Chip::Dec(d) => s.settings.decimal = toggled(s.settings.decimal, d),
            Chip::Comments => {
                let now = resolved.as_ref().is_some_and(|r| r.skip_comments);
                s.settings.skip_comments = Some(!now);
            }
            Chip::Headers(d) => {
                if let Some(r) = &resolved {
                    let n = (r.header_lines as i32 + d).clamp(0, 20) as usize;
                    s.settings.header_lines = Some(n);
                    let mut roles = r.roles.clone();
                    roles.resize(n, HeaderRole::Skip);
                    s.settings.roles = Some(roles);
                }
            }
            Chip::Role(i) => {
                let mut roles = resolved.map(|r| r.roles).unwrap_or_else(|| {
                    s.loaded
                        .as_ref()
                        .ok()
                        .and_then(|l| l.tables.get(s.sheet))
                        .map(|t| t.1.roles())
                        .unwrap_or_default()
                });
                if let Some(r) = roles.get_mut(i) {
                    *r = r.next();
                }
                s.settings.roles = Some(roles);
            }
            Chip::Type(c) => {
                if s.settings.types.len() <= c {
                    s.settings.types.resize(c + 1, None);
                }
                let shown = s
                    .loaded
                    .as_ref()
                    .ok()
                    .and_then(|l| l.tables.get(s.sheet))
                    .and_then(|t| t.1.columns.get(c))
                    .map_or(ColType::Text, |col| col.ty);
                s.settings.types[c] = Some(ColType::cycle(shown));
            }
            Chip::Dest(d) => {
                if d != Dest::NewBook && !dest_ok {
                    self.flash =
                        Some("Click a worksheet first: that is where the data is added".into());
                    return;
                }
                self.import.dest = Some(d);
                return;
            }
            Chip::Multi(m) => {
                self.import.multi = Some(m);
                return;
            }
            Chip::File(i) => {
                s.shown = i.min(s.files.len() - 1);
                s.sheet = 0;
            }
            Chip::Sheet(i) => {
                s.sheet = i;
                s.scroll = 0;
                return;
            }
            Chip::Cancel => {
                self.import.open = None;
                return;
            }
            Chip::Import => {
                if s.loaded.is_ok() {
                    self.run_import();
                }
                return;
            }
        }
        s.scroll = 0;
        s.reload();
    }

    /// Imports every file of the open sheet as its settings say, and closes the sheet.
    pub fn run_import(&mut self) {
        let Some(sheet) = self.import.open.take() else {
            return;
        };
        let mut problems: Vec<String> = Vec::new();
        let mut loaded: Vec<(PathBuf, Loaded)> = Vec::new();
        // A file's stamp is taken before it is read, so a change during the read is seen.
        let stamps: Vec<(PathBuf, Option<crate::reimport::Stamp>)> = sheet
            .files
            .iter()
            .map(|f| (f.clone(), crate::reimport::stamp_of(f)))
            .collect();
        let ctx = crate::reimport::Ctx {
            settings: &sheet.settings,
            stamps: &stamps,
        };
        for f in &sheet.files {
            match exodus_import::load(f, &sheet.settings, Limit::FULL) {
                Ok(l) => loaded.push((f.clone(), l)),
                Err(e) => problems.push(format!("{}: not imported: {e}", file_name(f))),
            }
        }
        for (f, l) in &loaded {
            problems.extend(l.notes.iter().map(|n| format!("{}: {n}", file_name(f))));
            for (name, t) in &l.tables {
                let tag = if l.tables.len() > 1 {
                    format!("{} ({name})", file_name(f))
                } else {
                    file_name(f)
                };
                problems.extend(t.problems.iter().map(|p| format!("{tag}: {p}")));
            }
        }
        let dest = self.import_dest();
        let multi = self.import_multi();
        if loaded.is_empty() {
            self.reader_warnings.extend(problems.clone());
            self.flash = Some(format!(
                "Nothing was imported: {}",
                problems
                    .first()
                    .map_or("no file could be read", String::as_str)
            ));
            return;
        }
        let made = match dest {
            Dest::Append => {
                let tables: Vec<AppendTable<'_>> = loaded
                    .iter()
                    .flat_map(|(f, l)| {
                        l.tables
                            .iter()
                            .enumerate()
                            .map(move |(i, t)| (f, i, t.0.as_str(), &t.1))
                    })
                    .collect();
                self.import_append(&tables, &ctx)
            }
            Dest::NewSheet => self.import_sheets(&loaded, true, &ctx),
            Dest::NewBook => match multi {
                Multi::SheetPerFile if loaded.len() > 1 => self.import_sheets(&loaded, false, &ctx),
                _ => {
                    let mut parts = Vec::new();
                    for (f, l) in &loaded {
                        parts.push(self.import_book(f, l, &ctx));
                    }
                    parts.join("; ")
                }
            },
        };
        self.reader_warnings.extend(problems.iter().cloned());
        let n = problems.len();
        self.flash = Some(if n == 0 {
            format!("Imported {made}")
        } else {
            format!(
                "Imported {made}; {} noted (W lists them)",
                crate::draw::plural(n, "problem", "problems")
            )
        });
        self.data_rev += 1;
    }

    // -- making the windows ----------------------------------------------------------------

    fn all_names(&self) -> Vec<String> {
        fn go(f: &Folder, out: &mut Vec<String>) {
            for w in &f.windows {
                out.push(w.name().to_ascii_lowercase());
            }
            for s in &f.folders {
                go(s, out);
            }
        }
        let mut out = Vec::new();
        go(&self.project.root, &mut out);
        out
    }

    fn free_book_name(&self) -> String {
        let taken = self.all_names();
        (1..)
            .map(|n| format!("Book{n}"))
            .find(|n| !taken.contains(&n.to_ascii_lowercase()))
            .expect("an unused name exists")
    }

    /// Adds `books` to the folder on show and brings the tree, the panes and the history up to
    /// date; the first new book opens in the focused pane.
    fn add_books(&mut self, books: Vec<Workbook>, folder_path: &[usize]) -> Vec<WindowId> {
        let old_rows = std::mem::take(&mut self.rows);
        let mut ids = Vec::new();
        {
            let mut f = &mut self.project.root;
            for &i in folder_path {
                if i < f.folders.len() {
                    f = &mut f.folders[i];
                }
            }
            for b in books {
                ids.push(b.id);
                f.windows.push(Window::Workbook(b));
            }
        }
        let new_rows = rows::flatten(&self.project);
        let index: std::collections::HashMap<(Vec<usize>, bool), usize> = new_rows
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.path.clone(), r.is_window), i))
            .collect();
        // Books go to the end of their folder's windows: no old window moves inside it, only
        // the rows of the folders below change number.
        let map = |r: usize| -> Option<usize> {
            let o = old_rows.get(r)?;
            index.get(&(o.path.clone(), o.is_window)).copied()
        };
        self.history.renumber(&mut |r| map(r).unwrap_or(r));
        self.renumber_rows(&map);
        self.rows = new_rows;
        if let Some(&first) = ids.first()
            && let Some(row) = self.row_of(first)
        {
            self.ws.open(row);
        }
        ids
    }

    fn import_book(&mut self, file: &Path, l: &Loaded, ctx: &Ctx<'_>) -> String {
        let id = self.project.next_window_id();
        let source = file_name(file);
        let stem = file
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let mut sheets: Vec<Worksheet> = Vec::new();
        let mut dates: Vec<(String, String)> = Vec::new();
        for (name, t) in &l.tables {
            let base = if l.tables.len() == 1 {
                exodus_import::sheet_name_of(&stem)
            } else {
                exodus_import::sheet_name_of(name)
            };
            let sname = unique(&base, sheets.iter().map(|s| s.name.as_str()));
            let (ws, d) = t.worksheet(&sname, &t.roles());
            dates.extend(d.into_iter().map(|c| (sname.clone(), c)));
            sheets.push(ws);
        }
        let name = self.free_book_name();
        let book_sheets = sheets.clone();
        let book = Workbook {
            id,
            name: name.clone(),
            label: source.clone(),
            sheets,
        };
        let rows: usize = l.tables.iter().map(|t| t.1.rows).sum();
        let folder = self.folder.clone();
        self.add_books(vec![book], &folder);
        for (s, c) in dates {
            self.date_cols.insert((id, s.clone(), c.clone()));
            self.import.made.push(Made::Dates {
                id,
                sheet: s,
                column: c,
                source: source.clone(),
            });
        }
        self.import.made.push(Made::Book {
            id,
            source: source.clone(),
        });
        for (i, ((tname, _), ws)) in l.tables.iter().zip(&book_sheets).enumerate() {
            self.remember(
                ctx,
                Origin {
                    book: id,
                    sheet: &ws.name,
                    dest: Dest::NewBook,
                    file,
                    table: i,
                    table_name: tname,
                    columns: ws.columns.iter().map(|c| c.name.clone()).collect(),
                },
            );
        }
        format!("{source} as {name} ({} rows)", rows)
    }

    /// Sheets into the focused book (`into_focused`), or one new book holding a sheet per file.
    fn import_sheets(
        &mut self,
        loaded: &[(PathBuf, Loaded)],
        into_focused: bool,
        ctx: &Ctx<'_>,
    ) -> String {
        let source = if loaded.len() == 1 {
            file_name(&loaded[0].0)
        } else {
            format!("{} files", loaded.len())
        };
        let mut made = Vec::new();
        let (id, existing): (WindowId, Vec<String>) = if into_focused {
            let Some((row, _)) = self.import_target() else {
                return "nothing: no book is focused".into();
            };
            match self.window(row) {
                Some(Window::Workbook(b)) => {
                    (b.id, b.sheets.iter().map(|s| s.name.clone()).collect())
                }
                _ => return "nothing: no book is focused".into(),
            }
        } else {
            (self.project.next_window_id(), Vec::new())
        };
        let mut names: Vec<String> = existing;
        let mut sheets: Vec<(Worksheet, Vec<String>)> = Vec::new();
        // Where each sheet came from: its file and the table of it.
        let mut origins: Vec<(&Path, usize, &str)> = Vec::new();
        for (f, l) in loaded {
            let stem = f
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            for (ti, (name, t)) in l.tables.iter().enumerate() {
                origins.push((f.as_path(), ti, name.as_str()));
                let base = if l.tables.len() == 1 {
                    exodus_import::sheet_name_of(&stem)
                } else {
                    exodus_import::sheet_name_of(&format!("{stem} {name}"))
                };
                let sname = unique(&base, names.iter().map(String::as_str));
                names.push(sname.clone());
                sheets.push(t.worksheet(&sname, &t.roles()));
                made.push((sname, file_name(f)));
            }
        }
        let rows: usize = loaded
            .iter()
            .flat_map(|(_, l)| l.tables.iter())
            .map(|t| t.1.rows)
            .sum();
        if into_focused {
            let Some(Window::Workbook(b)) = self.project.root.window_mut(id) else {
                return "nothing".into();
            };
            for (ws, _) in &sheets {
                b.sheets.push(ws.clone());
            }
            let n = b.name.clone();
            if let Some(row) = self.row_of(id) {
                self.sheet_changed(row);
            }
            for ((ws, dates), (sname, src)) in sheets.iter().zip(&made) {
                for c in dates {
                    self.date_cols.insert((id, ws.name.clone(), c.clone()));
                    self.import.made.push(Made::Dates {
                        id,
                        sheet: ws.name.clone(),
                        column: c.clone(),
                        source: src.clone(),
                    });
                }
                self.import.made.push(Made::Sheet {
                    id,
                    sheet: sname.clone(),
                    source: src.clone(),
                });
            }
            self.remember_sheets(ctx, id, Dest::NewSheet, &sheets, &origins);
            format!(
                "{source} as {} new sheets of {n} ({rows} rows)",
                sheets.len()
            )
        } else {
            let name = self.free_book_name();
            let book = Workbook {
                id,
                name: name.clone(),
                label: source.clone(),
                sheets: sheets.iter().map(|(w, _)| w.clone()).collect(),
            };
            let folder = self.folder.clone();
            self.add_books(vec![book], &folder);
            for (ws, dates) in &sheets {
                for c in dates {
                    self.date_cols.insert((id, ws.name.clone(), c.clone()));
                    self.import.made.push(Made::Dates {
                        id,
                        sheet: ws.name.clone(),
                        column: c.clone(),
                        source: source.clone(),
                    });
                }
            }
            self.import.made.push(Made::Book {
                id,
                source: source.clone(),
            });
            self.remember_sheets(ctx, id, Dest::NewBook, &sheets, &origins);
            format!("{source} as {name}, a sheet each ({rows} rows)")
        }
    }

    /// Columns after the last of the focused sheet, as one undoable edit the file can hold.
    fn import_append(&mut self, tables: &[AppendTable<'_>], ctx: &Ctx<'_>) -> String {
        let Some((row, sheet)) = self.import_target() else {
            return "nothing: no sheet is focused".into();
        };
        let numeric = self.new_column_numeric(row, sheet);
        let Some(ws) = self.worksheet(row, sheet) else {
            return "nothing: no sheet is focused".into();
        };
        let mut taken = self.taken_names(row, sheet);
        let mut at = ws.columns.len();
        let (id, sname) = (self.window_id(row), ws.name.clone());
        let mut ops: Vec<Op> = Vec::new();
        let mut dates: Vec<(String, String)> = Vec::new();
        // The names each table's columns got, to remember them.
        let mut made_names: Vec<Vec<String>> = Vec::new();
        for (f, _, _, t) in tables {
            let (w, d) = t.worksheet("", &t.roles());
            let mut names = Vec::new();
            for mut c in w.columns {
                let name = sheetedit::next_name(&taken);
                taken.insert(name.clone());
                names.push(name.clone());
                if d.contains(&c.name) {
                    dates.push((name.clone(), file_name(f)));
                }
                c.name = name;
                // Where the file stores numbers as Text & Numeric, the new column is that
                // here too, so the window shows what a save and a reopen give.
                if !numeric && let ColumnData::Numeric(v) = &c.data {
                    c.data = ColumnData::Mixed(v.iter().map(|&x| Cell::Number(x)).collect());
                }
                // The first column of a table is X in a new book; beside others it is Y.
                c.designation = exodus_model::Designation::Y;
                ops.push(Op::InsertColumn { at, column: c });
                at += 1;
            }
            made_names.push(names);
        }
        let n = ops.len();
        let label = format!("Import {}", crate::draw::plural(n, "column", "columns"));
        if !self.run_sheet(row, sheet, ops, &label) {
            return "nothing: the sheet refused the columns".into();
        }
        for (c, src) in dates {
            self.date_cols.insert((id, sname.clone(), c.clone()));
            self.import.made.push(Made::Dates {
                id,
                sheet: sname.clone(),
                column: c,
                source: src,
            });
        }
        for ((f, ti, tname, _), columns) in tables.iter().zip(made_names) {
            self.remember(
                ctx,
                Origin {
                    book: id,
                    sheet: &sname,
                    dest: Dest::Append,
                    file: f,
                    table: *ti,
                    table_name: tname,
                    columns,
                },
            );
        }
        let first = at - n;
        self.select_cells(row, sheet, crate::gridsel::GridSel::columns(first, at - 1));
        format!(
            "{} appended to {}",
            crate::draw::plural(n, "column", "columns"),
            self.sheet_name(row, sheet)
        )
    }

    /// Remembers each of `sheets` (just made in book `id`) with the file and table it came from.
    fn remember_sheets(
        &mut self,
        ctx: &Ctx<'_>,
        id: WindowId,
        dest: Dest,
        sheets: &[(Worksheet, Vec<String>)],
        origins: &[(&Path, usize, &str)],
    ) {
        for ((ws, _), (file, table, table_name)) in sheets.iter().zip(origins) {
            self.remember(
                ctx,
                Origin {
                    book: id,
                    sheet: &ws.name,
                    dest,
                    file,
                    table: *table,
                    table_name,
                    columns: ws.columns.iter().map(|c| c.name.clone()).collect(),
                },
            );
        }
    }

    /// The preview's state as text, for scripts: what was guessed and what the table holds.
    pub fn import_info(&self) -> String {
        let Some(s) = self.import.open.as_ref() else {
            return "import: closed".into();
        };
        let mut out = String::new();
        out.push_str(&format!(
            "import: {} files, previewing {}\n",
            s.files.len(),
            file_name(&s.files[s.shown])
        ));
        match &s.loaded {
            Err(e) => out.push_str(&format!("import error: {e}\n")),
            Ok(l) => {
                let Some((name, t)) = l.tables.get(s.sheet) else {
                    return out;
                };
                out.push_str(&format!(
                    "import sheet: {name}, {} rows, {} columns\n",
                    t.rows,
                    t.columns.len()
                ));
                if let Some(r) = &t.resolved {
                    out.push_str(&format!(
                        "import guess: encoding {} delimiter {} decimal {} headers {} comments {}\n",
                        r.encoding.label(),
                        r.delimiter.label(),
                        if r.decimal == Decimal::Comma { "Comma" } else { "Point" },
                        r.header_lines,
                        r.skip_comments
                    ));
                    out.push_str(&format!(
                        "import roles: {}\n",
                        r.roles
                            .iter()
                            .map(|r| r.label())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                for (i, c) in t.columns.iter().enumerate() {
                    let (long, units, _) = t.labels(&t.roles(), i);
                    out.push_str(&format!(
                        "import column {}: {}{} \"{long}\" \"{units}\"\n",
                        exodus_import::column_name(i),
                        c.ty.label(),
                        if c.mixed { " (mixed)" } else { "" }
                    ));
                }
                for p in &t.problems {
                    out.push_str(&format!("import note: {p}\n"));
                }
                for n in &l.notes {
                    out.push_str(&format!("import note: {n}\n"));
                }
            }
        }
        out
    }
}

impl ImportSheet {
    fn reload(&mut self) {
        let f = &self.files[self.shown.min(self.files.len() - 1)];
        self.loaded = exodus_import::load(f, &self.settings, Limit::PREVIEW);
        if let Ok(l) = &self.loaded
            && self.sheet >= l.tables.len()
        {
            self.sheet = 0;
        }
    }
}

/// A setting clicked: set to `v`, or back to the guess when it was `v` already.
fn toggled<T: PartialEq + Copy>(cur: Option<T>, v: T) -> Option<T> {
    if cur == Some(v) { None } else { Some(v) }
}

/// `base`, or `base 2`, `base 3`, until no name in `taken` is it (names compare without case).
fn unique<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let t = |n: &str| taken.clone().any(|x| x.eq_ignore_ascii_case(n));
    if !t(base) {
        return base.to_string();
    }
    (2..)
        .map(|k| format!("{base} {k}"))
        .find(|n| !t(n))
        .expect("an unused name exists")
}

/// The index of the column a letter names (`A` is 0, `AA` is 26).
pub fn column_index(letters: &str) -> Option<usize> {
    if letters.is_empty() || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(
        letters
            .bytes()
            .fold(0usize, |a, b| a * 26 + usize::from(b - b'A') + 1)
            - 1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_unique_without_case() {
        let taken = ["Data", "data 2"];
        assert_eq!(unique("Data", taken.iter().copied()), "Data 3");
        assert_eq!(unique("Other", taken.iter().copied()), "Other");
    }
}
