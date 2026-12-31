//! Changes of the project's structure: names, folders, notes, deletion and duplication
//! (`docs/format/tree-edit.md`).
//!
//! One call takes a file's bytes and one [`TreeEdit`], and returns the bytes of the changed
//! file. It is read back before it is returned: every record must be the record the edit
//! intends, and the project the reader returns must be the old project with the edit applied to
//! it. What cannot be done that way is refused, with the reason.

use super::newwin::{julian_now, rename_lgs};
use super::*;
use crate::encode;
use crate::opju_tree::Tree;
use crate::records::{FolderRec, LeafRec, NoteRec};
use exodus_model::{Folder, Note, SetFormula, Window};
use std::collections::BTreeMap;

mod colname;

/// A folder by its place: subfolder indices from the root (`[]` is the root).
pub type FolderPath = Vec<usize>;

/// One change of the project's structure.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeEdit {
    /// The long name of a workbook, matrix or graph.
    LongName {
        id: WindowId,
        long: String,
    },
    /// The short name of a window or the name of a note.
    ShortName {
        id: WindowId,
        name: String,
    },
    SheetName {
        book: WindowId,
        sheet: usize,
        name: String,
    },
    /// The short name of column `column` of a sheet.
    ColumnName {
        book: WindowId,
        sheet: usize,
        column: String,
        name: String,
    },
    FolderName {
        path: FolderPath,
        name: String,
    },
    NewFolder {
        parent: FolderPath,
        name: String,
    },
    /// Moves an empty folder into another one.
    MoveFolder {
        path: FolderPath,
        to: FolderPath,
    },
    /// Deletes an empty folder.
    DeleteFolder {
        path: FolderPath,
    },
    MoveWindow {
        id: WindowId,
        to: FolderPath,
    },
    NoteText {
        id: WindowId,
        text: String,
    },
    NewNote {
        folder: FolderPath,
        name: String,
        text: String,
    },
    DeleteWindow {
        id: WindowId,
    },
    DeleteSheet {
        book: WindowId,
        sheet: usize,
    },
    DuplicateBook {
        id: WindowId,
    },
    DuplicateSheet {
        book: WindowId,
        sheet: usize,
    },
    NewBook {
        folder: FolderPath,
    },
    /// Deletes graphs and then what they plot (`target`: a window or a sheet) as one change.
    DeleteWithGraphs {
        graphs: Vec<WindowId>,
        target: Box<TreeEdit>,
    },
    /// A second window drawing what Exodus reads of a graph.
    DuplicateGraph {
        id: WindowId,
    },
}

/// The changed file, and the windows whose id changed (`None`: the window is gone).
#[derive(Clone, Debug)]
pub struct Applied {
    pub bytes: Vec<u8>,
    pub ids: BTreeMap<WindowId, Option<WindowId>>,
}

/// Window header: name, state, modification time.
const WIN_NAME: usize = 2;
const WIN_NAME_LEN: usize = 25;
const WIN_STATE: usize = 0x32;
const WIN_MODIFIED: usize = 0x7B;
const WIN_LABEL: usize = 0xC3;
/// The state byte of a layout page, its two state bits cleared.
const LAYOUT_PAGE: u8 = 0x18;
const LAYER_NAME: usize = 0xD2;
const LAYER_NAME_LEN: usize = 32;
const LAYER_INDEX: usize = 0x12D;
/// Note header: modification time, the two caret fields, the length of the label prefix of the
/// contents.
const NOTE_MODIFIED: usize = 0x28;
const NOTE_CARET: [usize; 2] = [0x30, 0x34];
const NOTE_PREFIX: usize = 0x3C;
/// Project tree entry kind of a note.
const LEAF_NOTE: u32 = 0x10_0000;
/// Folder header: the flag of the folder Origin had open, and its two dates.
const FOLDER_CURRENT: usize = 2;
const FOLDER_DATES: usize = 16;
/// Longest window or folder name Exodus writes.
const MAX_NAME: usize = 200;

/// A change of the `.opju` bytes: `start..end` become `bytes`.
struct Splice {
    start: usize,
    end: usize,
    bytes: Vec<u8>,
}

fn splice(v: &mut Vec<Splice>, start: usize, end: usize, bytes: Vec<u8>) {
    v.push(Splice { start, end, bytes });
}

fn rec_len(r: &Record) -> usize {
    5 + if r.payload.is_empty() {
        0
    } else {
        r.payload.len() + 1
    }
}

/// The bytes `.opj` framing takes for a folder of the project tree.
fn folder_len(f: &FolderRec) -> usize {
    rec_len(&f.header)
        + 5
        + rec_len(&f.name)
        + 5
        + f.props.iter().map(rec_len).sum::<usize>()
        + 10
        + f.files
            .iter()
            .map(|l| rec_len(&l.pre) + rec_len(&l.data) + 5)
            .sum::<usize>()
        + 10
        + f.folders.iter().map(folder_len).sum::<usize>()
}

fn folder_at<'a>(mut f: &'a mut Folder, path: &[usize]) -> Result<&'a mut Folder> {
    for &i in path {
        f = f
            .folders
            .get_mut(i)
            .ok_or_else(|| refuse("that folder is not in the project"))?;
    }
    Ok(f)
}

fn rec_at<'a>(mut f: &'a mut FolderRec, path: &[usize]) -> Result<&'a mut FolderRec> {
    for &i in path {
        f = f
            .folders
            .get_mut(i)
            .ok_or_else(|| refuse("that folder is not in the file's project tree"))?;
    }
    Ok(f)
}

fn node_at<'a>(mut f: &'a FolderNode, path: &[usize]) -> Result<&'a FolderNode> {
    for &i in path {
        f = f
            .folders
            .get(i)
            .ok_or_else(|| refuse("that folder is not in the file's project tree"))?;
    }
    Ok(f)
}

/// Where the layer of the book's `sheet`th sheet is stored: sheets are ordered by the index in
/// the layer header, layers by last use.
fn layer_of(w: &crate::records::WindowRec, sheet: usize) -> usize {
    let mut order: Vec<(usize, usize)> = w
        .layers
        .iter()
        .enumerate()
        .map(|(pos, l)| {
            let k = l.header.payload.get(LAYER_INDEX);
            (k.map_or(pos, |&k| usize::from(k)), pos)
        })
        .collect();
    order.sort_by_key(|x| x.0);
    order.get(sheet).map_or(sheet, |x| x.1)
}

/// A note that Origin shows as a window; the Results Log has an all zero frame.
fn is_window_note(n: &NoteRec) -> bool {
    let h = &n.header.payload;
    u32_at(h, 8).is_some_and(|v| v as u16 != 0) && u32_at(h, 12).is_some_and(|v| v as u16 != 0)
}

fn leaf(data: &Record) -> Option<(u32, u32)> {
    Some((u32_at(&data.payload, 0)?, u32_at(&data.payload, 4)?))
}

fn leaf_data(kind: u32, index: u32) -> Vec<u8> {
    let mut d = kind.to_le_bytes().to_vec();
    d.extend(index.to_le_bytes());
    d
}

fn count_bytes(n: usize) -> Vec<u8> {
    let mut o = Vec::new();
    encode::put_varint(2 * n as u64, &mut o);
    o
}

fn name_slot(n: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    encode::put_varint(n.len() as u64, &mut o);
    o.extend_from_slice(n);
    o.push(b'\n');
    o
}

fn find_leaf(f: &FolderRec, key: (u32, u32), path: &mut FolderPath) -> Option<usize> {
    if let Some(k) = f.files.iter().position(|l| leaf(&l.data) == Some(key)) {
        return Some(k);
    }
    for (i, s) in f.folders.iter().enumerate() {
        path.push(i);
        if let Some(k) = find_leaf(s, key, path) {
            return Some(k);
        }
        path.pop();
    }
    None
}

/// Gives every window and reference the id `map` says it has now.
fn renumber_ids(p: &mut Project, map: &BTreeMap<WindowId, Option<WindowId>>) {
    fn go(f: &mut Folder, map: &BTreeMap<WindowId, Option<WindowId>>) {
        for w in &mut f.windows {
            if let Some(Some(n)) = map.get(&w.id()) {
                w.set_id(*n);
            }
            if let Window::Graph(g) = w {
                for p in g.layout.iter_mut().flatten() {
                    if let Some(to) = p.window.and_then(|id| map.get(&id)) {
                        p.window = *to;
                    }
                }
                g.refs_mut(&mut |r| {
                    if let Some(Some(n)) = map.get(&r.book_id) {
                        r.book_id = *n;
                    }
                });
            }
        }
        for s in &mut f.folders {
            go(s, map);
        }
    }
    go(&mut p.root, map);
}

fn contains_name(hay: &[u8], name: &[u8]) -> bool {
    let word = |b: u8| b.is_ascii_alphanumeric();
    let n = name.len();
    if n == 0 || hay.len() < n {
        return false;
    }
    (0..=hay.len() - n).any(|i| {
        hay[i..i + n].eq_ignore_ascii_case(name)
            && (i == 0 || !word(hay[i - 1]))
            && hay.get(i + n).is_none_or(|&b| !word(b))
    })
}

/// The XML of a storage tree written as runs (a count and literals, or a repeated byte): a name
/// may be cut by a count byte in the stored form. Returns what decodes from each tree's start.
fn unrun(hay: &[u8]) -> Vec<Vec<u8>> {
    const OPEN: &[u8] = b"<OriginStorage";
    const MAX: usize = 8 << 20;
    let mut out = Vec::new();
    let mut from = 1;
    while let Some(p) = hay
        .get(from..)
        .and_then(|h| h.windows(OPEN.len()).position(|w| w == OPEN))
    {
        let p = from + p;
        from = p + OPEN.len();
        let mut i = p - 1;
        let mut x = Vec::new();
        while x.len() < MAX {
            let Some(&c) = hay.get(i) else { break };
            if c < 0x80 {
                let Some(lit) = hay.get(i + 1..i + 1 + usize::from(c)) else {
                    break;
                };
                x.extend_from_slice(lit);
                i += 1 + usize::from(c);
                if c == 0 {
                    break;
                }
            } else if c >= 0xC0 {
                let Some(&b) = hay.get(i + 1) else { break };
                x.extend(std::iter::repeat_n(b, usize::from(c & 0x3F) + 2));
                i += 2;
            } else {
                break;
            }
        }
        from = from.max(i);
        out.push(x);
    }
    out
}

/// One stretch of bytes that may name a window, and where it is.
struct Hay {
    /// The window it belongs to, by its place in the window list.
    window: Option<usize>,
    /// The sheet of that window, when it belongs to one.
    layer: Option<usize>,
    what: String,
    bytes: Vec<u8>,
}

/// What a name search leaves out: the places the rename rewrites, and free text.
#[derive(Default)]
struct Own {
    /// The window being renamed or deleted: its header's name field.
    window: Option<usize>,
    datasets: HashSet<usize>,
    /// The sheet being renamed: its header's name field.
    layer: Option<usize>,
}

