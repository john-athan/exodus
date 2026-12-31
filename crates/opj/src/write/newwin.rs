//! New workbooks and new sheets: windows the file does not hold yet (`docs/format/new-windows.md`).
//!
//! A new window is a copy of a worksheet window of the same file, with every field the writer
//! understands set (names, label, dates, ids, sheet index, column counts and rows) and every
//! other field as the copied window has it. A copy is only taken from a window that is "clean":
//! no record of it names the window (or, for a layer, its sheet) in a place the writer cannot
//! rename. When the file has none, the edit is refused, with the reason.

use super::*;
use crate::records::{AnnotationRec, Block2, FolderRec, LayerRec, LeafRec, WindowRec};

/// The annotations a plain worksheet layer carries (`.opju` and `.opj` names). A layer with any
/// other (a graph's, or one with user objects) is not copied.
const PLAIN_ANNOTATIONS: [&str; 8] = [
    "_LGS2",
    "SCT",
    "__WIPR",
    "__WIOTN",
    "Update",
    "__LayerGridStyle",
    "__LayerInfoStorage",
    "_SEPD",
];
/// Window header: the name (25 bytes at 2), the window and layer id, dates, state, hidden flag.
const WIN_NAME: usize = 2;
const WIN_STATE: usize = 0x32;
const WIN_HIDDEN: usize = 0x69;
const WIN_ID: usize = 0x93;
const WIN_CREATED: usize = 0x73;
const WIN_MODIFIED: usize = 0x7B;
/// Where `.opj` keeps the window label (the header runs on from here).
const WIN_LABEL: usize = 0xC3;
/// Worksheet layer header: sheet index, id, `.opj` sheet name.
const LAYER_INDEX: usize = 0x12D;
const LAYER_ID: usize = 0x101;
const LAYER_NAME: usize = 0xD2;
const LAYER_NAME_LEN: usize = 32;
/// The annotation `_LGS2` holds the sheet's grid settings and, in its second block, the sheet's
/// name after `e0 12 <len>`; its first block holds the size of the second at 5 (u16).
const LGS: &str = "_LGS2";
const LGS_SIZE: usize = 5;
const LGS_NAME_PREFIX: [u8; 2] = [0xE0, 0x12];
/// The `.opj` annotation of a sheet's grid styles: an MFC archive that names the sheet once, as
/// a string with its length in the byte before, between `b0 04 00 00` and `08 00 00 00`. Its
/// first block holds the size of the second as u32 at 5.
const GRID: &str = "__LayerGridStyle";
const GRID_BEFORE: [u8; 4] = [0xB0, 0x04, 0, 0];
const GRID_AFTER: [u8; 4] = [8, 0, 0, 0];
/// The extra record of a plain `.opju` worksheet layer (1 075 of 1 075 windows with one layer and
/// four plain annotations in a file of the corpus have this or a record of import settings).
const LAYER_EXTRA: [u8; 16] = [
    0x01, 0x09, 0x5F, 0x53, 0x45, 0x50, 0x44, 0x04, 0x02, 0x04, 0, 0, 0, 0, 0, 0,
];

/// Whether a layer's extra record holds named entries of its own sheet (how its data was
/// imported, sparklines, a digitized picture: `01 <n> <name> ...`). A new sheet gets the plain
/// record ([`LAYER_EXTRA`]) in its place, as a sheet typed by hand has.
fn own_settings(extra: &[u8]) -> bool {
    extra != LAYER_EXTRA && extra.first() == Some(&1)
}

/// A column of a new sheet.
#[derive(Clone, Debug)]
pub struct NewColumn {
    pub name: String,
    pub designation: Designation,
    pub data: ColumnData,
    pub long_name: String,
    pub units: String,
    pub comments: String,
    /// Stored as dates (an `.opju` column of blob segments of kind 3): the file must hold a date
    /// column to copy the records from, and the column must have runs of 4 or more numbers.
    pub date: bool,
    /// The width stored for the column (`exodus_model::Column::width`).
    pub width: u16,
    /// Marked hidden.
    pub hidden: bool,
    /// The sampling interval its curves run along without an x column
    /// (`exodus_model::Column::sampling`).
    pub sampling: Option<(f64, f64)>,
}

/// A sheet of a new workbook, or a new sheet of a workbook.
#[derive(Clone, Debug)]
pub struct NewSheet {
    pub name: String,
    pub columns: Vec<NewColumn>,
}

/// A new window.
#[derive(Clone, Debug)]
pub(super) struct NewWin {
    /// Its place in the file's window list.
    pub idx: usize,
    /// The file window it is copied from.
    pub tpl: usize,
    pub header: Vec<u8>,
    /// The label as the header or label record stores it (`.opj`: from 0xC3 on).
    pub label: Vec<u8>,
    /// Subfolder names from the root.
    pub folder: Vec<String>,
    /// A window written whole (a graph, `newgraph.rs`); else its layers follow as sheets.
    pub whole: Option<Whole>,
}

/// The records of a window written whole.
#[derive(Clone, Debug)]
pub(super) enum Whole {
    Opj(Box<WindowRec>),
    Opju(Group),
}