impl ProjectEdit {
    /// Every stretch of the file that could name something: all record payloads, the text of
    /// every cell, and the bytes after the project tree. Left out: long names and column labels
    /// and note texts (free text no program resolves), thumbnails, and the fields `own` names.
    fn haystacks(&self, rf: &RecordFile, own: &Own) -> Vec<Hay> {
        let names = &self.graph.ds_names;
        let mut out: Vec<Hay> = Vec::new();
        let mut put = |window: Option<usize>, layer: Option<usize>, what: &str, bytes: &[u8]| {
            if !bytes.is_empty() {
                out.push(Hay {
                    window,
                    layer,
                    what: what.to_string(),
                    bytes: bytes.to_vec(),
                });
            }
        };
        let win_name = |i: usize| window_name(&rf.windows[i].header.payload, self.graph.cp);
        put(None, None, "the file's header", &rf.global.payload);
        for (i, d) in rf.datasets.iter().enumerate() {
            let what = format!("dataset {}", names.get(i).map_or("?", String::as_str));
            let mut h = d.header.payload.clone();
            if own.datasets.contains(&i)
                && let Some(f) = h.get_mut(DS_NAME_OFF..DS_NAME_OFF + DS_NAME_LEN)
            {
                f.fill(0);
            }
            put(None, None, &what, &h);
            // `.opju` values are a compressed blob: their texts are searched in the model below.
            if matches!(self.backend, Backend::Opj(_)) {
                put(None, None, &what, &d.data.payload);
            }
        }
        for (i, w) in rf.windows.iter().enumerate() {
            let what = win_name(i);
            let mine = own.window == Some(i);
            let mut h = w.header.payload.clone();
            // The long name is free text; `.opj` keeps a storage tree after it.
            let end = h.len();
            if let Some(tail) = h.get(WIN_LABEL.min(end)..) {
                let cut = tail
                    .windows(3)
                    .position(|x| x == b"@${")
                    .unwrap_or(tail.len())
                    .min(tail.iter().position(|&b| b == 0).unwrap_or(tail.len()));
                h[WIN_LABEL.min(end)..WIN_LABEL.min(end) + cut].fill(0);
            }
            if mine && let Some(f) = h.get_mut(WIN_NAME..WIN_NAME + WIN_NAME_LEN) {
                f.fill(0);
            }
            put(Some(i), None, &what, &h);
            let book = matches!(
                self.before.project.root.window(WindowId(i as u32 + 1)),
                Some(Window::Workbook(_))
            );
            for (li, l) in w.layers.iter().enumerate() {
                let mut h = l.header.payload.clone();
                if mine
                    && own.layer == Some(li)
                    && let Some(f) = h.get_mut(LAYER_NAME..LAYER_NAME + LAYER_NAME_LEN)
                {
                    f.fill(0);
                }
                put(Some(i), Some(li), &what, &h);
                for c in &l.curves {
                    put(Some(i), Some(li), &what, &c.header.payload);
                    if !book {
                        put(Some(i), Some(li), &what, &c.data.payload);
                    }
                }
                if matches!(self.backend, Backend::Opj(_)) {
                    let mut stack: Vec<&crate::records::AnnotationRec> =
                        l.annotations.iter().collect();
                    while let Some(a) = stack.pop() {
                        put(Some(i), Some(li), &what, &a.header.payload);
                        put(Some(i), Some(li), &what, &a.block1.payload);
                        match &a.block2 {
                            crate::records::Block2::Data(r) => {
                                put(Some(i), Some(li), &what, &r.payload)
                            }
                            crate::records::Block2::Group { members, .. } => stack.extend(members),
                        }
                        put(Some(i), Some(li), &what, &a.block3.payload);
                    }
                    for r in l.axis_breaks.iter().chain(l.axis_params.iter().flatten()) {
                        put(Some(i), Some(li), &what, &r.payload);
                    }
                }
            }
        }
        // `.opju` holds records the `.opj` view drops: storage trees and extra records.
        if let Backend::Opju(o, _) = &self.backend {
            let t = o.tree();
            for d in &t.datasets {
                for r in &d.extras {
                    put(None, None, "a dataset's attributes", &r.payload);
                }
            }
            for (i, w) in t.windows.iter().enumerate() {
                let what = win_name(i);
                for r in [&w.storage, &w.extra] {
                    put(Some(i), None, &what, &r.payload);
                }
                for (li, l) in w.layers.iter().enumerate() {
                    let at = (Some(i), Some(li));
                    put(at.0, at.1, &what, &l.storage.payload);
                    put(at.0, at.1, &what, &l.extra.payload);
                    for a in &l.annotations {
                        for r in [&a.header, &a.storage, &a.block1, &a.block2, &a.block3]
                            .into_iter()
                            .chain(&a.extras)
                        {
                            put(at.0, at.1, &what, &r.payload);
                        }
                    }
                    for c in &l.curves {
                        put(at.0, at.1, &what, &c.storage.payload);
                        put(at.0, at.1, &what, &c.extra.payload);
                    }
                    for r in l.axis.iter().flatten() {
                        put(at.0, at.1, &what, &r.payload);
                    }
                    put(at.0, at.1, &what, &l.tail.payload);
                }
            }
        }
        for p in &rf.parameters {
            put(None, None, "the project's variables", &p.name);
        }
        if let Some(t) = &rf.tree {
            let mut stack = vec![&t.root];
            while let Some(f) = stack.pop() {
                for r in &f.props {
                    put(None, None, "a folder's properties", &r.payload);
                }
                stack.extend(&f.folders);
            }
        }
        match &self.backend {
            Backend::Opj(_) => put(None, None, "the file's attachments", &rf.tail),
            Backend::Opju(o, tail) => {
                // What follows the tree, without the thumbnails.
                let mut at = o.tree().end.min(self.bytes.len());
                let mut holes: Vec<(usize, usize)> = tail
                    .entries
                    .iter()
                    .map(|&(_, off, len)| (off as usize, (off + len) as usize))
                    .collect();
                holes.sort_unstable();
                for (a, b) in holes {
                    if a > at {
                        put(None, None, "the file's storage", &self.bytes[at..a]);
                    }
                    at = at.max(b.min(self.bytes.len()));
                }
                put(None, None, "the file's storage", &self.bytes[at..]);
            }
        }
        // The texts of the cells (formulas, links).
        for w in self.before.project.root.all_windows() {
            let Window::Workbook(b) = w else { continue };
            let i = (b.id.0 as usize).checked_sub(1);
            let what = format!("a cell of {}", b.name);
            for (li, s) in b.sheets.iter().enumerate() {
                let mut all = Vec::new();
                for c in &s.columns {
                    let texts: Box<dyn Iterator<Item = &String>> = match &c.data {
                        ColumnData::Numeric(_) => Box::new(std::iter::empty()),
                        ColumnData::Text(v) => Box::new(v.iter()),
                        ColumnData::Mixed(v) => Box::new(v.iter().filter_map(|c| match c {
                            Cell::Text(t) => Some(t),
                            _ => None,
                        })),
                    };
                    for t in texts {
                        all.extend_from_slice(t.as_bytes());
                        all.push(0);
                    }
                }
                let pos = i.and_then(|i| rf.windows.get(i)).map(|w| layer_of(w, li));
                put(i, pos, &what, &all);
            }
        }
        let extra: Vec<Hay> = out
            .iter()
            .flat_map(|h| {
                unrun(&h.bytes).into_iter().map(|bytes| Hay {
                    window: h.window,
                    layer: h.layer,
                    what: h.what.clone(),
                    bytes,
                })
            })
            .collect();
        out.extend(extra);
        out
    }

    /// The datasets of the book or matrix named `name`, by their place.
    fn datasets_named(&self, name: &str, matrix: bool) -> HashSet<usize> {
        let key = name.to_lowercase();
        (0..self.graph.ds_names.len())
            .filter(|&i| {
                let n = self.graph.ds_names[i].to_lowercase();
                let book = if matrix {
                    n.split('@').next()
                } else {
                    n.rsplit_once('_').map(|p| p.0)
                };
                book == Some(key.as_str())
            })
            .collect()
    }

    /// The names of the graphs that draw from a dataset of `ds`, or from `book` (from its sheet
    /// `sheet` only, when one is named): plots, heatmap cells and category axes.
    fn plotting(
        &self,
        rf: &RecordFile,
        ds: &HashSet<usize>,
        book: WindowId,
        sheet: Option<&str>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        for (i, w) in rf.windows.iter().enumerate() {
            let Some(Window::Graph(g)) = self.before.project.root.window(WindowId(i as u32 + 1))
            else {
                continue;
            };
            let used = w.layers.iter().flat_map(|l| &l.curves).any(|c| {
                [PLOT_Y, PLOT_X].iter().any(|&at| {
                    u16_at(&c.header.payload, at)
                        .and_then(|id| usize::from(id).checked_sub(1))
                        .is_some_and(|d| ds.contains(&d))
                })
            });
            let mut g2 = g.clone();
            let mut read = false;
            g2.refs_mut(&mut |r| {
                read |= r.book_id == book && sheet.is_none_or(|s| r.sheet == s);
            });
            if used || read {
                out.push(g.name.clone());
            }
        }
        out
    }
}

fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a @ .., b] if a.len() < 6 => format!("{} and {b}", a.join(", ")),
        _ => format!("{} and {} more", names[..5].join(", "), names.len() - 5),
    }
}

fn check_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(refuse(format!(
            "a name takes 1 to {MAX_NAME} characters and no line break"
        )));
    }
    Ok(())
}

/// Why `name` is not a short name Exodus writes for a window.
pub fn short_name_refusal(name: &str) -> Option<String> {
    let mut c = name.chars();
    let ok = c.next().is_some_and(|f| f.is_ascii_alphabetic())
        && c.all(|x| x.is_ascii_alphanumeric())
        && name.len() <= 18;
    (!ok).then(|| "a short name is a letter, then letters or digits, at most 18".to_string())
}

/// The key of a window's or note's tree entry, and the folder and place that hold it.
type Entry = ((u32, u32), Option<(FolderPath, usize)>);

struct Job<'a> {
    pe: &'a ProjectEdit,
    /// The file as records (`.opj`), or the reader's view of them (`.opju`), being edited.
    rf: RecordFile,
    /// The project as it must read back.
    model: Project,
    sp: Vec<Splice>,
    ids: BTreeMap<WindowId, Option<WindowId>>,
    /// The window taken out, for the thumbnail table.
    cut: Option<(usize, usize)>,
    /// Old and new name, for the reader's warnings.
    renamed: Option<(String, String)>,
}