/// A new layer (sheet), of a new window or an existing one.
#[derive(Clone, Debug)]
pub(super) struct NewLayer {
    pub win: usize,
    pub layer: usize,
    pub tpl_win: usize,
    pub tpl_layer: usize,
    pub name: String,
    /// The sheet's name in the template, to rename in `_LGS2` (`None`: keep the block).
    pub rename_from: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct News {
    pub wins: Vec<NewWin>,
    pub layers: Vec<NewLayer>,
    /// Whole graph layers added to a window: its place and the records (`.opj`) or the
    /// bytes (`.opju`).
    pub layer_recs: Vec<(usize, LayerRec)>,
    pub layer_groups: Vec<(usize, Group)>,
    /// Graph layers removed: window and layer, the window's last.
    pub dropped: Vec<(usize, usize)>,
    /// The highest id taken by a new window or layer.
    pub last_id: u32,
}

impl News {
    pub fn has_layer(&self, win: usize, layer: usize) -> bool {
        self.layers.iter().any(|l| l.win == win && l.layer == layer)
    }
}

/// The records of a new group in the order the reader's flatten lists them, and its bytes.
#[derive(Clone, Debug, Default)]
pub(super) struct Group {
    pub bytes: Vec<u8>,
    pub recs: Vec<(&'static str, Vec<u8>)>,
}

fn varint(v: u64) -> Vec<u8> {
    let mut o = Vec::new();
    encode::put_varint(v, &mut o);
    o
}

/// A name: `<varint n> <n bytes> 0a`.
pub(super) fn name_bytes(n: &[u8]) -> Vec<u8> {
    let mut o = varint(n.len() as u64);
    o.extend_from_slice(n);
    o.push(b'\n');
    o
}

pub(super) const LIST_END: [u8; 6] = [0, 0, 0, 0, 0, b'\n'];

fn annotation_name(h: &[u8]) -> String {
    let n = h.get(0x46..).unwrap_or_default();
    String::from_utf8_lossy(&n[..n.iter().position(|&b| b == 0).unwrap_or(n.len())]).to_string()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.len() >= 3 && hay.windows(needle.len()).any(|w| w == needle)
}

/// An LZ4 block holding `data` as literals only (valid LZ4: the last sequence has no match).
fn lz4_literals(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 8);
    let n = data.len();
    if n < 15 {
        out.push((n as u8) << 4);
    } else {
        out.push(0xF0);
        let mut left = n - 15;
        while left >= 255 {
            out.push(255);
            left -= 255;
        }
        out.push(left as u8);
    }
    out.extend_from_slice(data);
    out
}

/// `81 <varint d> <varint c> <block>`: a record of decompressed size `d`.
pub(super) fn lz4_record(data: &[u8]) -> Vec<u8> {
    let block = lz4_literals(data);
    let mut out = vec![0x81];
    encode::put_varint(data.len() as u64, &mut out);
    encode::put_varint(block.len() as u64, &mut out);
    out.extend(block);
    out
}

/// The second block of `_LGS2` with the sheet's name `from` replaced by `to`: the name stands
/// once, after `e0 12 <len>`.
pub(super) fn rename_lgs(b2: &[u8], from: &str, to: &str) -> Option<Vec<u8>> {
    let mut pat = LGS_NAME_PREFIX.to_vec();
    pat.push(u8::try_from(from.len()).ok()?);
    pat.extend_from_slice(from.as_bytes());
    let hits: Vec<usize> = b2
        .windows(pat.len())
        .enumerate()
        .filter(|(_, w)| *w == pat)
        .map(|(i, _)| i)
        .collect();
    let [at] = hits[..] else { return None };
    let mut out = b2[..at].to_vec();
    out.extend_from_slice(&LGS_NAME_PREFIX);
    out.push(u8::try_from(to.len()).ok()?);
    out.extend_from_slice(to.as_bytes());
    out.extend_from_slice(&b2[at + pat.len()..]);
    Some(out)
}

/// The two blocks of [`GRID`] with the sheet's name `from` replaced by `to`, of any length.
/// `None` where the block does not have the form described there.
pub(super) fn rename_grid(
    b1: &[u8],
    b2: &[u8],
    from: &str,
    to: &str,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let size = u32::from_le_bytes(b1.get(LGS_SIZE..LGS_SIZE + 4)?.try_into().ok()?);
    if usize::try_from(size).ok()? != b2.len() || from.is_empty() || from.len() >= 255 {
        return None;
    }
    let mut hits = b2
        .windows(from.len())
        .enumerate()
        .filter(|(_, w)| *w == from.as_bytes())
        .map(|(i, _)| i);
    let (at, None) = (hits.next()?, hits.next()) else {
        return None;
    };
    let end = at + from.len();
    if at < 5
        || usize::from(b2[at - 1]) != from.len()
        || b2[at - 5..at - 1] != GRID_BEFORE
        || b2.get(end..end + 4) != Some(&GRID_AFTER[..])
        || to.len() >= 255
    {
        return None;
    }
    let mut out = b2[..at - 1].to_vec();
    out.push(u8::try_from(to.len()).ok()?);
    out.extend_from_slice(to.as_bytes());
    out.extend_from_slice(&b2[end..]);
    let mut first = b1.to_vec();
    first[LGS_SIZE..LGS_SIZE + 4].copy_from_slice(&u32::try_from(out.len()).ok()?.to_le_bytes());
    Some((first, out))
}

/// A record that holds the sheet name once, as a field with its length in the byte before, with
/// `to` for `from`: only for a name of the same length, so no size in the record changes.
pub(super) fn patch_name(b: &[u8], from: &str, to: &str) -> Option<Vec<u8>> {
    if from.len() != to.len() || from.len() >= 256 {
        return None;
    }
    let mut pat = vec![from.len() as u8];
    pat.extend_from_slice(from.as_bytes());
    let hits: Vec<usize> = b
        .windows(pat.len())
        .enumerate()
        .filter(|(_, w)| *w == pat)
        .map(|(i, _)| i)
        .collect();
    let n = b
        .windows(from.len())
        .filter(|w| *w == from.as_bytes())
        .count();
    let [at] = hits[..] else { return None };
    if n != 1 {
        return None;
    }
    let mut out = b.to_vec();
    out[at + 1..at + pat.len()].copy_from_slice(to.as_bytes());
    Some(out)
}

/// Julian day number of now, as the window header stores its dates.
pub(super) fn julian_now() -> f64 {
    let secs = exodus_model::host::unix_secs();
    2_440_587.5 + secs / 86_400.0
}

pub(super) fn valid_book_name(n: &str) -> bool {
    let mut c = n.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic())
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
        && n.len() <= 18
}

fn valid_sheet_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() < LAYER_NAME_LEN
        && n.chars().all(|c| !c.is_control())
        && !n.contains('@')
}

pub(super) fn valid_label(l: &str) -> Option<String> {
    if l.chars().any(char::is_control) || l.contains("@${") {
        return Some("a long name may not hold control characters or `@${`".into());
    }
    None
}

/// A view of a template worksheet layer, the same for both formats.
struct LayerView {
    header: Vec<u8>,
    ann: Vec<String>,
    axis_empty: bool,
    /// Every record of the layer that may carry a name, as payload (for the leak check).
    blobs: Vec<Vec<u8>>,
    /// The blocks of [`GRID`] in an `.opj` layer.
    grid: Option<(Vec<u8>, Vec<u8>)>,
    /// The `_LGS2` blocks (first, second) when the layer has them.
    lgs: Option<(Vec<u8>, Vec<u8>)>,
    name: String,
    storage_extra_ok: bool,
}

impl ProjectEdit {
    pub(super) fn window_count(&self) -> usize {
        match &self.backend {
            Backend::Opju(o, _) => o.tree().windows.len(),
            Backend::Opj(rf) => rf.windows.len(),
        }
    }

    pub(super) fn is_opju(&self) -> bool {
        matches!(self.backend, Backend::Opju(..))
    }

    /// The header of window `w` of the file as read.
    fn window_header(&self, w: usize) -> &[u8] {
        match &self.backend {
            Backend::Opju(o, _) => &o.tree().windows[w].header.payload,
            Backend::Opj(rf) => &rf.windows[w].header.payload,
        }
    }

    fn layer_count_read(&self, w: usize) -> usize {
        match &self.backend {
            Backend::Opju(o, _) => o.tree().windows[w].layers.len(),
            Backend::Opj(rf) => rf.windows[w].layers.len(),
        }
    }

    /// The file's own layers of window `w` as views.
    fn layer_view(&self, w: usize, l: usize) -> Option<LayerView> {
        match &self.backend {
            Backend::Opju(o, _) => {
                let n = o.tree().windows.get(w)?.layers.get(l)?;
                // A sheet's own settings are not copied, so what they name does not matter.
                let own = own_settings(&n.extra.payload);
                let mut blobs = vec![n.storage.payload.clone()];
                if !own {
                    blobs.push(n.extra.payload.clone());
                }
                let mut lgs = None;
                let mut ann = Vec::new();
                for a in &n.annotations {
                    let name = annotation_name(&a.header.payload);
                    if name == LGS {
                        lgs = Some((a.block1.payload.clone(), a.block2.payload.clone()));
                    } else {
                        blobs.push(a.block1.payload.clone());
                        blobs.push(a.block2.payload.clone());
                    }
                    blobs.push(a.storage.payload.clone());
                    blobs.push(a.block3.payload.clone());
                    blobs.extend(a.extras.iter().map(|e| e.payload.clone()));
                    ann.push(name);
                }
                Some(LayerView {
                    header: n.header.payload.clone(),
                    ann,
                    grid: None,
                    axis_empty: n.axis.iter().all(Vec::is_empty),
                    blobs,
                    lgs,
                    name: String::from_utf8_lossy(&n.name).to_string(),
                    storage_extra_ok: n.storage.payload.is_empty()
                        && (n.extra.payload == LAYER_EXTRA || own),
                })
            }
            Backend::Opj(rf) => {
                let n = rf.windows.get(w)?.layers.get(l)?;
                let mut blobs = Vec::new();
                let mut lgs = None;
                let mut grid = None;
                let mut ann = Vec::new();
                for a in &n.annotations {
                    let name = annotation_name(&a.header.payload);
                    let Block2::Data(b2) = &a.block2 else {
                        return None;
                    };
                    if name == LGS {
                        lgs = Some((a.block1.payload.clone(), b2.payload.clone()));
                    } else {
                        blobs.push(a.block1.payload.clone());
                        blobs.push(b2.payload.clone());
                    }
                    blobs.push(a.block3.payload.clone());
                    if name == GRID {
                        grid = Some((a.block1.payload.clone(), b2.payload.clone()));
                    }
                    ann.push(name);
                }
                let hdr = n.header.payload.clone();
                let name = CodePage::default().decode_cstr(
                    hdr.get(LAYER_NAME..LAYER_NAME + LAYER_NAME_LEN)
                        .unwrap_or(&[]),
                );
                Some(LayerView {
                    header: hdr,
                    ann,
                    grid,
                    axis_empty: n.axis_breaks.is_empty() && n.axis_params.iter().all(Vec::is_empty),
                    blobs,
                    lgs,
                    name,
                    storage_extra_ok: true,
                })
            }
        }
    }

    /// Why layer `l` of window `w` cannot be copied for a sheet named `new_name` (or, with
    /// `Ok`, the name to rename in `_LGS2`).
    fn layer_template(
        &self,
        w: usize,
        l: usize,
        new_name: &str,
    ) -> std::result::Result<Option<String>, String> {
        let v = self
            .layer_view(w, l)
            .ok_or_else(|| "its sheet has a form the writer does not copy".to_string())?;
        if v.header.len() <= LAYER_INDEX || v.header.len() <= LAYER_ID + 4 {
            return Err("its sheet header is too short to carry a sheet index".into());
        }
        if !v.axis_empty && self.is_opju() {
            return Err("its sheet has axis records".into());
        }
        if !v.storage_extra_ok {
            return Err(
                "its sheet has a storage record, or an extra record that is not the plain one"
                    .into(),
            );
        }
        if let Some(o) = v
            .ann
            .iter()
            .find(|a| !PLAIN_ANNOTATIONS.contains(&a.as_str()))
        {
            return Err(format!(
                "its sheet holds an object {o:?}, not a plain worksheet"
            ));
        }
        let name = v.name.as_bytes();
        if name != new_name.as_bytes() {
            if name.len() < 3 {
                return Err(format!(
                    "its sheet name {:?} is too short to tell where records repeat it",
                    v.name
                ));
            }
            for b in v.blobs.iter().filter(|b| contains(b, name)) {
                let resized = v.grid.as_ref().is_some_and(|(b1, b2)| {
                    b2 == b && rename_grid(b1, b2, &v.name, new_name).is_some()
                });
                if !resized && patch_name(b, &v.name, new_name).is_none() {
                    return Err(format!(
                        "a record of its sheet {:?} names the sheet; it can be renamed only to a name of the same length (here {:?} is not)",
                        v.name, new_name
                    ));
                }
            }
        }
        match &v.lgs {
            None => Ok(None),
            Some((b1, b2)) => {
                if name == new_name.as_bytes() {
                    return Ok(None);
                }
                let mentions = contains(b2, name) || name.len() < 3 && !name.is_empty();
                if !mentions {
                    return Ok(None);
                }
                // The grid settings name the sheet: renamed only where the name stands once, in
                // the form every such block has, and the first block holds the second's size.
                if b1.len() < LGS_SIZE + 2
                    || usize::from(u16::from_le_bytes([b1[LGS_SIZE], b1[LGS_SIZE + 1]])) != b2.len()
                {
                    return Err("its grid settings do not state their size".into());
                }
                if rename_lgs(b2, &v.name, new_name).is_none() {
                    return Err(
                        "its grid settings name the sheet in a form the writer cannot rename"
                            .into(),
                    );
                }
                Ok(Some(v.name))
            }
        }
    }

    /// The first worksheet window of the file, other than hidden ones, that can be copied for a
    /// book named `book` with a sheet named `sheet`.
    fn window_template(
        &self,
        book: &str,
        sheet: &str,
    ) -> std::result::Result<(usize, usize, Option<String>), String> {
        let mut why = String::from("the file holds no worksheet window to copy");
        let n = self.window_count();
        for i in 0..n {
            let Some(Window::Workbook(b)) = self.before.project.root.window(WindowId(i as u32 + 1))
            else {
                continue;
            };
            let h = self.window_header(i);
            if h.len() <= WIN_ID + 4 || h.len() < WIN_HIDDEN + 1 {
                why = format!("workbook {:?} has a header of {} bytes", b.name, h.len());
                continue;
            }
            // Nothing outside the window header and label may name the window.
            let nm = b.name.as_bytes();
            let leaks = match &self.backend {
                Backend::Opju(o, _) => {
                    let w = &o.tree().windows[i];
                    contains(&w.storage.payload, nm) || contains(&w.extra.payload, nm)
                }
                Backend::Opj(_) => false,
            };
            let in_layer = self.layer_view(i, 0).is_some_and(|v| {
                v.blobs.iter().any(|x| contains(x, nm))
                    || v.lgs
                        .as_ref()
                        .is_some_and(|(a, c)| contains(a, nm) || contains(c, nm))
            });
            if leaks || in_layer {
                why = format!("workbook {:?} names itself inside its records", b.name);
                continue;
            }
            for l in 0..self.layer_count_read(i) {
                match self.layer_template(i, l, sheet) {
                    Ok(r) => {
                        let _ = book;
                        return Ok((i, l, r));
                    }
                    Err(e) => why = format!("workbook {:?}: {e}", b.name),
                }
            }
        }
        Err(why)
    }

    /// Sets a copied window header's name, a new id, today's dates, state and hidden flag.
    pub(super) fn name_window(&mut self, h: &mut [u8], name: &str) -> Result<()> {
        let nm = h
            .get_mut(WIN_NAME..WIN_NAME + DS_NAME_LEN)
            .ok_or_else(|| refuse("window header too short"))?;
        nm.fill(0);
        nm[..name.len()].copy_from_slice(name.as_bytes());
        let obj = self.next_object_id();
        put_u32(h, WIN_ID, obj)?;
        let now = julian_now().to_le_bytes();
        for at in [WIN_CREATED, WIN_MODIFIED] {
            h.get_mut(at..at + 8)
                .ok_or_else(|| refuse("window header too short"))?
                .copy_from_slice(&now);
        }
        h[WIN_STATE] &= !0x03;
        h[WIN_HIDDEN] &= !0x08;
        Ok(())
    }

    /// Sets the long name: the `.opju` label record it returns, or the `.opj` header's tail.
    pub(super) fn window_label(&self, h: &mut Vec<u8>, long_name: &str) -> Result<Vec<u8>> {
        if self.is_opju() {
            let mut l = long_name.as_bytes().to_vec();
            l.push(0);
            return Ok(l);
        }
        let enc = CodePage::default()
            .encode(long_name)
            .ok_or_else(|| refuse("the long name has characters Windows-1252 lacks"))?;
        let tail = h.get(WIN_LABEL..).unwrap_or_default().to_vec();
        let cut = tail.iter().position(|&b| b == 0).unwrap_or(tail.len()).min(
            tail.windows(3)
                .position(|w| w == b"@${")
                .unwrap_or(tail.len()),
        );
        let rest = tail[cut..].to_vec();
        h.truncate(WIN_LABEL.min(h.len()));
        h.resize(WIN_LABEL, 0);
        h.extend_from_slice(&enc);
        if rest.is_empty() && !enc.is_empty() {
            h.push(0);
        } else {
            h.extend_from_slice(&rest);
        }
        Ok(Vec::new())
    }

    /// An id above every window and layer id the file holds.
    pub(super) fn next_object_id(&mut self) -> u32 {
        let mut top = self.news.last_id;
        for w in 0..self.window_count() {
            if let Some(v) = u32_at(self.window_header(w), WIN_ID) {
                top = top.max(v);
            }
            for l in 0..self.layer_count_read(w) {
                if let Some(v) = self
                    .layer_view(w, l)
                    .and_then(|v| u32_at(&v.header, LAYER_ID))
                {
                    top = top.max(v);
                }
            }
        }
        self.news.last_id = top + 1;
        top + 1
    }