impl<'a> Job<'a> {
    fn tree(&self) -> Option<&'a Tree> {
        match &self.pe.backend {
            Backend::Opju(o, _) => Some(o.tree()),
            Backend::Opj(_) => None,
        }
    }

    fn opju(&self) -> bool {
        self.tree().is_some()
    }

    fn encode(&self, what: &str, s: &str) -> Result<Vec<u8>> {
        if self.opju() {
            return Ok(s.as_bytes().to_vec());
        }
        CodePage::default().encode(s).ok_or_else(|| {
            refuse(format!(
                "{what} {s:?} has characters the file's code page cannot hold"
            ))
        })
    }

    fn token(&mut self, r: &Rec, payload: &[u8]) -> Result<()> {
        if r.frame != Frame::Token {
            return Err(refuse(
                "a record to change is framed in a form the writer does not write",
            ));
        }
        splice(&mut self.sp, r.offset, r.end, encode::token_record(payload));
        Ok(())
    }

    /// The window with this id, as its place in the window list; refused for a note or a book
    /// without a window.
    fn win(&self, id: WindowId) -> Result<usize> {
        let w = (id.0 as usize).wrapping_sub(1);
        if w >= self.rf.windows.len() || self.pe.before.project.root.window(id).is_none() {
            return Err(refuse("this book has no window of its own in the file"));
        }
        Ok(w)
    }

    fn window(&self, id: WindowId) -> Result<&Window> {
        self.pe
            .before
            .project
            .root
            .window(id)
            .ok_or_else(|| refuse("the window is not in the file"))
    }

    fn model_window(&mut self, id: WindowId) -> Result<&mut Window> {
        self.model
            .root
            .window_mut(id)
            .ok_or_else(|| refuse("the window is not in the project"))
    }

    /// The place of a note in the note list.
    fn note(&self, id: WindowId) -> Result<usize> {
        let j = (id.0 as usize).wrapping_sub(self.rf.windows.len() + 1);
        match self.window(id)? {
            Window::Note(_) if j < self.rf.notes.as_ref().map_or(0, Vec::len) => Ok(j),
            _ => Err(refuse("that is not a note")),
        }
    }

    /// The number the project tree names the note at place `j` by.
    fn note_index(&self, j: usize) -> u32 {
        let notes = self.rf.notes.as_deref().unwrap_or_default();
        notes[..j].iter().filter(|n| is_window_note(n)).count() as u32
    }

    fn leaf_id(&self, (kind, i): (u32, u32)) -> WindowId {
        let n_windows = self.rf.windows.len() as u32;
        if kind != LEAF_NOTE {
            return WindowId(i + 1);
        }
        let notes = self.rf.notes.as_deref().unwrap_or_default();
        let j = notes
            .iter()
            .enumerate()
            .filter(|(_, n)| is_window_note(n))
            .nth(i as usize)
            .map_or(i, |x| x.0 as u32);
        WindowId(n_windows + j + 1)
    }

    fn no_loose_books(&self) -> Result<()> {
        if self.pe.cols.iter().any(|c| c.loose) {
            return Err(refuse(
                "the file holds books of data with no window; their numbers follow the windows', so windows and notes are not added or removed",
            ));
        }
        Ok(())
    }

    fn set_modified(h: &mut [u8], at: usize) {
        if let Some(f) = h.get_mut(at..at + 8) {
            f.copy_from_slice(&julian_now().to_le_bytes());
        }
    }

    fn window_header(&mut self, w: usize, header: Vec<u8>) -> Result<()> {
        if let Some(t) = self.tree() {
            // The `.opju` header ends before the place the view keeps the label in.
            let r = &t.windows[w].header;
            let mut h = r.payload.clone();
            let n = h.len().min(WIN_LABEL);
            h[..n].copy_from_slice(&header[..n]);
            self.token(r, &h)?;
        }
        self.rf.windows[w].header.payload = header;
        Ok(())
    }

    fn long_name(&mut self, id: WindowId, long: &str) -> Result<()> {
        let w = self.win(id)?;
        if long.len() > MAX_NAME * 4 || long.chars().any(char::is_control) || long.contains("@${") {
            return Err(refuse(
                "a long name may not hold line breaks or other control characters, or `@${`",
            ));
        }
        let new = self.encode("long name", long)?;
        let mut h = self.rf.windows[w].header.payload.clone();
        if h.len() < WIN_MODIFIED + 8 {
            return Err(refuse("the window header is too short to hold a long name"));
        }
        Self::set_modified(&mut h, WIN_MODIFIED);
        let shown;
        if let Some(t) = self.tree() {
            let node = &t.windows[w];
            let old = node.label.split(|&b| b == 0).next().unwrap_or_default();
            let comments = old
                .windows(2)
                .position(|x| x == b"\r\n")
                .map_or(&old[..0], |p| &old[p..]);
            let mut label = new.clone();
            label.extend_from_slice(comments);
            label.push(0);
            splice(
                &mut self.sp,
                node.header.end,
                node.storage.offset,
                name_slot(&label),
            );
            h.resize(WIN_LABEL, 0);
            h.extend_from_slice(&new);
            h.push(0);
            shown = long.to_string();
            self.window_header(w, h)?;
        } else {
            let tail = h.get(WIN_LABEL..).unwrap_or_default().to_vec();
            let nul = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
            let sigil = tail
                .windows(3)
                .position(|x| x == b"@${")
                .unwrap_or(tail.len());
            let cut = nul.min(sigil);
            // Comments stay after the long name.
            let comments = tail[..cut]
                .windows(2)
                .position(|x| x == b"\r\n")
                .unwrap_or(cut);
            let mut label = new.clone();
            label.extend_from_slice(&tail[comments..cut]);
            h.truncate(WIN_LABEL.min(h.len()));
            h.resize(WIN_LABEL, 0);
            h.extend_from_slice(&label);
            if cut == tail.len() {
                h.push(0);
            } else {
                h.extend_from_slice(&tail[cut..]);
            }
            shown = crate::decode::decode_text(CodePage::default(), &label);
            self.window_header(w, h)?;
        }
        match self.model_window(id)? {
            Window::Workbook(b) => b.label = shown,
            Window::Matrix(m) => m.label = shown,
            Window::Graph(g) => g.label = shown,
            Window::Note(_) => return Err(refuse("a note has one name only")),
        }
        Ok(())
    }

    fn taken(&self, name: &str, but: WindowId) -> bool {
        let key = name.to_lowercase();
        self.pe
            .before
            .project
            .root
            .all_windows()
            .iter()
            .any(|w| w.id() != but && w.name().to_lowercase() == key)
            || self.rf.windows.iter().enumerate().any(|(i, w)| {
                i as u32 + 1 != but.0
                    && window_name(&w.header.payload, self.pe.graph.cp).to_lowercase() == key
            })
    }

    fn short_name(&mut self, id: WindowId, new: &str) -> Result<()> {
        let old = self.window(id)?.name().to_string();
        if old == new {
            return Err(refuse("that is its name already"));
        }
        if self.taken(new, id) {
            return Err(refuse(format!("a window named {new:?} exists already")));
        }
        if matches!(self.window(id)?, Window::Note(_)) {
            return self.note_name(id, new);
        }
        if let Some(why) = short_name_refusal(new) {
            return Err(refuse(why));
        }
        let w = self.win(id)?;
        if self.taken(&old, id) {
            return Err(refuse(format!(
                "two windows are named {old:?}; what refers to that name cannot be told apart"
            )));
        }
        let matrix = matches!(self.window(id)?, Window::Matrix(_));
        let book = matrix || matches!(self.window(id)?, Window::Workbook(_));
        let own = Own {
            window: Some(w),
            datasets: if book {
                self.pe.datasets_named(&old, matrix)
            } else {
                HashSet::new()
            },
            layer: None,
        };
        if let Some(h) = self
            .pe
            .haystacks(&self.rf, &own)
            .iter()
            .find(|h| contains_name(&h.bytes, old.as_bytes()))
        {
            return Err(refuse(format!(
                "{old} is named inside {} (a formula, link, script or stored analysis), which Exodus cannot rewrite; change the long name instead",
                h.what
            )));
        }
        let field = |h: &mut [u8], at: usize, len: usize, s: &[u8]| -> Result<()> {
            let f = h
                .get_mut(at..at + len)
                .ok_or_else(|| refuse("a header is too short to hold the name"))?;
            if s.len() >= len {
                return Err(refuse("the name is too long for the file's name field"));
            }
            f.fill(0);
            f[..s.len()].copy_from_slice(s);
            Ok(())
        };
        let mut h = self.rf.windows[w].header.payload.clone();
        field(&mut h, WIN_NAME, WIN_NAME_LEN, new.as_bytes())?;
        Self::set_modified(&mut h, WIN_MODIFIED);
        self.window_header(w, h)?;
        let mut ds: Vec<usize> = own.datasets.into_iter().collect();
        ds.sort_unstable();
        for i in ds {
            let name = self.pe.graph.ds_names[i].clone();
            let renamed = format!("{new}{}", &name[old.len()..]);
            let mut h = self.rf.datasets[i].header.payload.clone();
            field(&mut h, DS_NAME_OFF, DS_NAME_LEN, renamed.as_bytes())?;
            if let Some(t) = self.tree() {
                self.token(&t.datasets[i].header, &h)?;
            }
            self.rf.datasets[i].header.payload = h;
        }
        match self.model_window(id)? {
            Window::Workbook(b) => b.name = new.into(),
            Window::Matrix(m) => m.name = new.into(),
            Window::Graph(g) => g.name = new.into(),
            Window::Note(_) => {}
        }
        fn refs(f: &mut Folder, id: WindowId, old: &str, new: &str) {
            for w in &mut f.windows {
                let Window::Graph(g) = w else { continue };
                for p in g.layers.iter_mut().flat_map(|l| &mut l.plots) {
                    if p.y.book_id == id
                        && p.name.len() >= old.len()
                        && p.name.is_char_boundary(old.len())
                        && p.name[..old.len()].eq_ignore_ascii_case(old)
                    {
                        p.name = format!("{new}{}", &p.name[old.len()..]);
                    }
                }
                g.refs_mut(&mut |r| {
                    if r.book_id == id {
                        r.book = new.into();
                    }
                });
            }
            for s in &mut f.folders {
                refs(s, id, old, new);
            }
        }
        refs(&mut self.model.root, id, &old, new);
        self.renamed = Some((old, new.to_string()));
        Ok(())
    }

    fn note_name(&mut self, id: WindowId, new: &str) -> Result<()> {
        check_name(new)?;
        let j = self.note(id)?;
        let old = self.window(id)?.name().to_string();
        if old.len() >= 3
            && let Some(h) = self
                .pe
                .haystacks(&self.rf, &Own::default())
                .iter()
                .find(|h| contains_name(&h.bytes, old.as_bytes()))
        {
            return Err(refuse(format!(
                "{old} is named inside {}, which Exodus cannot rewrite",
                h.what
            )));
        }
        let mut label = self.encode("note name", new)?;
        label.push(0);
        if let Some(t) = self.tree() {
            let n = &t.notes[j];
            splice(
                &mut self.sp,
                n.header.end,
                n.contents.offset,
                name_slot(&label),
            );
        }
        self.rf.notes.as_mut().expect("notes")[j].label.payload = label;
        if let Window::Note(n) = self.model_window(id)? {
            n.name = new.into();
        }
        self.renamed = Some((old, new.to_string()));
        Ok(())
    }

    fn note_text(&mut self, id: WindowId, text: &str) -> Result<()> {
        let j = self.note(id)?;
        if text.contains('\0') || text.len() > 1 << 20 {
            return Err(refuse("a note holds at most 1 MB of text and no NUL"));
        }
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let body = self.encode("note text", &text)?;
        let n = &self.rf.notes.as_ref().expect("notes")[j];
        let mut h = n.header.payload.clone();
        let prefix = if h.len() >= NOTE_PREFIX + 4 {
            u32_at(&h, NOTE_PREFIX).unwrap_or(0) as usize
        } else {
            0
        };
        let mut c = if prefix > 1 {
            n.contents
                .payload
                .get(..prefix)
                .ok_or_else(|| refuse("the note's contents are shorter than its header says"))?
                .to_vec()
        } else {
            Vec::new()
        };
        c.extend(&body);
        c.push(0);
        Self::set_modified(&mut h, NOTE_MODIFIED);
        for at in NOTE_CARET {
            if h.len() >= NOTE_PREFIX {
                put_u32(&mut h, at, 0)?;
            }
        }
        if let Some(t) = self.tree() {
            let n = &t.notes[j];
            self.token(&n.header, &h)?;
            splice(
                &mut self.sp,
                n.contents.offset,
                n.contents.end,
                encode::raw_record(&c),
            );
        }
        let n = &mut self.rf.notes.as_mut().expect("notes")[j];
        n.header.payload = h;
        n.contents.payload = c;
        // As the reader decodes it: up to the NUL.
        let shown = crate::decode::decode_text_cstr(self.pe.graph.cp, &{
            let mut b = body;
            b.push(0);
            b
        });
        if let Window::Note(n) = self.model_window(id)? {
            n.text = shown;
        }
        Ok(())
    }

    fn sheet_name(&mut self, book: WindowId, sheet: usize, new: &str) -> Result<()> {
        let w = self.win(book)?;
        let Window::Workbook(b) = self.window(book)? else {
            return Err(refuse("only a workbook's sheets can be renamed"));
        };
        let (book_name, old) = (
            b.name.clone(),
            b.sheets
                .get(sheet)
                .ok_or_else(|| refuse("no such sheet"))?
                .name
                .clone(),
        );
        if old == new {
            return Err(refuse("that is its name already"));
        }
        if new.is_empty()
            || new.len() >= LAYER_NAME_LEN
            || new.chars().any(|c| c.is_control() || "@[]!\"".contains(c))
        {
            return Err(refuse(format!(
                "a sheet name takes 1 to {} characters, without `@ [ ] ! \"`",
                LAYER_NAME_LEN - 1
            )));
        }
        if b.sheets
            .iter()
            .enumerate()
            .any(|(k, s)| k != sheet && s.name.eq_ignore_ascii_case(new))
        {
            return Err(refuse(format!("{book_name} has a sheet {new:?} already")));
        }
        if b.sheets.len() != self.rf.windows[w].layers.len() {
            return Err(refuse("the sheets of this book cannot be told apart"));
        }
        let layer = layer_of(&self.rf.windows[w], sheet);
        let own = Own {
            window: Some(w),
            datasets: HashSet::new(),
            layer: Some(layer),
        };
        // The grid settings name the sheet once; that place is rewritten.
        let mut lgs: Option<(usize, Vec<u8>, Vec<u8>)> = None;
        for (k, a) in self.rf.windows[w].layers[layer]
            .annotations
            .iter()
            .enumerate()
        {
            let crate::records::Block2::Data(b2) = &a.block2 else {
                continue;
            };
            if a.header.payload.get(0x46..0x4B) != Some(b"_LGS2") {
                continue;
            }
            if !contains_name(&b2.payload, old.as_bytes())
                && !b2
                    .payload
                    .windows(old.len().max(1))
                    .any(|x| x == old.as_bytes())
            {
                continue;
            }
            let n = rename_lgs(&b2.payload, &old, new).ok_or_else(|| {
                refuse("the sheet's grid settings name it in a form Exodus cannot rewrite")
            })?;
            let mut b1 = a.block1.payload.clone();
            if b1.len() < 7 || usize::from(u16::from_le_bytes([b1[5], b1[6]])) != b2.payload.len() {
                return Err(refuse("the sheet's grid settings do not state their size"));
            }
            b1[5..7].copy_from_slice(&(n.len() as u16).to_le_bytes());
            lgs = Some((k, b1, n));
        }
        let mut blobs = self.pe.haystacks(&self.rf, &own);
        if let Some((_, _, _)) = &lgs {
            let b2: Vec<Vec<u8>> = self.rf.windows[w].layers[layer]
                .annotations
                .iter()
                .filter(|a| a.header.payload.get(0x46..0x4B) == Some(b"_LGS2"))
                .filter_map(|a| match &a.block2 {
                    crate::records::Block2::Data(r) => Some(r.payload.clone()),
                    _ => None,
                })
                .collect();
            blobs.retain(|h| !b2.contains(&h.bytes));
        }
        if !old.is_empty()
            && let Some(h) = blobs.iter().find(|h| {
                contains_name(&h.bytes, old.as_bytes())
                    && (h.window == Some(w) || contains_name(&h.bytes, book_name.as_bytes()))
            })
        {
            return Err(refuse(format!(
                "the sheet {old} is named inside {} (a formula, link or stored analysis), which Exodus cannot rewrite",
                h.what
            )));
        }
        let enc = self.encode("sheet name", new)?;
        if enc.len() >= LAYER_NAME_LEN {
            return Err(refuse("the sheet name is too long"));
        }
        let mut h = self.rf.windows[w].layers[layer].header.payload.clone();
        let f = h
            .get_mut(LAYER_NAME..LAYER_NAME + LAYER_NAME_LEN)
            .ok_or_else(|| refuse("the sheet's header holds no name"))?;
        f.fill(0);
        f[..enc.len()].copy_from_slice(&enc);
        self.rf.windows[w].layers[layer].header.payload = h;
        if let Some(t) = self.tree() {
            let l = &t.windows[w].layers[layer];
            splice(
                &mut self.sp,
                l.header.end,
                l.storage.offset,
                name_slot(&enc),
            );
        }
        if let Some((k, b1, b2)) = lgs {
            if let Some(t) = self.tree() {
                let a = &t.windows[w].layers[layer].annotations[k];
                self.token(&a.block1, &b1)?;
                splice(
                    &mut self.sp,
                    a.block2.offset,
                    a.block2.end,
                    encode::raw_record(&b2),
                );
            }
            let a = &mut self.rf.windows[w].layers[layer].annotations[k];
            a.block1.payload = b1;
            if let crate::records::Block2::Data(r) = &mut a.block2 {
                r.payload = b2;
            }
        }
        if let Window::Workbook(b) = self.model_window(book)? {
            b.sheets[sheet].name = new.into();
        }
        fn refs(f: &mut Folder, id: WindowId, old: &str, new: &str) {
            for w in &mut f.windows {
                if let Window::Graph(g) = w {
                    g.refs_mut(&mut |r| {
                        if r.book_id == id && r.sheet == old {
                            r.sheet = new.into();
                        }
                    });
                }
            }
            for s in &mut f.folders {
                refs(s, id, old, new);
            }
        }
        refs(&mut self.model.root, book, &old, new);
        self.renamed = Some((old, new.to_string()));
        Ok(())
    }

    // -- folders and the tree -----------------------------------------------------------------

    fn root_rec(&mut self) -> Result<&mut FolderRec> {
        self.rf
            .tree
            .as_mut()
            .map(|t| &mut t.root)
            .ok_or_else(|| refuse("this old file has no folders"))
    }

    fn root_node(&self) -> Option<&'a FolderNode> {
        self.tree().and_then(|t| t.root.as_ref())
    }

    fn folder_name_bytes(
        &mut self,
        parent: &[usize],
        but: Option<usize>,
        name: &str,
    ) -> Result<Vec<u8>> {
        check_name(name)?;
        if name.contains(['/', '\\']) {
            return Err(refuse("a folder name may not hold `/` or `\\`"));
        }
        let f = folder_at(&mut self.model.root, parent)?;
        if f.folders
            .iter()
            .enumerate()
            .any(|(k, s)| Some(k) != but && s.name.eq_ignore_ascii_case(name))
        {
            return Err(refuse(format!("a folder named {name:?} is there already")));
        }
        let mut b = self.encode("folder name", name)?;
        b.push(0);
        Ok(b)
    }

    fn folder_name(&mut self, path: &[usize], name: &str) -> Result<()> {
        let Some((&last, parent)) = path.split_last() else {
            return Err(refuse("the project's top folder keeps its name"));
        };
        let old = folder_at(&mut self.model.root, path)?.name.clone();
        let bytes = self.folder_name_bytes(parent, Some(last), name)?;
        let slashed: Vec<Vec<u8>> = vec![
            format!("/{old}/").into_bytes(),
            format!("\\{old}\\").into_bytes(),
        ];
        if self
            .pe
            .haystacks(&self.rf, &Own::default())
            .iter()
            .any(|h| {
                slashed
                    .iter()
                    .any(|p| h.bytes.windows(p.len()).any(|w| w.eq_ignore_ascii_case(p)))
            })
        {
            return Err(refuse(format!(
                "a stored path names the folder {old:?}, which Exodus cannot rewrite"
            )));
        }
        if let Some(r) = self.root_node() {
            let n = node_at(r, path)?;
            splice(
                &mut self.sp,
                n.name_at.0,
                n.name_at.1,
                encode::raw_record(&bytes),
            );
        }
        rec_at(self.root_rec()?, path)?.name.payload = bytes;
        folder_at(&mut self.model.root, path)?.name = name.into();
        Ok(())
    }

    fn new_folder(&mut self, parent: &[usize], name: &str) -> Result<()> {
        let bytes = self.folder_name_bytes(parent, None, name)?;
        if parent.len() >= 60 {
            return Err(refuse("folders are nested too deep"));
        }
        // A folder is made like the folder of this file with the smallest properties: its
        // header and properties copied, the dates set to now.
        fn smallest(f: &FolderRec, at: &mut FolderPath, best: &mut (usize, FolderPath)) {
            let size =
                f.props.iter().map(rec_len).sum::<usize>() + usize::from(at.is_empty()) * 1_000_000;
            if size < best.0 {
                *best = (size, at.clone());
            }
            for (i, s) in f.folders.iter().enumerate() {
                at.push(i);
                smallest(s, at, best);
                at.pop();
            }
        }
        let mut best = (usize::MAX, Vec::new());
        smallest(self.root_rec()?, &mut Vec::new(), &mut best);
        let tpl = rec_at(self.root_rec()?, &best.1)?;
        let (mut header, props) = (tpl.header.payload.clone(), tpl.props.clone());
        if header.len() < FOLDER_DATES + 16 {
            return Err(refuse("the folder header is too short to copy"));
        }
        header[FOLDER_CURRENT] = 0;
        Self::set_modified(&mut header, FOLDER_DATES);
        Self::set_modified(&mut header, FOLDER_DATES + 8);
        if let Some(r) = self.root_node() {
            let tn = node_at(r, &best.1)?;
            let p = node_at(r, parent)?;
            if tn.header.frame != Frame::Token {
                return Err(refuse(
                    "the folder header is framed in a form the writer does not write",
                ));
            }
            let mut b = encode::token_record(&header);
            b.push(0);
            b.extend(encode::raw_record(&bytes));
            // The properties, from their count to the entry count, as they are stored.
            b.extend_from_slice(&self.pe.bytes[tn.name_at.1..tn.leaf_count.0]);
            b.extend(count_bytes(0));
            b.extend(count_bytes(0));
            splice(&mut self.sp, p.span.1, p.span.1, b);
            splice(
                &mut self.sp,
                p.sub_count.0,
                p.sub_count.1,
                count_bytes(p.folders.len() + 1),
            );
        }
        rec_at(self.root_rec()?, parent)?.folders.push(FolderRec {
            header: Record::new(header),
            name: Record::new(bytes),
            props,
            files: Vec::new(),
            folders: Vec::new(),
        });
        folder_at(&mut self.model.root, parent)?
            .folders
            .push(Folder {
                name: name.into(),
                ..Folder::default()
            });
        Ok(())
    }

    fn empty_folder(&mut self, path: &[usize]) -> Result<()> {
        if path.is_empty() {
            return Err(refuse("the project's top folder stays"));
        }
        let f = folder_at(&mut self.model.root, path)?;
        let (n, s, name) = (f.windows.len(), f.folders.len(), f.name.clone());
        let listed = rec_at(self.root_rec()?, path)?.files.len();
        if n > 0 || listed > 0 || s > 0 {
            return Err(refuse(format!(
                "folder {name:?} is not empty; move or delete what it holds first"
            )));
        }
        Ok(())
    }

    fn delete_folder(&mut self, path: &[usize]) -> Result<FolderRec> {
        self.empty_folder(path)?;
        let (&last, parent) = path.split_last().expect("checked");
        let was_current = rec_at(self.root_rec()?, path)?
            .header
            .payload
            .get(FOLDER_CURRENT)
            == Some(&1);
        if let Some(r) = self.root_node() {
            let p = node_at(r, parent)?;
            let n = node_at(r, path)?;
            splice(&mut self.sp, n.span.0, n.span.1, Vec::new());
            splice(
                &mut self.sp,
                p.sub_count.0,
                p.sub_count.1,
                count_bytes(p.folders.len() - 1),
            );
            if was_current {
                let mut h = p.header.payload.clone();
                if h.len() > FOLDER_CURRENT {
                    h[FOLDER_CURRENT] = 1;
                    self.token(&p.header, &h)?;
                }
            }
        }
        let p = rec_at(self.root_rec()?, parent)?;
        let gone = p.folders.remove(last);
        if was_current && let Some(b) = p.header.payload.get_mut(FOLDER_CURRENT) {
            *b = 1;
        }
        folder_at(&mut self.model.root, parent)?
            .folders
            .remove(last);
        Ok(gone)
    }

    fn move_folder(&mut self, path: &[usize], to: &[usize]) -> Result<()> {
        self.empty_folder(path)?;
        let (&last, parent) = path.split_last().expect("checked");
        if to == parent || to.starts_with(path) {
            return Err(refuse("the folder is there already"));
        }
        let name = folder_at(&mut self.model.root, path)?.name.clone();
        self.folder_name_bytes(to, None, &name)?;
        if let Some(r) = self.root_node() {
            let p = node_at(r, parent)?;
            let n = node_at(r, path)?;
            let d = node_at(r, to)?;
            let bytes = self.pe.bytes[n.span.0..n.span.1].to_vec();
            splice(&mut self.sp, n.span.0, n.span.1, Vec::new());
            splice(&mut self.sp, d.span.1, d.span.1, bytes);
            // When the destination holds the source's parent, or the other way round, their
            // counts are still two different places.
            splice(
                &mut self.sp,
                p.sub_count.0,
                p.sub_count.1,
                count_bytes(p.folders.len() - 1),
            );
            splice(
                &mut self.sp,
                d.sub_count.0,
                d.sub_count.1,
                count_bytes(d.folders.len() + 1),
            );
        }
        // Where the destination is once the folder is out.
        let mut to = to.to_vec();
        if to.len() > parent.len() && to.starts_with(parent) && to[parent.len()] > last {
            to[parent.len()] -= 1;
        }
        let gone = rec_at(self.root_rec()?, parent)?.folders.remove(last);
        rec_at(self.root_rec()?, &to)?.folders.push(gone);
        let gone = folder_at(&mut self.model.root, parent)?
            .folders
            .remove(last);
        folder_at(&mut self.model.root, &to)?.folders.push(gone);
        Ok(())
    }

    /// Takes a window's or note's entry out of the model folder that holds it.
    fn take_window(f: &mut Folder, id: WindowId) -> Option<Window> {
        if let Some(i) = f.windows.iter().position(|w| w.id() == id) {
            return Some(f.windows.remove(i));
        }
        f.folders.iter_mut().find_map(|s| Self::take_window(s, id))
    }

    /// Adds the entry `key` to folder `path` of the tree, after its other entries.
    fn add_leaf(&mut self, path: &[usize], key: (u32, u32), bytes: Option<Vec<u8>>) -> Result<()> {
        if let Some(r) = self.root_node() {
            let n = node_at(r, path)?;
            let bytes = bytes.unwrap_or_else(|| {
                let mut b = vec![0u8];
                b.extend(encode::token_record(&leaf_data(key.0, key.1)));
                b.push(0);
                b
            });
            splice(&mut self.sp, n.leaves_end, n.leaves_end, bytes);
            splice(
                &mut self.sp,
                n.leaf_count.0,
                n.leaf_count.1,
                count_bytes(n.leaves.len() + 1),
            );
        }
        rec_at(self.root_rec()?, path)?.files.push(LeafRec {
            pre: Record::new(Vec::new()),
            data: Record::new(leaf_data(key.0, key.1)),
        });
        Ok(())
    }

    /// Takes the entry at `k` of folder `path` out of the tree; returns its `.opju` bytes.
    fn cut_leaf(&mut self, path: &[usize], k: usize) -> Result<Option<Vec<u8>>> {
        let mut bytes = None;
        if let Some(r) = self.root_node() {
            let n = node_at(r, path)?;
            let (a, b) = n.leaf_spans[k];
            bytes = Some(self.pe.bytes[a..b].to_vec());
            splice(&mut self.sp, a, b, Vec::new());
            splice(
                &mut self.sp,
                n.leaf_count.0,
                n.leaf_count.1,
                count_bytes(n.leaves.len() - 1),
            );
        }
        rec_at(self.root_rec()?, path)?.files.remove(k);
        Ok(bytes)
    }

    /// The tree entry of a window or note, and the key the tree would name it by.
    fn entry(&mut self, id: WindowId) -> Result<Entry> {
        let key = match self.window(id)? {
            Window::Note(_) => {
                let j = self.note(id)?;
                (LEAF_NOTE, self.note_index(j))
            }
            _ => (0, self.win(id)? as u32),
        };
        let mut path = Vec::new();
        let at = find_leaf(self.root_rec()?, key, &mut path);
        Ok((key, at.map(|k| (path, k))))
    }

    /// Where an entry added to folder `path` lands among the folder's windows as the reader
    /// lists them: after those the folder's entries name.
    fn place(&mut self, path: &[usize]) -> Result<usize> {
        let keys: Vec<(u32, u32)> = rec_at(self.root_rec()?, path)?
            .files
            .iter()
            .filter_map(|l| leaf(&l.data))
            .collect();
        let ids: Vec<WindowId> = keys.into_iter().map(|k| self.leaf_id(k)).collect();
        let f = folder_at(&mut self.model.root, path)?;
        Ok(f.windows.iter().filter(|w| ids.contains(&w.id())).count())
    }

    fn move_window(&mut self, id: WindowId, to: &[usize]) -> Result<()> {
        let (key, at) = self.entry(id)?;
        let from = at.as_ref().map_or_else(Vec::new, |a| a.0.clone());
        if from == to {
            return Err(refuse("the window is in that folder already"));
        }
        folder_at(&mut self.model.root, to)?;
        let pos = self.place(to)?;
        let bytes = match at {
            Some((path, k)) => self.cut_leaf(&path, k)?,
            None => None,
        };
        self.add_leaf(to, key, bytes)?;
        let w = Self::take_window(&mut self.model.root, id)
            .ok_or_else(|| refuse("the window is not in the project"))?;
        folder_at(&mut self.model.root, to)?.windows.insert(pos, w);
        Ok(())
    }

    // -- adding and deleting ------------------------------------------------------------------

    /// Notes are copied from a note of the file.
    fn new_note(&mut self, folder: &[usize], name: &str, text: &str) -> Result<()> {
        check_name(name)?;
        self.no_loose_books()?;
        if self.pe.has_index() {
            return Err(refuse(
                "a new note: this file ends with a search index, which the writer cannot update",
            ));
        }
        if self.taken(name, WindowId::NONE) {
            return Err(refuse(format!("a window named {name:?} exists already")));
        }
        let notes = self.rf.notes.clone().unwrap_or_default();
        // After the last note window, so that no note's number changes.
        let Some(j) = notes.iter().rposition(is_window_note) else {
            return Err(refuse(
                "the file holds no note window to copy, and Exodus does not make one up from a layout it has not seen in this file",
            ));
        };
        let tpl = &notes[j];
        let mut h = tpl.header.payload.clone();
        Self::set_modified(&mut h, 0x20);
        Self::set_modified(&mut h, NOTE_MODIFIED);
        if h.len() >= NOTE_PREFIX + 4 {
            for at in NOTE_CARET {
                put_u32(&mut h, at, 0)?;
            }
            put_u32(&mut h, NOTE_PREFIX, 0)?;
        }
        let mut label = self.encode("note name", name)?;
        label.push(0);
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let mut c = self.encode("note text", &text)?;
        c.push(0);
        let index = self.note_index(notes.len());
        let pos = self.place(folder)?;
        if let Some(t) = self.tree() {
            let n = &t.notes[j];

            let mut b = encode::token_record(&h);
            b.extend(name_slot(&label));
            b.extend(encode::raw_record(&c));
            b.extend_from_slice(&self.pe.bytes[n.extra.offset..n.extra.end]);
            splice(&mut self.sp, n.extra.end, n.extra.end, b);
        }
        self.rf.notes.as_mut().expect("notes").insert(
            j + 1,
            NoteRec {
                header: Record::new(h),
                label: Record::new(label),
                contents: Record::new(c),
            },
        );
        self.add_leaf(folder, (LEAF_NOTE, index), None)?;
        let id = WindowId((self.rf.windows.len() + j + 2) as u32);
        folder_at(&mut self.model.root, folder)?.windows.insert(
            pos,
            Window::Note(Note {
                id,
                name: name.into(),
                text,
            }),
        );
        Ok(())
    }

    fn delete_note(&mut self, id: WindowId) -> Result<()> {
        self.no_loose_books()?;
        let j = self.note(id)?;
        let (_, at) = self.entry(id)?;
        if let Some((path, k)) = at {
            self.cut_leaf(&path, k)?;
        }
        self.reindex(LEAF_NOTE, self.note_index(j))?;
        if let Some(t) = self.tree() {
            let n = &t.notes[j];
            splice(&mut self.sp, n.header.offset, n.extra.end, Vec::new());
        }
        let count = self.rf.notes.as_ref().map_or(0, Vec::len) as u32;
        self.rf.notes.as_mut().expect("notes").remove(j);
        Self::take_window(&mut self.model.root, id);
        self.ids.insert(id, None);
        for k in id.0 + 1..=self.rf.windows.len() as u32 + count {
            self.ids.insert(WindowId(k), Some(WindowId(k - 1)));
        }
        Ok(())
    }

    /// The entries of one kind after index `gone` move down by one.
    fn reindex(&mut self, kind: u32, gone: u32) -> Result<()> {
        fn go(
            f: &mut FolderRec,
            n: Option<&FolderNode>,
            kind: u32,
            gone: u32,
            out: &mut Vec<(Rec, Vec<u8>)>,
            removed: &[usize],
        ) {
            let _ = removed;
            // Entries of the node and of the record tree match by their key: the record tree
            // may already have lost the deleted one.
            if let Some(n) = n {
                for r in &n.leaves {
                    if let (Some(k), Some(i)) = (u32_at(&r.payload, 0), u32_at(&r.payload, 4))
                        && k == kind
                        && i > gone
                    {
                        out.push((r.clone(), leaf_data(k, i - 1)));
                    }
                }
            }
            for l in &mut f.files {
                if let Some((k, i)) = leaf(&l.data)
                    && k == kind
                    && i > gone
                {
                    l.data.payload = leaf_data(k, i - 1);
                }
            }
            for (i, s) in f.folders.iter_mut().enumerate() {
                go(
                    s,
                    n.and_then(|n| n.folders.get(i)),
                    kind,
                    gone,
                    out,
                    removed,
                );
            }
        }
        let node = self.root_node();
        let mut changed = Vec::new();
        go(self.root_rec()?, node, kind, gone, &mut changed, &[]);
        for (r, data) in changed {
            self.token(&r, &data)?;
        }
        Ok(())
    }

    /// A layout page places windows by name, and Exodus does not rewrite those names.
    fn no_layout_page(&self) -> Result<()> {
        if self.rf.windows.iter().any(|w| {
            w.header
                .payload
                .get(WIN_STATE)
                .is_some_and(|b| b & !0x03 == LAYOUT_PAGE)
        }) {
            return Err(refuse(
                "the project has a layout page, which places windows by name; Exodus does not delete windows or sheets beside one",
            ));
        }
        Ok(())
    }

    /// Gives the datasets after the removed ones their new numbers in every column record and
    /// every plot; refused where a number is not one the reader resolves.
    fn renumber_datasets(&mut self, gone: &[usize]) -> Result<()> {
        let Some(&first) = gone.first() else {
            return Ok(());
        };
        let new_id = |id: u16| -> Option<u16> {
            let d = usize::from(id).checked_sub(1)?;
            if d < first || gone.contains(&d) {
                return None;
            }
            Some(id - gone.iter().filter(|&&g| g < d).count() as u16)
        };
        // The datasets the model's plots name: only their numbers are checked by the read back.
        let by_ref = column_datasets(&self.rf, self.pe.graph.cp)?;
        for w in 0..self.rf.windows.len() {
            let window = self.pe.before.project.root.window(WindowId(w as u32 + 1));
            let graph = matches!(window, Some(Window::Graph(_)));
            let mut seen = HashSet::new();
            if let Some(Window::Graph(g)) = window {
                let mut g = g.clone();
                g.refs_mut(&mut |r| {
                    if let Some(&d) = by_ref.get(r) {
                        seen.insert(d);
                    }
                });
            }
            for l in 0..self.rf.windows[w].layers.len() {
                for c in 0..self.rf.windows[w].layers[l].curves.len() {
                    let mut h = self.rf.windows[w].layers[l].curves[c]
                        .header
                        .payload
                        .clone();
                    let mut changed = false;
                    let fields: &[usize] = if graph {
                        &[PLOT_Y, PLOT_X]
                    } else {
                        &[CURVE_DS]
                    };
                    for &at in fields {
                        let Some(id) = u16_at(&h, at) else { continue };
                        let Some(n) = new_id(id) else { continue };
                        if graph && !seen.contains(&(usize::from(id) - 1)) {
                            return Err(refuse(format!(
                                "{} holds a reference to data that Exodus does not decode, so the numbers cannot be checked after deleting",
                                window.map_or("a graph", Window::name)
                            )));
                        }
                        put_u16(&mut h, at, n)?;
                        changed = true;
                    }
                    if changed {
                        if let Some(t) = self.tree() {
                            self.token(&t.windows[w].layers[l].curves[c].header, &h)?;
                        }
                        self.rf.windows[w].layers[l].curves[c].header.payload = h;
                    }
                }
            }
        }
        Ok(())
    }

    fn delete_window(&mut self, id: WindowId) -> Result<()> {
        if matches!(self.window(id)?, Window::Note(_)) {
            return self.delete_note(id);
        }
        let w = self.win(id)?;
        let window = self.window(id)?;
        let (name, matrix) = (
            window.name().to_string(),
            matches!(window, Window::Matrix(_)),
        );
        let book = matrix || matches!(window, Window::Workbook(_));
        // A graph holds no data, so the books with no window keep their datasets.
        if book {
            self.no_loose_books()?;
        }
        if self.rf.windows.len() == 1 {
            return Err(refuse("the project's only window stays"));
        }
        if self.taken(&name, id) {
            return Err(refuse(format!(
                "two windows are named {name:?}; which data belongs to this one cannot be told"
            )));
        }
        self.no_layout_page()?;
        let ds = if book {
            self.pe.datasets_named(&name, matrix)
        } else {
            HashSet::new()
        };
        let plots = self.pe.plotting(&self.rf, &ds, id, None);
        if !plots.is_empty() {
            return Err(refuse(format!(
                "{} plot{} {name}; delete {} first",
                list(&plots),
                if plots.len() == 1 { "s" } else { "" },
                if plots.len() == 1 { "it" } else { "them" }
            )));
        }
        let own = Own {
            window: Some(w),
            datasets: ds.clone(),
            layer: None,
        };
        if let Some(h) = self.pe.haystacks(&self.rf, &own).iter().find(|h| {
            h.window != Some(w)
                && !ds
                    .iter()
                    .any(|&d| h.what == format!("dataset {}", self.pe.graph.ds_names[d]))
                && contains_name(&h.bytes, name.as_bytes())
        }) {
            return Err(refuse(format!(
                "{} refers to {name} by name (a formula, link or stored analysis)",
                h.what
            )));
        }
        let mut gone: Vec<usize> = ds.into_iter().collect();
        gone.sort_unstable();
        self.renumber_datasets(&gone)?;
        let (_, at) = self.entry(id)?;
        if let Some((path, k)) = at {
            self.cut_leaf(&path, k)?;
        }
        self.reindex(0, w as u32)?;
        if let Some(t) = self.tree() {
            let n = &t.windows[w];
            splice(&mut self.sp, n.header.offset, n.tail.end, Vec::new());
            self.cut = Some((n.header.offset, n.tail.end));
            for &d in &gone {
                let n = &t.datasets[d];
                let end = n.extras.last().map_or(n.blob.0 + n.blob.1, |e| e.end);
                splice(&mut self.sp, n.header.offset, end, Vec::new());
            }
        }
        for &d in gone.iter().rev() {
            self.rf.datasets.remove(d);
        }
        self.rf.windows.remove(w);
        Self::take_window(&mut self.model.root, id);
        let top = self.pe.before.project.root.max_window_id().0;
        self.ids.insert(id, None);
        for k in id.0 + 1..=top {
            self.ids.insert(WindowId(k), Some(WindowId(k - 1)));
        }
        Ok(())
    }

    fn delete_sheet(&mut self, book: WindowId, sheet: usize) -> Result<()> {
        self.no_loose_books()?;
        let w = self.win(book)?;
        let Window::Workbook(b) = self.window(book)? else {
            return Err(refuse("only a workbook's sheets can be deleted"));
        };
        let (book_name, n) = (b.name.clone(), b.sheets.len());
        let name = b
            .sheets
            .get(sheet)
            .ok_or_else(|| refuse("no such sheet"))?
            .name
            .clone();
        if n < 2 {
            return Err(refuse(format!(
                "{name} is the only sheet of {book_name}; delete the workbook instead"
            )));
        }
        if n != self.rf.windows[w].layers.len() {
            return Err(refuse("the sheets of this book cannot be told apart"));
        }
        if self.taken(&book_name, book) {
            return Err(refuse(format!(
                "two windows are named {book_name:?}; which data belongs to this one cannot be told"
            )));
        }
        self.no_layout_page()?;
        let layer = layer_of(&self.rf.windows[w], sheet);
        let ds: HashSet<usize> = self.rf.windows[w].layers[layer]
            .curves
            .iter()
            .filter_map(|c| usize::from(u16_at(&c.header.payload, CURVE_DS)?).checked_sub(1))
            .filter(|&d| d < self.rf.datasets.len())
            .collect();
        let plots = self.pe.plotting(&self.rf, &ds, book, Some(&name));
        if !plots.is_empty() {
            return Err(refuse(format!(
                "{} plot{} {book_name}, sheet {name}; delete {} first",
                list(&plots),
                if plots.len() == 1 { "s" } else { "" },
                if plots.len() == 1 { "it" } else { "them" }
            )));
        }
        let own = Own {
            window: Some(w),
            datasets: ds.clone(),
            layer: Some(layer),
        };
        if let Some(h) = self.pe.haystacks(&self.rf, &own).iter().find(|h| {
            !(h.window == Some(w) && h.layer == Some(layer))
                && contains_name(&h.bytes, name.as_bytes())
                && contains_name(&h.bytes, book_name.as_bytes())
        }) {
            return Err(refuse(format!(
                "{} refers to sheet {name} (a formula, link or stored analysis)",
                h.what
            )));
        }
        if let Some(c) = b
            .sheets
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != sheet)
            .flat_map(|(_, s)| &s.columns)
            .find(|c| {
                c.formula
                    .as_ref()
                    .is_some_and(|f| contains_name(f.stored().as_bytes(), name.as_bytes()))
            })
        {
            return Err(refuse(format!(
                "the formula of column {} reads sheet {name}",
                c.name
            )));
        }
        // Sheet numbers must run from 0 for the sheet number to move down.
        let index: Vec<u8> = self.rf.windows[w]
            .layers
            .iter()
            .map(|l| l.header.payload.get(LAYER_INDEX).copied().unwrap_or(255))
            .collect();
        let me = index[layer];
        let mut sorted = index.clone();
        sorted.sort_unstable();
        if sorted != (0..n as u8).collect::<Vec<_>>() {
            return Err(refuse("the sheet numbers of this book do not run from 0"));
        }
        // The `@N` of the later sheets' dataset names is their sheet number.
        let mut renames: Vec<(usize, String, String)> = Vec::new();
        for (l, &k) in self.rf.windows[w].layers.iter().zip(&index) {
            if k <= me {
                continue;
            }
            let suffix = format!("@{}", u16::from(k) + 1);
            for c in &l.curves {
                let Some(d) = u16_at(&c.header.payload, CURVE_DS)
                    .and_then(|id| usize::from(id).checked_sub(1))
                    .filter(|&d| d < self.pe.graph.ds_names.len())
                else {
                    continue;
                };
                let old = self.pe.graph.ds_names[d].clone();
                let stem = old.strip_suffix(&suffix).ok_or_else(|| {
                    refuse(format!(
                        "dataset {old} is not named after its sheet's number"
                    ))
                })?;
                let new = if k == 1 {
                    stem.to_string()
                } else {
                    format!("{stem}@{k}")
                };
                renames.push((d, old, new));
            }
        }
        if !renames.is_empty() {
            let own = Own {
                window: Some(w),
                datasets: renames.iter().map(|r| r.0).collect(),
                layer: None,
            };
            let hay = self.pe.haystacks(&self.rf, &own);
            if let Some((h, old)) = renames.iter().find_map(|(_, old, _)| {
                hay.iter()
                    .find(|h| h.bytes.windows(old.len()).any(|x| x == old.as_bytes()))
                    .map(|h| (h, old))
            }) {
                return Err(refuse(format!(
                    "{} refers to {old} by name, which deleting the sheet would change",
                    h.what
                )));
            }
        }
        for (d, _, new) in renames {
            let mut h = self.rf.datasets[d].header.payload.clone();
            let f = h
                .get_mut(DS_NAME_OFF..DS_NAME_OFF + DS_NAME_LEN)
                .ok_or_else(|| refuse("a dataset header is too short"))?;
            f.fill(0);
            f[..new.len()].copy_from_slice(new.as_bytes());
            if let Some(t) = self.tree() {
                self.token(&t.datasets[d].header, &h)?;
            }
            self.rf.datasets[d].header.payload = h;
        }
        let mut gone: Vec<usize> = ds.into_iter().collect();
        gone.sort_unstable();
        self.renumber_datasets(&gone)?;
        for (l, &k) in index.iter().enumerate() {
            if k <= me {
                continue;
            }
            let mut h = self.rf.windows[w].layers[l].header.payload.clone();
            h[LAYER_INDEX] = k - 1;
            if let Some(t) = self.tree() {
                let r = &t.windows[w].layers[l].header;
                let mut raw = r.payload.clone();
                if let Some(x) = raw.get_mut(LAYER_INDEX) {
                    *x = k - 1;
                }
                self.token(r, &raw)?;
            }
            self.rf.windows[w].layers[l].header.payload = h;
        }
        if let Some(t) = self.tree() {
            let l = &t.windows[w].layers[layer];
            splice(&mut self.sp, l.header.offset, l.tail.end, Vec::new());
            for &d in &gone {
                let n = &t.datasets[d];
                let end = n.extras.last().map_or(n.blob.0 + n.blob.1, |e| e.end);
                splice(&mut self.sp, n.header.offset, end, Vec::new());
            }
        }
        for &d in gone.iter().rev() {
            self.rf.datasets.remove(d);
        }
        self.rf.windows[w].layers.remove(layer);
        if let Window::Workbook(b) = self.model_window(book)? {
            b.sheets.remove(sheet);
        }
        Ok(())
    }

    fn run(&mut self, op: &TreeEdit) -> Result<()> {
        match op {
            TreeEdit::LongName { id, long } => self.long_name(*id, long),
            TreeEdit::ShortName { id, name } => self.short_name(*id, name),
            TreeEdit::ColumnName {
                book,
                sheet,
                column,
                name,
            } => self.column_name(*book, *sheet, column, name),
            TreeEdit::SheetName { book, sheet, name } => self.sheet_name(*book, *sheet, name),
            TreeEdit::FolderName { path, name } => self.folder_name(path, name),
            TreeEdit::NewFolder { parent, name } => self.new_folder(parent, name),
            TreeEdit::MoveFolder { path, to } => self.move_folder(path, to),
            TreeEdit::DeleteFolder { path } => self.delete_folder(path).map(|_| ()),
            TreeEdit::MoveWindow { id, to } => self.move_window(*id, to),
            TreeEdit::NoteText { id, text } => self.note_text(*id, text),
            TreeEdit::NewNote { folder, name, text } => self.new_note(folder, name, text),
            TreeEdit::DeleteWindow { id } => self.delete_window(*id),
            TreeEdit::DeleteSheet { book, sheet } => self.delete_sheet(*book, *sheet),
            TreeEdit::DuplicateBook { .. }
            | TreeEdit::DuplicateSheet { .. }
            | TreeEdit::NewBook { .. }
            | TreeEdit::DuplicateGraph { .. }
            | TreeEdit::DeleteWithGraphs { .. } => Err(refuse("not a change of records")),
        }
    }

    /// The new bytes, read back and compared.
    fn finish(mut self) -> Result<Applied> {
        let pe = self.pe;
        if !self.ids.is_empty() {
            let ids = self.ids.clone();
            renumber_ids(&mut self.model, &ids);
        }
        // The tree-head number counts the bytes of the tree.
        let old_len = match &pe.backend {
            Backend::Opj(_) => RecordFile::parse(&pe.bytes)?
                .tree
                .map(|t| folder_len(&t.root)),
            Backend::Opju(..) => None,
        };
        if let (Some(old), Some(t)) = (old_len, self.rf.tree.as_mut()) {
            let new = folder_len(&t.root);
            if old != new {
                let v = u32_at(&t.pre1.payload, 0)
                    .filter(|_| t.pre1.payload.len() == 4)
                    .ok_or_else(|| refuse("the project tree does not state its size"))?;
                let v = i64::from(v) + new as i64 - old as i64;
                t.pre1.payload = (v as u32).to_le_bytes().to_vec();
            }
        }
        let out = match &pe.backend {
            Backend::Opj(_) => self.rf.to_bytes(),
            Backend::Opju(o, tail) => {
                let t = o.tree();
                let root = t.root.as_ref().ok_or_else(|| refuse("no project tree"))?;
                let delta: i64 = self
                    .sp
                    .iter()
                    .filter(|s| s.start >= root.span.0 && s.start <= root.span.1)
                    .map(|s| s.bytes.len() as i64 - (s.end - s.start) as i64)
                    .sum();
                if delta != 0 {
                    let v = u32_at(&pe.bytes, t.size_at)
                        .ok_or_else(|| refuse("the project tree does not state its size"))?;
                    let v = (i64::from(v) + delta) as u32;
                    splice(
                        &mut self.sp,
                        t.size_at,
                        t.size_at + 4,
                        v.to_le_bytes().to_vec(),
                    );
                }
                splice_opju(&pe.bytes, t, tail, std::mem::take(&mut self.sp), self.cut)?
            }
        };
        self.verify(&out).map_err(|e| {
            let e = e.to_string();
            let why = e.rsplit("edit refused: ").next().unwrap_or_default();
            refuse(format!(
                "this cannot be done safely in this file: the result would not read back as intended ({why})"
            ))
        })?;
        Ok(Applied {
            bytes: out,
            ids: self.ids,
        })
    }

    fn verify(&self, out: &[u8]) -> Result<()> {
        let pe = self.pe;
        let (back, got) = exodus_model::host::beside(
            || crate::read_project(out),
            || match &pe.backend {
                Backend::Opj(_) => RecordFile::parse(out),
                Backend::Opju(..) => {
                    let o = Opju::parse(out)?;
                    if let Some(e) = &o.tree().stopped {
                        return Err(refuse(format!("the written file does not walk: {e}")));
                    }
                    Ok(crate::opju_project::record_file(&o))
                }
            },
        );
        let got = got?;
        let want = &self.rf;
        let what = if got.datasets != want.datasets {
            Some("datasets")
        } else if got.windows != want.windows {
            Some("windows")
        } else if got.notes != want.notes {
            Some("notes")
        } else if got.tree.as_ref().map(|t| &t.root) != want.tree.as_ref().map(|t| &t.root) {
            Some("project tree")
        } else if got.parameters != want.parameters || got.global != want.global {
            Some("header")
        } else if matches!(pe.backend, Backend::Opj(_))
            && (got.tail != want.tail || got.tree != want.tree)
        {
            Some("end")
        } else {
            None
        };
        if let Some(what) = what {
            return Err(refuse(format!(
                "the written {what} differ from the edited ones"
            )));
        }
        let back = back?;
        same_project(&self.model, &back.project)?;
        // No warning the old file did not give.
        let fix = |s: &str| match &self.renamed {
            Some((a, b)) => s.replace(b.as_str(), a.as_str()),
            None => s.to_string(),
        };
        let old: HashSet<String> = pe
            .before
            .warnings
            .iter()
            .map(|w| w.message.clone())
            .collect();
        let more = back.warnings.len() > pe.before.warnings.len();
        if let Some(w) = back
            .warnings
            .iter()
            .find(|w| !old.contains(&fix(&w.message)))
            && (more || self.renamed.is_none())
        {
            return Err(refuse(format!(
                "read back, a new warning: {}: {}",
                w.subject, w.message
            )));
        }
        Ok(())
    }
}