    pub(super) fn name_taken(&self, name: &str) -> bool {
        let key = name.to_lowercase();
        let in_model = self
            .after
            .root
            .all_windows()
            .into_iter()
            .any(|w| w.name().to_lowercase() == key);
        let in_file = (0..self.window_count()).any(|i| {
            let cp = if self.is_opju() {
                CodePage::Utf8
            } else {
                CodePage::default()
            };
            window_name(self.window_header(i), cp).to_lowercase() == key
        });
        in_model || in_file
    }

    /// A column's data is stored as a column of dates when it has runs of four numbers.
    fn check_new_columns(&self, book: &str, sheet_no: usize, sheet: &NewSheet) -> Result<()> {
        if sheet.columns.is_empty() {
            return Err(refuse(format!("sheet {:?} has no column", sheet.name)));
        }
        if !valid_sheet_name(&sheet.name) {
            return Err(refuse(format!(
                "sheet name {:?}: 1 to {} characters, no control characters or `@`",
                sheet.name,
                LAYER_NAME_LEN - 1
            )));
        }
        if CodePage::default().encode(&sheet.name).is_none() && !self.is_opju() {
            return Err(refuse(format!(
                "sheet name {:?} has characters Windows-1252 lacks",
                sheet.name
            )));
        }
        let suffix = if sheet_no == 0 {
            String::new()
        } else {
            format!("@{}", sheet_no + 1)
        };
        let mut seen: Vec<String> = Vec::new();
        for c in &sheet.columns {
            if c.name.is_empty()
                || c.name.len() > CURVE_NAME_LEN - 1
                || !c.name.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return Err(refuse(format!(
                    "column name {:?}: 1 to {} ASCII letters and digits",
                    c.name,
                    CURVE_NAME_LEN - 1
                )));
            }
            if seen.iter().any(|s| s.eq_ignore_ascii_case(&c.name)) {
                return Err(refuse(format!(
                    "sheet {:?} has two columns named {:?}",
                    sheet.name, c.name
                )));
            }
            seen.push(c.name.clone());
            let ds = format!("{book}_{}{suffix}", c.name);
            if ds.len() >= DS_NAME_LEN {
                return Err(refuse(format!(
                    "dataset name {ds:?} is longer than 24 bytes"
                )));
            }
            if let Some(why) = label_refusal(&c.long_name, &c.units, &c.comments, self.is_opju()) {
                return Err(refuse(why));
            }
            if c.date && !self.is_opju() {
                return Err(refuse(
                    "a date column is stored in `.opju` files only; an `.opj` file has no known date layout",
                ));
            }
        }
        Ok(())
    }

    /// The column the records of a new column are copied from.
    fn model_for(&self, c: &NewColumn) -> Result<usize> {
        let dates: Vec<ColumnRef> = if c.date {
            date_columns(&self.bytes)
        } else {
            Vec::new()
        };
        let fits = |col: &Col| -> bool {
            if col.new || col.deleted || col.loose || col.curve_header.is_empty() {
                return false;
            }
            if c.date {
                return dates.contains(&col.cref);
            }
            match &c.data {
                ColumnData::Numeric(_) => {
                    matches!(col.kind, Kind::Doubles | Kind::Blob(Layout::Numbers))
                }
                _ => matches!(col.kind, Kind::TextNumeric(_) | Kind::Blob(Layout::Items)),
            }
        };
        let numeric = matches!(c.data, ColumnData::Numeric(_)) && !c.date;
        if let Some(i) = self.cols.iter().position(fits) {
            return Ok(i);
        }
        if numeric {
            // As `add_column`: without a numeric worksheet column, Text & Numeric.
            let mixed = ColumnData::Mixed(Vec::new());
            let probe = NewColumn {
                data: mixed,
                ..c.clone()
            };
            return self.model_for(&probe);
        }
        Err(refuse(if c.date {
            "the file holds no date column to copy a date column's records from".to_string()
        } else {
            "the file holds no worksheet column to copy a new column's records from".to_string()
        }))
    }

    /// Whether `add_workbook` stores a column of numbers as numbers (the file has a numeric
    /// worksheet column to copy from); else as Text & Numeric.
    pub fn new_book_stores_numbers(&self) -> bool {
        self.cols.iter().any(|c| {
            !c.new
                && !c.deleted
                && !c.loose
                && !c.curve_header.is_empty()
                && matches!(c.kind, Kind::Doubles | Kind::Blob(Layout::Numbers))
        })
    }

    /// Adds a new workbook with `sheets` to the file, in the subfolder `folder` (names from the
    /// root; empty is the root). Returns its window id.
    ///
    /// The window is a copy of a worksheet window of the file (`docs/format/new-windows.md`).
    /// Refused, with the reason, when the file has none that can be copied, when it has windows
    /// outside the windows list (books of loose datasets), a search index, a name taken, or a
    /// column the writer cannot store.
    pub fn add_workbook(
        &mut self,
        name: &str,
        long_name: &str,
        folder: &[String],
        sheets: &[NewSheet],
    ) -> Result<WindowId> {
        self.check_text_allowed("a new workbook")?;
        self.check_new_window()?;
        if !valid_book_name(name) {
            return Err(refuse(format!(
                "workbook name {name:?}: a letter, then letters, digits or `_`, at most 18"
            )));
        }
        if self.name_taken(name) {
            return Err(refuse(format!("a window named {name:?} exists already")));
        }
        if let Some(why) = valid_label(long_name) {
            return Err(refuse(why));
        }
        if !self.is_opju() && CodePage::default().encode(long_name).is_none() {
            return Err(refuse(format!(
                "long name {long_name:?} has characters Windows-1252 lacks"
            )));
        }
        if sheets.is_empty() {
            return Err(refuse("a workbook needs a sheet"));
        }
        for (k, s) in sheets.iter().enumerate() {
            self.check_new_columns(name, k, s)?;
            if sheets[..k].iter().any(|p| p.name == s.name) {
                return Err(refuse(format!("two sheets are named {:?}", s.name)));
            }
        }
        self.check_folder(folder)?;
        let (tpl, tpl_layer, _) = self
            .window_template(name, &sheets[0].name)
            .map_err(|e| refuse(format!("no workbook to copy: {e}")))?;
        let idx = self.window_count() + self.news.wins.len();
        let id = WindowId(idx as u32 + 1);
        // Header: the copy's, with this window's name, ids, dates, state and label.
        let mut h = self.window_header(tpl).to_vec();
        self.name_window(&mut h, name)?;
        let label = self.window_label(&mut h, long_name)?;
        // The model: the window with its sheets, columns empty until set.
        let wb = Workbook {
            id,
            name: name.into(),
            label: long_name.into(),
            sheets: sheets
                .iter()
                .map(|s| Worksheet {
                    name: s.name.clone(),
                    columns: s
                        .columns
                        .iter()
                        .map(|c| Column {
                            name: c.name.clone(),
                            designation: c.designation,
                            width: c.width,
                            hidden: c.hidden,
                            data: ColumnData::Numeric(Vec::new()),
                            ..Column::default()
                        })
                        .collect(),
                })
                .collect(),
        };
        let pos = self.insert_position(folder)?;
        let snapshot = (
            self.cols.len(),
            self.news.clone(),
            self.after.clone(),
            self.layers.clone(),
        );
        self.news.wins.push(NewWin {
            idx,
            tpl,
            header: h,
            label,
            folder: folder.to_vec(),
            whole: None,
        });
        self.shift_notes(1);
        // The new window takes the id the first book without one may have now.
        self.shift_loose(1);
        let f = self.folder_mut(folder)?;
        f.windows
            .insert(pos.min(f.windows.len()), Window::Workbook(wb));
        for (k, s) in sheets.iter().enumerate() {
            if let Err(e) = self.build_sheet(idx, k, id, name, s, tpl, tpl_layer) {
                // Undo this window: nothing of it stays in the edit.
                self.cols.truncate(snapshot.0);
                self.news = snapshot.1;
                self.after = snapshot.2;
                self.layers = snapshot.3;
                self.shift_loose(-1);
                self.by_ref = self
                    .cols
                    .iter()
                    .enumerate()
                    .map(|(k, x)| (x.cref.clone(), k))
                    .collect();
                return Err(e);
            }
        }
        self.edited_books.insert(id);
        Ok(id)
    }

    /// Adds a sheet to the workbook `book` of the file as read.
    pub fn add_sheet(&mut self, book: WindowId, sheet: &NewSheet) -> Result<()> {
        self.check_text_allowed("a new sheet")?;
        self.check_new_window()?;
        let b = match self.before.project.root.window(book) {
            Some(Window::Workbook(b)) => b.clone(),
            _ => {
                return Err(refuse(format!(
                    "no workbook with id {} in the file as read",
                    book.0
                )));
            }
        };
        let w = (book.0 as usize).wrapping_sub(1);
        if w >= self.window_count() {
            return Err(refuse(format!(
                "workbook {:?} has no worksheet window in the file",
                b.name
            )));
        }
        let count =
            self.layer_count_read(w) + self.news.layers.iter().filter(|l| l.win == w).count();
        let now_sheets = match self.after.root.window(book) {
            Some(Window::Workbook(a)) => a.sheets.len(),
            _ => 0,
        };
        if now_sheets != count || b.sheets.len() != self.layer_count_read(w) {
            return Err(refuse(format!(
                "workbook {:?} holds sheets the writer cannot tell apart",
                b.name
            )));
        }
        if let Some(Window::Workbook(a)) = self.after.root.window(book)
            && a.sheets.iter().any(|s| s.name == sheet.name)
        {
            return Err(refuse(format!(
                "workbook {:?} has a sheet {:?} already",
                b.name, sheet.name
            )));
        }
        // Sheet indices of the file's layers must be 0..n: the new one takes n.
        let mut idx: Vec<u8> = Vec::new();
        for l in 0..self.layer_count_read(w) {
            let v = self
                .layer_view(w, l)
                .ok_or_else(|| refuse("a sheet of the book has a form the writer does not copy"))?;
            idx.push(*v.header.get(LAYER_INDEX).ok_or_else(|| refuse("this older file keeps the sheet in a form that cannot take this change yet (layer header too short)"))?);
        }
        let mut sorted = idx.clone();
        sorted.sort_unstable();
        if sorted != (0..sorted.len() as u8).collect::<Vec<_>>() || count != sorted.len() {
            return Err(refuse(format!(
                "the sheet indices of workbook {:?} are not 0 to {}",
                b.name,
                sorted.len().saturating_sub(1)
            )));
        }
        self.check_new_columns(&b.name, count, sheet)?;
        // The template: the book's last stored sheet that can be copied.
        let mut why = String::new();
        let mut tpl_layer = None;
        for l in (0..self.layer_count_read(w)).rev() {
            match self.layer_template(w, l, &sheet.name) {
                Ok(_) => {
                    tpl_layer = Some(l);
                    break;
                }
                Err(e) => why = e,
            }
        }
        let Some(tpl_layer) = tpl_layer else {
            return Err(refuse(format!(
                "no sheet of workbook {:?} can be copied: {why}",
                b.name
            )));
        };
        let snapshot = (
            self.cols.len(),
            self.news.clone(),
            self.after.clone(),
            self.layers.clone(),
        );
        if let Some(Window::Workbook(a)) = self.after.root.window_mut(book) {
            a.sheets.push(Worksheet {
                name: sheet.name.clone(),
                columns: sheet
                    .columns
                    .iter()
                    .map(|c| Column {
                        name: c.name.clone(),
                        designation: c.designation,
                        width: c.width,
                        hidden: c.hidden,
                        sampling: c.sampling,
                        data: ColumnData::Numeric(Vec::new()),
                        ..Column::default()
                    })
                    .collect(),
            });
        }
        if let Err(e) = self.build_sheet_from(w, count, book, &b.name, sheet, w, tpl_layer) {
            self.cols.truncate(snapshot.0);
            self.news = snapshot.1;
            self.after = snapshot.2;
            self.layers = snapshot.3;
            self.by_ref = self
                .cols
                .iter()
                .enumerate()
                .map(|(k, x)| (x.cref.clone(), k))
                .collect();
            return Err(e);
        }
        self.edited_books.insert(book);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn build_sheet(
        &mut self,
        win: usize,
        layer: usize,
        id: WindowId,
        book: &str,
        s: &NewSheet,
        tpl: usize,
        tpl_layer: usize,
    ) -> Result<()> {
        self.build_sheet_from(win, layer, id, book, s, tpl, tpl_layer)
    }

    /// Creates layer `layer` of window `win` (new or not) as a copy of layer `tpl_layer` of file
    /// window `tpl_win`, with its columns.
    #[allow(clippy::too_many_arguments)]
    fn build_sheet_from(
        &mut self,
        win: usize,
        layer: usize,
        id: WindowId,
        book: &str,
        s: &NewSheet,
        tpl_win: usize,
        tpl_layer: usize,
    ) -> Result<()> {
        let rename_from = self
            .layer_template(tpl_win, tpl_layer, &s.name)
            .map_err(|e| refuse(format!("no sheet to copy: {e}")))?;
        let view = self
            .layer_view(tpl_win, tpl_layer)
            .ok_or_else(|| refuse("no sheet to copy"))?;
        let mut lh = view.header.clone();
        let n = s.columns.len();
        for at in SHEET_COLS {
            put_u16(&mut lh, at, n as u16)?;
        }
        put_u32(&mut lh, SHEET_ROWS, 0)?;
        lh[LAYER_INDEX] = u8::try_from(layer).map_err(|_| refuse("more than 255 sheets"))?;
        let oid = self.next_object_id();
        put_u32(&mut lh, LAYER_ID, oid)?;
        if !self.is_opju() {
            let f = lh
                .get_mut(LAYER_NAME..LAYER_NAME + LAYER_NAME_LEN)
                .ok_or_else(|| refuse("layer header too short"))?;
            f.fill(0);
            let enc = CodePage::default().encode(&s.name).unwrap_or_default();
            f[..enc.len()].copy_from_slice(&enc);
        }
        self.layers.insert((win, layer), LayerEdit { header: lh });
        self.news.layers.push(NewLayer {
            win,
            layer,
            tpl_win,
            tpl_layer,
            name: s.name.clone(),
            rename_from,
        });
        let suffix = if layer == 0 {
            String::new()
        } else {
            format!("@{}", layer + 1)
        };
        for (k, c) in s.columns.iter().enumerate() {
            let m = self.model_for(c)?;
            let t = self.cols[m].clone();
            let dsname = format!("{book}_{}{suffix}", c.name);
            if self
                .graph
                .ds_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&dsname))
            {
                return Err(refuse(format!(
                    "the file holds data named {dsname:?} already (a sheet was removed from this book before)"
                )));
            }
            let new_ds = self.n_datasets + self.cols.iter().filter(|x| x.new).count();
            let did = u16::try_from(new_ds + 1).map_err(|_| refuse("more than 65535 datasets"))?;
            let mut header = t.header.clone();
            let f = header
                .get_mut(DS_NAME_OFF..DS_NAME_OFF + DS_NAME_LEN)
                .ok_or_else(|| refuse("dataset header too short"))?;
            f.fill(0);
            f[..dsname.len()].copy_from_slice(dsname.as_bytes());
            super::put_sampling(&mut header, c.sampling)?;
            let mut curve_header = t.curve_header.clone();
            put_u16(&mut curve_header, CURVE_DS, did)?;
            let f = curve_header
                .get_mut(CURVE_NAME..CURVE_NAME + CURVE_NAME_LEN)
                .ok_or_else(|| refuse("column header too short"))?;
            f.fill(0);
            f[..c.name.len()].copy_from_slice(c.name.as_bytes());
            curve_header[CURVE_DESIGNATION] = designation_code(c.designation);
            // Never the template column's mark or width.
            if let Some(f) = curve_header.get_mut(crate::decode::CURVE_FLAGS) {
                if c.hidden {
                    *f &= !crate::decode::CURVE_SHOWN;
                } else {
                    *f |= crate::decode::CURVE_SHOWN;
                }
            }
            if let Some(f) = curve_header.get_mut(CURVE_WIDTH..CURVE_WIDTH + 2) {
                f.copy_from_slice(&c.width.to_le_bytes());
            } else if c.width != 0 {
                return Err(refuse("column header too short to hold a width"));
            }
            let cref = ColumnRef {
                book: book.into(),
                book_id: id,
                sheet: s.name.clone(),
                column: c.name.clone(),
            };
            let mut forms = blob::NumberForms::default();
            if c.date {
                forms.dates = true;
            }
            let i = self.cols.len();
            self.cols.push(Col {
                cref: cref.clone(),
                ds: new_ds,
                win,
                layer,
                curve: k,
                new: true,
                deleted: false,
                header,
                curve_header,
                label: Vec::new(),
                kind: t.kind,
                orig: Some(Vec::new()),
                forms,
                cells: Some(Vec::new()),
                range: Some(Range::Values),
                values_dirty: true,
                curve_dirty: true,
                label_dirty: true,
                trailer: t.trailer,
                loose: false,
                mask: Vec::new(),
                mask_dirty: false,
            });
            self.by_ref.insert(cref.clone(), i);
            self.set_values(&cref, &c.data)?;
            if !c.long_name.is_empty() || !c.units.is_empty() || !c.comments.is_empty() {
                self.set_label(&cref, Some(&c.long_name), Some(&c.units), Some(&c.comments))?;
            }
        }
        Ok(())
    }

    /// A sheet this edit adds takes no further change in the same edit.
    pub(super) fn refuse_in_new_window(&self, book: WindowId, sheet: &str) -> Result<()> {
        if self.cols.iter().any(|c| {
            c.new
                && c.cref.book_id == book
                && c.cref.sheet == sheet
                && self.news.has_layer(c.win, c.layer)
        }) {
            return Err(refuse(
                "the sheet is added by this edit; save first, then change it",
            ));
        }
        Ok(())
    }

    /// Refused where a new window or sheet would not keep the numbers or the tree right.
    pub(super) fn check_new_window(&self) -> Result<()> {
        if self.cols.iter().any(|c| c.deleted) {
            return Err(refuse(
                "a column was deleted in this edit; save first, then add the window",
            ));
        }
        if self.before.project.root.all_windows().iter().any(|w| {
            let loose = self
                .cols
                .iter()
                .any(|c| c.loose && c.cref.book_id == w.id());
            matches!(w, Window::Workbook(_)) && w.id().0 as usize > self.window_count() && !loose
        }) {
            return Err(refuse(
                "the file holds a book that is not one of its windows",
            ));
        }
        Ok(())
    }

    /// Notes are numbered after the windows: each new window moves them up by one.
    pub(super) fn shift_notes(&mut self, by: u32) {
        fn go(f: &mut Folder, by: u32) {
            for w in &mut f.windows {
                if let Window::Note(n) = w {
                    n.id = WindowId(n.id.0 + by);
                }
            }
            for s in &mut f.folders {
                go(s, by);
            }
        }
        go(&mut self.after.root, by);
    }

    /// Books of datasets with no window are numbered after the windows and notes: each new
    /// window moves them up by one, their columns here and every graph that plots from them
    /// with them. The file stores none of these numbers.
    pub(super) fn shift_loose(&mut self, by: i32) {
        let loose: std::collections::BTreeSet<WindowId> = self
            .cols
            .iter()
            .filter(|c| c.loose)
            .map(|c| c.cref.book_id)
            .collect();
        if loose.is_empty() {
            return;
        }
        let moved = |id: WindowId| WindowId(id.0.saturating_add_signed(by));
        for c in &mut self.cols {
            if c.loose {
                c.cref.book_id = moved(c.cref.book_id);
            }
        }
        self.by_ref = self
            .cols
            .iter()
            .enumerate()
            .map(|(k, c)| (c.cref.clone(), k))
            .collect();
        fn go(f: &mut Folder, by: i32, loose: &std::collections::BTreeSet<WindowId>) {
            for w in &mut f.windows {
                match w {
                    Window::Workbook(b) if loose.contains(&b.id) => {
                        b.id = WindowId(b.id.0.saturating_add_signed(by));
                    }
                    Window::Graph(g) => g.refs_mut(&mut |r| {
                        if loose.contains(&r.book_id) {
                            r.book_id = WindowId(r.book_id.0.saturating_add_signed(by));
                        }
                    }),
                    _ => {}
                }
            }
            for s in &mut f.folders {
                go(s, by, loose);
            }
        }
        go(&mut self.after.root, by, &loose);
    }

    pub(super) fn folder_mut(&mut self, path: &[String]) -> Result<&mut Folder> {
        let mut f = &mut self.after.root;
        for n in path {
            let at = f
                .folders
                .iter()
                .position(|x| x.name == *n)
                .ok_or_else(|| refuse(format!("no folder {n:?}")))?;
            f = &mut f.folders[at];
        }
        Ok(f)
    }

    /// The folder `path` names, one of its name among its siblings.
    pub(super) fn check_folder(&self, path: &[String]) -> Result<()> {
        if let Backend::Opju(o, tail) = &self.backend
            && let Some(mut node) = o.tree().root.as_ref()
        {
            for n in path {
                let name = |s: &&FolderNode| {
                    String::from_utf8_lossy(s.name.split(|&b| b == 0).next().unwrap_or_default())
                        == *n
                };
                match node.folders.iter().find(name) {
                    Some(x) => node = x,
                    None => break,
                }
            }
            if tail.table.is_some_and(|t| node.leaves_end > t) {
                return Err(refuse(
                    "the folder is the last of the tree and the thumbnail table starts where its entries end; the end of its entries cannot be told",
                ));
            }
        }
        let mut f = &self.after.root;
        for n in path {
            let hits: Vec<&Folder> = f.folders.iter().filter(|x| x.name == *n).collect();
            match hits[..] {
                [x] => f = x,
                [] => return Err(refuse(format!("no folder {n:?}"))),
                _ => {
                    return Err(refuse(format!(
                        "two folders are named {n:?}; the path cannot say which"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Where a window appended to the tree's folder lands among the folder's windows as the
    /// reader lists them: after every window and note the folder's entries list.
    pub(super) fn insert_position(&self, path: &[String]) -> Result<usize> {
        let mut f = &self.after.root;
        for n in path {
            f = f
                .folders
                .iter()
                .find(|x| x.name == *n)
                .ok_or_else(|| refuse(format!("no folder {n:?}")))?;
        }
        // The reader lists the folder's entries in order, then (root only) windows the tree
        // does not list. Those are the windows whose index the tree names nowhere.
        let listed: Vec<u32> = self.listed_ids();
        let mut pos = 0;
        for (i, w) in f.windows.iter().enumerate() {
            if listed.contains(&w.id().0) {
                pos = i + 1;
            }
        }
        if path.is_empty() && !self.has_tree() {
            // No tree: windows first, then notes.
            pos = f
                .windows
                .iter()
                .take_while(|w| !matches!(w, Window::Note(_)))
                .count();
        }
        Ok(pos)
    }

    fn has_tree(&self) -> bool {
        match &self.backend {
            Backend::Opju(..) => true,
            Backend::Opj(rf) => rf.tree.is_some(),
        }
    }

    /// Ids of the windows and notes the project tree lists.
    fn listed_ids(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let n_windows = (self.window_count() + self.news.wins.len()) as u32;
        out.extend(self.news.wins.iter().map(|w| w.idx as u32 + 1));
        let mut leaf = |kind: u32, index: u32| {
            out.push(if kind == 0x10_0000 {
                n_windows + index + 1
            } else {
                index + 1
            });
        };
        match &self.backend {
            Backend::Opju(o, _) => {
                fn go(f: &FolderNode, leaf: &mut dyn FnMut(u32, u32)) {
                    for l in &f.leaves {
                        if l.payload.len() >= 8 {
                            leaf(
                                u32::from_le_bytes(l.payload[0..4].try_into().expect("4")),
                                u32::from_le_bytes(l.payload[4..8].try_into().expect("4")),
                            );
                        }
                    }
                    for s in &f.folders {
                        go(s, leaf);
                    }
                }
                if let Some(r) = &o.tree().root {
                    go(r, &mut leaf);
                }
            }
            Backend::Opj(rf) => {
                fn go(f: &FolderRec, leaf: &mut dyn FnMut(u32, u32)) {
                    for l in &f.files {
                        let p = &l.data.payload;
                        if p.len() >= 8 {
                            leaf(
                                u32::from_le_bytes(p[0..4].try_into().expect("4")),
                                u32::from_le_bytes(p[4..8].try_into().expect("4")),
                            );
                        }
                    }
                    for s in &f.folders {
                        go(s, leaf);
                    }
                }
                if let Some(t) = &rf.tree {
                    go(&t.root, &mut leaf);
                }
            }
        }
        out
    }

    // -- writing ------------------------------------------------------------------------------

    /// The header of layer `layer` of window `win`, new or edited.
    fn new_layer_header(&self, win: usize, layer: usize) -> Vec<u8> {
        self.layers[&(win, layer)].header.clone()
    }

    /// The new curve records of a new layer, in order.
    fn new_curves(&self, win: usize, layer: usize) -> Vec<&Col> {
        let mut v: Vec<&Col> = self
            .cols
            .iter()
            .filter(|c| c.new && c.win == win && c.layer == layer)
            .collect();
        v.sort_by_key(|c| c.curve);
        v
    }

    /// `.opj`: the window and layer records of the new windows and sheets, and their tree entries.
    pub(super) fn newwin_into_opj(&self, rf: &mut RecordFile) -> Result<()> {
        for nw in &self.news.wins {
            rf.windows.push(match &nw.whole {
                Some(Whole::Opj(w)) => (**w).clone(),
                _ => WindowRec {
                    header: Record::new(nw.header.clone()),
                    layers: Vec::new(),
                },
            });
        }
        for (w, layer) in &self.news.layer_recs {
            rf.windows[*w].layers.push(layer.clone());
        }
        let mut layers = self.news.layers.clone();
        layers.sort_by_key(|l| (l.win, l.layer));
        let Backend::Opj(src) = &self.backend else {
            return Err(refuse("not an .opj file"));
        };
        for l in &layers {
            let t: &LayerRec = &src.windows[l.tpl_win].layers[l.tpl_layer];
            let mut annotations: Vec<AnnotationRec> = t.annotations.clone();
            let from = self
                .layer_view(l.tpl_win, l.tpl_layer)
                .map(|v| v.name)
                .unwrap_or_default();
            for a in &mut annotations {
                if annotation_name(&a.header.payload) == LGS {
                    continue;
                }
                let fix = |r: &mut Record| {
                    if let Some(n) = patch_name(&r.payload, &from, &l.name) {
                        r.payload = n;
                    }
                };
                if annotation_name(&a.header.payload) == GRID
                    && from.len() != l.name.len()
                    && let Block2::Data(b2) = &mut a.block2
                    && let Some((b1, n)) =
                        rename_grid(&a.block1.payload, &b2.payload, &from, &l.name)
                {
                    a.block1.payload = b1;
                    b2.payload = n;
                    continue;
                }
                fix(&mut a.block1);
                if let Block2::Data(b2) = &mut a.block2 {
                    fix(b2);
                }
                fix(&mut a.block3);
            }
            if let Some(from) = &l.rename_from {
                for a in &mut annotations {
                    if annotation_name(&a.header.payload) == LGS
                        && let Block2::Data(b2) = &mut a.block2
                    {
                        let n = rename_lgs(&b2.payload, from, &l.name)
                            .ok_or_else(|| refuse("grid settings cannot be renamed"))?;
                        a.block1.payload[LGS_SIZE..LGS_SIZE + 2]
                            .copy_from_slice(&(n.len() as u16).to_le_bytes());
                        b2.payload = n;
                    }
                }
            }
            let curves = self
                .new_curves(l.win, l.layer)
                .into_iter()
                .map(|c| CurveRec {
                    header: Record::new(c.curve_header.clone()),
                    data: Record::new(c.label.clone()),
                })
                .collect();
            let layer = LayerRec {
                header: Record::new(self.new_layer_header(l.win, l.layer)),
                annotations,
                curves,
                axis_breaks: Vec::new(),
                axis_params: Default::default(),
            };
            let target = &mut rf.windows[l.win].layers;
            if target.len() != l.layer {
                return Err(refuse(
                    "a new sheet does not follow the window's last sheet",
                ));
            }
            target.push(layer);
        }
        // Tree entries. The number before the tree counts its bytes: an entry takes 24.
        if let Some(t) = rf.tree.as_mut()
            && t.pre1.payload.len() == 4
            && let Some(v) = u32_at(&t.pre1.payload, 0)
        {
            let v = v + 24 * self.news.wins.len() as u32;
            t.pre1.payload = v.to_le_bytes().to_vec();
        }
        for nw in &self.news.wins {
            let Some(t) = rf.tree.as_mut() else {
                continue;
            };
            let mut f = &mut t.root;
            for n in &nw.folder {
                let cp = CodePage::default();
                let at = f
                    .folders
                    .iter()
                    .position(|x| cp.decode_cstr(&x.name.payload) == *n)
                    .ok_or_else(|| refuse(format!("no folder {n:?} in the tree")))?;
                f = &mut f.folders[at];
            }
            let mut data = 0u32.to_le_bytes().to_vec();
            data.extend((nw.idx as u32).to_le_bytes());
            f.files.push(LeafRec {
                pre: Record::new(Vec::new()),
                data: Record::new(data),
            });
        }
        Ok(())
    }

    /// The bytes and records of the new layer `l` as `.opju` writes them.
    fn opju_layer_group(&self, o: &Opju, l: &NewLayer) -> Result<Group> {
        let t = o.tree();
        let tl = &t.windows[l.tpl_win].layers[l.tpl_layer];
        let src = &self.bytes;
        let mut g = Group::default();
        let from = self
            .layer_view(l.tpl_win, l.tpl_layer)
            .map(|v| v.name)
            .unwrap_or_default();
        let header = self.new_layer_header(l.win, l.layer);
        g.bytes.extend(encode::token_record(&header));
        g.bytes.extend(name_bytes(l.name.as_bytes()));
        g.bytes
            .extend_from_slice(&src[tl.storage.offset..tl.storage.end]);
        g.recs.push(("layer record", header));
        g.recs.push(("layer record", tl.storage.payload.clone()));
        if own_settings(&tl.extra.payload) {
            g.bytes.extend(name_bytes(&LAYER_EXTRA));
            g.recs.push(("layer record", LAYER_EXTRA.to_vec()));
        } else {
            g.bytes
                .extend_from_slice(&src[tl.extra.offset..tl.extra.end]);
            g.recs.push(("layer record", tl.extra.payload.clone()));
        }
        g.recs.push(("sheet name", l.name.as_bytes().to_vec()));
        for a in &tl.annotations {
            let mut recs: Vec<&Rec> = vec![&a.header, &a.storage, &a.block1, &a.block2, &a.block3];
            recs.extend(a.extras.iter());
            let lgs = annotation_name(&a.header.payload) == LGS;
            match (&l.rename_from, lgs) {
                (Some(from), true) => {
                    let n = rename_lgs(&a.block2.payload, from, &l.name)
                        .ok_or_else(|| refuse("grid settings cannot be renamed"))?;
                    let mut b1 = a.block1.payload.clone();
                    b1[LGS_SIZE..LGS_SIZE + 2].copy_from_slice(&(n.len() as u16).to_le_bytes());
                    for (k, r) in recs.iter().enumerate() {
                        let (bytes, payload) = match k {
                            2 => (encode::token_record(&b1), b1.clone()),
                            3 => (lz4_record(&n), n.clone()),
                            _ => (src[r.offset..r.end].to_vec(), r.payload.clone()),
                        };
                        g.bytes.extend(bytes);
                        g.recs.push(("annotation record", payload));
                    }
                }
                _ => {
                    for r in recs {
                        match patch_name(&r.payload, &from, &l.name) {
                            Some(n) if !lgs => {
                                g.bytes.extend(lz4_record(&n));
                                g.recs.push(("annotation record", n));
                            }
                            _ => {
                                g.bytes.extend_from_slice(&src[r.offset..r.end]);
                                g.recs.push(("annotation record", r.payload.clone()));
                            }
                        }
                    }
                }
            }
        }
        g.bytes.extend_from_slice(&LIST_END);
        for c in self.new_curves(l.win, l.layer) {
            let it = [
                ("column header", Item::Token(c.curve_header.clone())),
                ("column storage", Item::Raw(Vec::new())),
                ("column label", Item::Label(c.label.clone())),
                ("column extra", Item::Raw(Vec::new())),
            ];
            for (kind, item) in it {
                item.write(&mut g.bytes);
                g.recs.push((kind, item.payload().into_owned()));
            }
        }
        g.bytes.extend_from_slice(&LIST_END);
        for _ in 0..4 {
            g.bytes.extend_from_slice(&LIST_END);
        }
        g.bytes.extend_from_slice(&src[tl.tail.offset..tl.tail.end]);
        g.recs.push(("layer tail", tl.tail.payload.clone()));
        Ok(g)
    }

    /// `.opju`: the records of the new windows and sheets, and their entries in the tree.
    pub(super) fn newwin_into_opju(&self, o: &Opju, ch: &mut Changes) -> Result<()> {
        let t = o.tree();
        // New sheets of existing windows go after the window's last layer.
        let mut ex: Vec<&NewLayer> = self
            .news
            .layers
            .iter()
            .filter(|l| l.win < t.windows.len())
            .collect();
        ex.sort_by_key(|l| (l.win, l.layer));
        for l in ex {
            let last = t.windows[l.win]
                .layers
                .last()
                .ok_or_else(|| refuse("the window has no sheet to follow"))?;
            let g = self.opju_layer_group(o, l)?;
            ch.insert(last.tail.end, vec![Item::Group(g)]);
        }
        for (w, g) in &self.news.layer_groups {
            let last = t.windows[*w]
                .layers
                .last()
                .ok_or_else(|| refuse("the graph has no layer to follow"))?;
            ch.insert(last.tail.end, vec![Item::Group(g.clone())]);
        }
        for &(w, l) in &self.news.dropped {
            let layer = &t.windows[w].layers[l];
            ch.cut(layer.header.offset, layer.tail.end);
        }
        // New windows go after the last window.
        let last = t
            .windows
            .last()
            .ok_or_else(|| refuse("the file has no window to add one after"))?;
        for nw in &self.news.wins {
            if let Some(Whole::Opju(g)) = &nw.whole {
                ch.insert(last.tail.end, vec![Item::Group(g.clone())]);
                continue;
            }
            let tw = &t.windows[nw.tpl];
            let mut g = Group::default();
            g.bytes.extend(encode::token_record(&nw.header));
            g.bytes.extend(name_bytes(&nw.label));
            for r in [&tw.storage, &tw.extra] {
                g.bytes.extend_from_slice(&self.bytes[r.offset..r.end]);
            }
            g.recs.push(("window record", nw.header.clone()));
            g.recs.push(("window record", tw.storage.payload.clone()));
            g.recs.push(("window record", tw.extra.payload.clone()));
            g.recs.push(("window label", nw.label.clone()));
            let mut layers: Vec<&NewLayer> = self
                .news
                .layers
                .iter()
                .filter(|l| l.win == nw.idx)
                .collect();
            layers.sort_by_key(|l| l.layer);
            for l in layers {
                let lg = self.opju_layer_group(o, l)?;
                g.bytes.extend(lg.bytes);
                g.recs.extend(lg.recs);
            }
            g.bytes.extend_from_slice(&LIST_END);
            g.bytes.extend(encode::raw_record(&[]));
            g.recs.push(("window tail", Vec::new()));
            ch.insert(last.tail.end, vec![Item::Group(g)]);
        }
        // The tree: one entry per new window, in its folder; the count follows.
        let mut per: Vec<(Vec<String>, Vec<&NewWin>)> = Vec::new();
        for nw in &self.news.wins {
            match per.iter_mut().find(|(p, _)| *p == nw.folder) {
                Some((_, v)) => v.push(nw),
                None => per.push((nw.folder.clone(), vec![nw])),
            }
        }
        let root = t
            .root
            .as_ref()
            .ok_or_else(|| refuse("the file has no project tree"))?;
        // The number before the tree counts its bytes.
        let mut grown = 0;
        for (path, wins) in per {
            let mut f = root;
            let mut dfs = 0usize;
            // Index of the folder in the walk order used by `flatten`.
            fn count(f: &FolderNode) -> usize {
                1 + f.folders.iter().map(count).sum::<usize>()
            }
            for n in &path {
                dfs += 1;
                let mut found = None;
                for s in &f.folders {
                    if String::from_utf8_lossy(s.name.split(|&b| b == 0).next().unwrap_or_default())
                        == *n
                    {
                        found = Some(s);
                        break;
                    }
                    dfs += count(s);
                }
                f = found.ok_or_else(|| refuse(format!("no folder {n:?} in the tree")))?;
            }
            let n = f.leaves.len() + wins.len();
            ch.put(
                f.leaf_count.0,
                f.leaf_count.1,
                Item::Blob(varint(2 * n as u64)),
            );
            let sample = f
                .leaves
                .first()
                .or_else(|| root.leaves.first())
                .map(|l| l.frame);
            if sample.is_some_and(|s| s != Frame::Token) {
                return Err(refuse(
                    "the tree's entries are framed in a form the writer does not write",
                ));
            }
            for nw in wins {
                let mut data = 0u32.to_le_bytes().to_vec();
                data.extend((nw.idx as u32).to_le_bytes());
                let mut bytes = vec![0u8];
                bytes.extend(encode::token_record(&data));
                bytes.push(0);
                grown += bytes.len();
                ch.insert(f.leaves_end, vec![Item::Blob(bytes)]);
                ch.leaves.push((dfs, data));
            }
            grown += varint(2 * n as u64).len() - (f.leaf_count.1 - f.leaf_count.0);
        }
        if grown > 0 {
            let v = u32_at(&self.bytes, t.size_at)
                .ok_or_else(|| refuse("the project tree does not state its size"))?;
            let v = v + grown as u32;
            ch.put(
                t.size_at,
                t.size_at + 4,
                Item::Blob(v.to_le_bytes().to_vec()),
            );
        }
        Ok(())
    }
}