/// The two projects are one, matrices and pictures compared by their bits.
fn same_project(want: &Project, have: &Project) -> Result<()> {
    let (mut want, mut have) = (want.clone(), have.clone());
    let mut problems = Vec::new();
    compare_columns(&want.root, &have.root, &mut problems);
    if let Some((c, rows)) = problems.first() {
        return Err(refuse(format!(
            "read back: column {}!{}!{} holds other cells (rows {:?})",
            c.book,
            c.sheet,
            c.column,
            &rows[..rows.len().min(5)]
        )));
    }
    blank_columns(&mut want.root);
    blank_columns(&mut have.root);
    let (mut ma, mut mb) = (Vec::new(), Vec::new());
    take_matrix_values(&mut want.root, &mut ma);
    take_matrix_values(&mut have.root, &mut mb);
    let bits = |v: &[Vec<f64>]| -> Vec<Vec<u64>> {
        v.iter()
            .map(|m| m.iter().map(|x| x.to_bits()).collect())
            .collect()
    };
    let (mut pa, mut pb) = (Vec::new(), Vec::new());
    take_picture_pixels(&mut want.root, &mut pa);
    take_picture_pixels(&mut have.root, &mut pb);
    if bits(&ma) != bits(&mb) || pa != pb {
        return Err(refuse("read back: matrix values or pictures differ"));
    }
    let (a, b) = (format!("{want:#?}"), format!("{have:#?}"));
    if a != b {
        let line = a
            .lines()
            .zip(b.lines())
            .find(|(x, y)| x != y)
            .map_or_else(String::new, |(x, y)| {
                format!(": {} became {}", x.trim(), y.trim())
            });
        return Err(refuse(format!("read back: the project differs{line}")));
    }
    Ok(())
}

/// Applies the splices, moves the offsets after the tree and drops the thumbnail of a removed
/// window.
fn splice_opju(
    src: &[u8],
    t: &Tree,
    tail: &Tail,
    mut sp: Vec<Splice>,
    cut: Option<(usize, usize)>,
) -> Result<Vec<u8>> {
    // Entries of the thumbnail table that pointed into a removed window.
    let gone: Vec<bool> = tail
        .entries
        .iter()
        .map(|&(_, off, _)| cut.is_some_and(|(a, b)| (a..b).contains(&(off as usize))))
        .collect();
    let dropped = gone.iter().filter(|&&g| g).count();
    if tail
        .table
        .is_some_and(|table| sp.iter().any(|s| s.end > table) || t.end > table + 8)
    {
        return Err(refuse(
            "the project tree runs into the thumbnail table; its end cannot be told",
        ));
    }
    if dropped > 0 {
        let table = tail.table.ok_or_else(|| refuse("no thumbnail table"))?;
        let n = tail.entries.len() - dropped;
        let mut head = (n as u64).to_le_bytes().to_vec();
        head.extend(0u32.to_le_bytes());
        head.extend((16 * n as u32).to_le_bytes());
        splice(&mut sp, table, table + 16, head);
        for (e, &g) in tail.entries.iter().zip(&gone) {
            if g {
                splice(&mut sp, e.0, e.0 + 16, Vec::new());
            }
        }
    }
    // Inserts at a place come before what replaces the bytes from there.
    sp.sort_by_key(|s| (s.start, s.end));
    let mut out = Vec::with_capacity(src.len() + 1024);
    let mut pos = 0;
    let mut shifts: Vec<(usize, i64)> = Vec::new();
    let mut delta = 0i64;
    for s in &sp {
        if s.start < pos || s.end > src.len() {
            return Err(refuse("changes overlap"));
        }
        out.extend_from_slice(&src[pos..s.start]);
        out.extend_from_slice(&s.bytes);
        delta += s.bytes.len() as i64 - (s.end - s.start) as i64;
        shifts.push((s.end, delta));
        pos = s.end;
    }
    out.extend_from_slice(&src[pos..]);
    let map = |x: usize| -> Result<usize> {
        if sp.iter().any(|s| s.start < x && x < s.end) {
            return Err(refuse("an offset points into a changed record"));
        }
        let d = shifts
            .iter()
            .rev()
            .find(|(end, _)| *end <= x)
            .map_or(0, |(_, d)| *d);
        usize::try_from(x as i64 + d).map_err(|_| refuse("offset below 0"))
    };
    let mut put = |at: usize, v: usize| -> Result<()> {
        let at = map(at)?;
        out.get_mut(at..at + 8)
            .ok_or_else(|| refuse("offset field outside the output"))?
            .copy_from_slice(&(v as u64).to_le_bytes());
        Ok(())
    };
    if let Some(table) = tail.table {
        put(tail.field, map(table)?)?;
    }
    for (&(at, off, _), &g) in tail.entries.iter().zip(&gone) {
        if !g {
            put(at, map(off as usize)?)?;
        }
    }
    if let Some((at, off)) = tail.index {
        put(at, map(off as usize)?)?;
    }
    Ok(out)
}

/// A copy of a sheet's columns for a new sheet.
fn copy_columns(s: &Worksheet, dates: &[ColumnRef], book: &str) -> Result<Vec<NewColumn>> {
    s.columns
        .iter()
        .map(|c| {
            if !c.mask.is_empty() || c.mask.is_unreadable() {
                return Err(refuse(format!(
                    "column {} of {book} has masked points, which a copy would lose",
                    c.name
                )));
            }
            Ok(NewColumn {
                name: c.name.clone(),
                designation: c.designation,
                data: c.data.clone(),
                long_name: c.long_name.clone(),
                units: c.units.clone(),
                comments: c.comments.clone(),
                date: dates
                    .iter()
                    .any(|d| d.book == book && d.sheet == s.name && d.column == c.name),
                width: c.width,
                hidden: c.hidden,
                sampling: c.sampling,
            })
        })
        .collect()
}

/// Sets the formulas of copied columns (sheet, column) on the sheets just written into `book`.
fn write_formulas(
    bytes: Vec<u8>,
    book: WindowId,
    formulas: &[(String, String, SetFormula)],
) -> Result<Vec<u8>> {
    if formulas.is_empty() {
        return Ok(bytes);
    }
    let mut pe = ProjectEdit::open(bytes)?;
    let Some(name) = pe.project().root.window(book).map(|w| w.name().to_string()) else {
        return Err(refuse("the copy was not written"));
    };
    for (sheet, column, formula) in formulas {
        let c = ColumnRef {
            book_id: book,
            book: name.clone(),
            sheet: sheet.clone(),
            column: column.clone(),
        };
        pe.set_column_formula(&c, Some(formula)).map_err(|e| {
            refuse(format!(
                "a copy would lose the formula of column {column}: {e}"
            ))
        })?;
    }
    pe.to_bytes()
}

/// New and duplicated books and sheets, through [`ProjectEdit::add_workbook`] and
/// [`ProjectEdit::add_sheet`].
fn add(bytes: Vec<u8>, op: &TreeEdit) -> Result<Applied> {
    let ((stored, dates), pe) = exodus_model::host::beside(
        || {
            exodus_model::host::beside(
                || crate::read_project_stored(&bytes),
                || date_columns(&bytes),
            )
        },
        || ProjectEdit::open(bytes.clone()),
    );
    let stored = stored?.project;
    let mut pe = pe?;
    let taken: HashSet<String> = pe
        .project()
        .root
        .all_windows()
        .iter()
        .map(|w| w.name().to_lowercase())
        .chain(
            pe.graph
                .windows
                .iter()
                .map(|w| window_name(&w.header.payload, pe.graph.cp).to_lowercase()),
        )
        .collect();
    let free = || {
        (1..)
            .map(|n| format!("Book{n}"))
            .find(|n| !taken.contains(&n.to_lowercase()))
            .expect("a free name")
    };
    let path_names = |p: &Project, path: &[usize]| -> Result<Vec<String>> {
        let mut f = &p.root;
        let mut out = Vec::new();
        for &i in path {
            f = f
                .folders
                .get(i)
                .ok_or_else(|| refuse("that folder is not in the project"))?;
            out.push(f.name.clone());
        }
        Ok(out)
    };
    fn folder_of(f: &Folder, id: WindowId, at: &mut Vec<String>) -> bool {
        f.windows.iter().any(|w| w.id() == id)
            || f.folders.iter().any(|s| {
                at.push(s.name.clone());
                let hit = folder_of(s, id, at);
                if !hit {
                    at.pop();
                }
                hit
            })
    }
    let book = |id: WindowId| match stored.root.window(id) {
        Some(Window::Workbook(b)) => Ok(b),
        _ => Err(refuse("only workbooks and sheets can be duplicated")),
    };
    let n_windows = pe.graph.windows.len() as u32;
    let top = pe.project().root.max_window_id().0;
    let mut ids = BTreeMap::new();
    let mut formulas: Vec<(String, String, SetFormula)> = Vec::new();
    let mut keep = |sheet: &str, s: &Worksheet| {
        for c in &s.columns {
            if let Some(f) = &c.formula {
                formulas.push((sheet.to_string(), c.name.clone(), (**f).clone()));
            }
        }
    };
    let added_window = match op {
        TreeEdit::NewBook { folder } => {
            let path = path_names(pe.project(), folder)?;
            let column = |name: &str, designation| NewColumn {
                name: name.into(),
                designation,
                data: ColumnData::Numeric(Vec::new()),
                long_name: String::new(),
                units: String::new(),
                comments: String::new(),
                date: false,
                width: 0,
                hidden: false,
                sampling: None,
            };
            pe.add_workbook(
                &free(),
                "",
                &path,
                &[NewSheet {
                    name: "Sheet1".into(),
                    columns: vec![column("A", Designation::X), column("B", Designation::Y)],
                }],
            )?;
            true
        }
        TreeEdit::DuplicateBook { id } => {
            let b = book(*id)?;
            for s in &b.sheets {
                keep(&s.name, s);
            }
            let sheets = b
                .sheets
                .iter()
                .map(|s| {
                    Ok(NewSheet {
                        name: s.name.clone(),
                        columns: copy_columns(s, &dates, &b.name)?,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            let mut path = Vec::new();
            if !folder_of(&stored.root, *id, &mut path) {
                path.clear();
            }
            // The comments under the long name are not copied.
            let label = b.label.split('\r').next().unwrap_or_default();
            pe.add_workbook(&free(), label, &path, &sheets)?;
            true
        }
        TreeEdit::DuplicateSheet { book: id, sheet } => {
            let b = book(*id)?;
            let s = b
                .sheets
                .get(*sheet)
                .ok_or_else(|| refuse("no such sheet"))?;
            let name = (1..)
                .map(|n| format!("Sheet{n}"))
                .find(|n| !b.sheets.iter().any(|s| s.name.eq_ignore_ascii_case(n)))
                .expect("a free name");
            keep(&name, s);
            pe.add_sheet(
                *id,
                &NewSheet {
                    name,
                    columns: copy_columns(s, &dates, &b.name)?,
                },
            )?;
            false
        }
        _ => return Err(refuse("not a new book or sheet")),
    };
    // The book the formulas go into: the new one, or the one that took a sheet.
    let added = match op {
        TreeEdit::DuplicateSheet { book, .. } => *book,
        _ => WindowId(n_windows + 1),
    };
    // A new window takes the next number; the notes move up by one.
    if added_window {
        for k in n_windows + 1..=top {
            ids.insert(WindowId(k), Some(WindowId(k + 1)));
        }
    }
    Ok(Applied {
        bytes: write_formulas(pe.to_bytes()?, added, &formulas)?,
        ids,
    })
}

/// Carries out `op` on the bytes of a project.
pub fn apply_tree_edit(bytes: Vec<u8>, op: &TreeEdit) -> Result<Applied> {
    if let TreeEdit::DeleteWithGraphs { graphs, target } = op {
        return delete_with_graphs(bytes, graphs, target);
    }
    if let TreeEdit::DuplicateGraph { id } = op {
        return duplicate_graph(bytes, *id);
    }
    if matches!(
        op,
        TreeEdit::DuplicateBook { .. } | TreeEdit::DuplicateSheet { .. } | TreeEdit::NewBook { .. }
    ) {
        return add(bytes, op);
    }
    let pe = ProjectEdit::open(bytes)?;
    if matches!(
        op,
        TreeEdit::LongName { .. }
            | TreeEdit::ShortName { .. }
            | TreeEdit::SheetName { .. }
            | TreeEdit::ColumnName { .. }
            | TreeEdit::FolderName { .. }
            | TreeEdit::NoteText { .. }
    ) {
        pe.check_text_allowed("a new name or text")?;
    }
    let rf = match &pe.backend {
        Backend::Opj(_) => RecordFile::parse(&pe.bytes)?,
        Backend::Opju(o, _) => crate::opju_project::record_file(o),
    };
    let mut job = Job {
        model: pe.before.project.clone(),
        pe: &pe,
        rf,
        sp: Vec::new(),
        ids: BTreeMap::new(),
        cut: None,
        renamed: None,
    };
    job.run(op)?;
    job.finish()
}

/// Each deletion is read back as it goes; any refusal refuses the whole.
fn delete_with_graphs(bytes: Vec<u8>, graphs: &[WindowId], target: &TreeEdit) -> Result<Applied> {
    let top = crate::read_project(&bytes)?.project.root.max_window_id().0;
    // Where each window of the file is now.
    let mut now: BTreeMap<WindowId, Option<WindowId>> = (1..=top)
        .map(|k| (WindowId(k), Some(WindowId(k))))
        .collect();
    let mut bytes = bytes;
    let step = |bytes: Vec<u8>,
                op: TreeEdit,
                now: &mut BTreeMap<WindowId, Option<WindowId>>|
     -> Result<Vec<u8>> {
        let a = apply_tree_edit(bytes, &op)?;
        for v in now.values_mut() {
            if let Some(id) = *v {
                *v = a.ids.get(&id).copied().unwrap_or(Some(id));
            }
        }
        Ok(a.bytes)
    };
    let at = |id: WindowId, now: &BTreeMap<WindowId, Option<WindowId>>| {
        now.get(&id)
            .copied()
            .flatten()
            .ok_or_else(|| refuse("no such window"))
    };
    for &g in graphs {
        let id = at(g, &now)?;
        bytes = step(bytes, TreeEdit::DeleteWindow { id }, &mut now)?;
    }
    let op = match target {
        TreeEdit::DeleteWindow { id } => TreeEdit::DeleteWindow { id: at(*id, &now)? },
        TreeEdit::DeleteSheet { book, sheet } => TreeEdit::DeleteSheet {
            book: at(*book, &now)?,
            sheet: *sheet,
        },
        _ => return Err(refuse("not a deletion")),
    };
    bytes = step(bytes, op, &mut now)?;
    now.retain(|&old, new| *new != Some(old));
    Ok(Applied { bytes, ids: now })
}

/// The copy is written like any new graph ([`ProjectEdit::add_graph`]), from what the reader
/// makes of the original, so a graph it could not read in full is not copied.
fn duplicate_graph(bytes: Vec<u8>, id: WindowId) -> Result<Applied> {
    let read = crate::read_project(&bytes)?;
    let root = &read.project.root;
    let Some(Window::Graph(g)) = root.window(id) else {
        return Err(refuse("only a graph can be duplicated this way"));
    };
    if g.layout.is_some() {
        return Err(refuse("Exodus does not duplicate a layout page"));
    }
    if let Some(w) = read.warnings.iter().find(|w| w.subject == g.name) {
        return Err(refuse(format!(
            "a copy would hold only what Exodus reads of {}, and not all of it is read: {}",
            g.name, w.message
        )));
    }
    let taken: Vec<String> = root
        .all_windows()
        .iter()
        .map(|w| w.name().to_lowercase())
        .collect();
    let mut copy = g.clone();
    copy.name = (1..)
        .map(|n| format!("Graph{n}"))
        .find(|n| !taken.contains(&n.to_lowercase()))
        .expect("a free name");
    fn holds(f: &Folder, id: WindowId, path: &mut Vec<String>) -> bool {
        if f.windows.iter().any(|w| w.id() == id) {
            return true;
        }
        for s in &f.folders {
            path.push(s.name.clone());
            if holds(s, id, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut folder = Vec::new();
    holds(root, id, &mut folder);
    let mut pe = ProjectEdit::open(bytes)?;
    let new = pe.add_graph(&copy, &folder)?;
    let top = root.max_window_id().0;
    let ids = (new.0..=top)
        .map(|k| (WindowId(k), Some(WindowId(k + 1))))
        .collect();
    Ok(Applied {
        bytes: pe.to_bytes()?,
        ids,
    })
}

/// What a window's properties say in the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowProperties {
    /// Julian days.
    pub created: Option<f64>,
    pub modified: Option<f64>,
    /// Bytes of the window's records and of the data in it.
    pub size: usize,
    pub comments: String,
}

/// The properties of every window and note, by id.
pub fn window_properties(bytes: &[u8]) -> Result<BTreeMap<WindowId, WindowProperties>> {
    let mut out: BTreeMap<WindowId, WindowProperties> = BTreeMap::new();
    for p in crate::read_placements(bytes)? {
        let e = out.entry(p.id).or_default();
        e.created = p.created;
        e.modified = p.modified;
    }
    let (rf, o) = if is_opju(bytes) {
        let o = Opju::parse(bytes)?;
        (crate::opju_project::record_file(&o), Some(o))
    } else {
        (RecordFile::parse(bytes)?, None)
    };
    let cp = if o.is_some() {
        CodePage::Utf8
    } else {
        CodePage::default()
    };
    let names: Vec<String> = rf
        .datasets
        .iter()
        .map(|d| ds_info(d, cp).map(|i| i.name).unwrap_or_default())
        .collect();
    for (i, w) in rf.windows.iter().enumerate() {
        let Some(p) = out.get_mut(&WindowId(i as u32 + 1)) else {
            continue;
        };
        let name = window_name(&w.header.payload, cp).to_lowercase();
        let data: usize = names
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                let n = n.to_lowercase();
                n.rsplit_once('_')
                    .map_or(n.split('@').next(), |x| Some(x.0))
                    == Some(&name)
            })
            .map(|(k, _)| match &o {
                Some(o) => o.tree().datasets.get(k).map_or(0, |d| d.blob.1),
                None => rf.datasets[k].data.payload.len(),
            })
            .sum();
        p.size = data
            + match &o {
                Some(o) => o
                    .tree()
                    .windows
                    .get(i)
                    .map_or(0, |w| w.tail.end - w.header.offset),
                None => {
                    w.header.payload.len()
                        + w.layers
                            .iter()
                            .map(|l| {
                                l.header.payload.len()
                                    + l.curves
                                        .iter()
                                        .map(|c| c.header.payload.len() + c.data.payload.len())
                                        .sum::<usize>()
                            })
                            .sum::<usize>()
                }
            };
        let label = match &o {
            Some(o) => o.tree().windows.get(i).map(|w| w.label.clone()),
            None => w.header.payload.get(WIN_LABEL..).map(<[u8]>::to_vec),
        }
        .unwrap_or_default();
        let label = label.split(|&b| b == 0).next().unwrap_or_default();
        let text = crate::decode::decode_text(cp, label);
        let text = text.split("@${").next().unwrap_or_default();
        p.comments = text.split_once("\r\n").map_or("", |x| x.1).to_string();
    }
    let n = rf.windows.len();
    for (j, note) in rf.notes.iter().flatten().enumerate() {
        if let Some(p) = out.get_mut(&WindowId((n + j + 1) as u32)) {
            p.size = note.header.payload.len() + note.contents.payload.len();
        }
    }
    Ok(out)
}
