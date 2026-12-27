//! New matrix windows (`docs/format/new-windows.md`, "Matrix windows").
//!
//! A new matrix is a copy of a matrix window of the same file. Its name, long name (the
//! comment), dates, ids, sheet names, sizes, XY mapping and values are set; every other byte is
//! as the copied window has it, except what belongs to the copied values (the image view, the
//! mask, a stored picture), which is left out. The written file is read back and compared like
//! every other edit.

use super::newwin::{
    Group, LIST_END, NewWin, Whole, lz4_record, name_bytes, patch_name, rename_grid, rename_lgs,
    valid_book_name, valid_label,
};
use super::*;
use crate::opju_tree::Rec;
use crate::records::{AnnotationRec, Block2, CurveRec, LayerRec, WindowRec};
use exodus_model::MatrixBook;

/// The annotations a matrix layer may hold to be copied; the image view and the mask are left
/// out of the copy.
const KEPT: [&str; 8] = [
    "_LGS2",
    "__WIOTN",
    "__LayerGridStyle",
    "__LayerInfoStorage",
    "X1",
    "X2",
    "Y1",
    "Y2",
];
const LEFT_OUT: [&str; 2] = ["IMAGE1", "MASK1"];
const EXTENTS: [&str; 4] = ["X1", "X2", "Y1", "Y2"];
/// A matrix layer header: columns (twice), rows, the layer id.
const COLS: usize = 0x2B;
const COLS_AGAIN: usize = 0x151;
const ROWS_AT: usize = 0x52;
const ID_AT: usize = 0x101;
const NAME_AT: usize = 0xD2;
/// A matrix curve record: the dataset number and the number of values.
const CURVE_DATASET: usize = 0x04;
const CURVE_COUNT: usize = 0x0B;
/// A dataset header: data type, value count, first and past-last row, the places of the first
/// smallest and first largest value, value size.
const DTYPE: usize = 0x16;
const COUNT: usize = 0x19;
const AT_MIN: usize = 0x35;
const AT_MAX: usize = 0x39;
const VALUE_SIZE: usize = 0x3D;
const DOUBLES: u16 = 0x6001;
const PLAIN_EXTRA: [u8; 16] = [
    0x01, 0x09, 0x5F, 0x53, 0x45, 0x50, 0x44, 0x04, 0x02, 0x04, 0, 0, 0, 0, 0, 0,
];
/// How many windows of the file are tried as the copy before the matrix is refused.
const TRIES: usize = 4;

/// A dataset of a new matrix sheet.
#[derive(Clone, Debug)]
pub(super) struct NewData {
    pub header: Vec<u8>,
    pub values: Vec<f64>,
}

/// An annotation of the template: its name and the records that may hold the sheet's name.
struct Note<'a> {
    name: String,
    records: Vec<&'a [u8]>,
}

fn note_name(h: &[u8]) -> String {
    let n = h.get(0x46..).unwrap_or_default();
    String::from_utf8_lossy(n.split(|&b| b == 0).next().unwrap_or_default()).into_owned()
}

fn holds(hay: &[u8], needle: &[u8]) -> bool {
    needle.len() >= 3 && hay.windows(needle.len()).any(|w| w == needle)
}

/// The text of an extent annotation: the number, a NUL, and zeros up to the length the copied
/// one had.
fn extent_text(v: f64, len: usize) -> Vec<u8> {
    let mut t = v.to_string();
    if t.len() > 24 {
        t = format!("{v:e}");
    }
    let mut out = t.into_bytes();
    out.push(0);
    out.resize(out.len().max(len), 0);
    out
}

fn extent(s: &exodus_model::MatrixSheet, name: &str) -> f64 {
    match name {
        "X1" => s.x.0,
        "X2" => s.x.1,
        "Y1" => s.y.0,
        _ => s.y.1,
    }
}

/// Whether the sheet maps its columns and rows to 1..=n, as a matrix without extents reads.
fn plain_mapping(s: &exodus_model::MatrixSheet) -> bool {
    s.x == (1.0, s.columns as f64) && s.y == (1.0, s.rows as f64)
}

fn no(why: impl Into<String>) -> Error {
    refuse(why)
}

impl ProjectEdit {
    /// Adds a new matrix window holding `book`, in the subfolder `folder` (names from the root;
    /// empty is the root), and returns its window id in the file as it will be written.
    ///
    /// The window is a copy of a matrix window of the file; [`ProjectEdit::to_bytes`] writes
    /// it after every other edit, and [`ProjectEdit::project`] does not list it. Values are
    /// stored as doubles. Refused, with the reason, when the file has no matrix that can be
    /// copied or the file cannot hold what `book` holds.
    pub fn add_matrix(&mut self, book: &MatrixBook, folder: &[String]) -> Result<WindowId> {
        let (_, id) = apply(&self.to_bytes()?, book, folder)?;
        self.matrices_new.push((book.clone(), folder.to_vec()));
        Ok(id)
    }

    /// Layer 0 of window `w` as the template of a matrix: its sheet name and annotations, or
    /// why it cannot be copied.
    fn matrix_source(&self, w: usize) -> std::result::Result<(String, Vec<Note<'_>>), String> {
        let (name, notes, curves) = match &self.backend {
            Backend::Opju(o, _) => {
                let l = o.tree().windows[w]
                    .layers
                    .first()
                    .ok_or("it has no sheet")?;
                let notes = l.annotations.iter().map(|a| {
                    let mut records: Vec<&[u8]> = vec![&a.storage.payload, &a.block3.payload];
                    records.extend([&a.block1, &a.block2].map(|r| r.payload.as_slice()));
                    records.extend(a.extras.iter().map(|e| e.payload.as_slice()));
                    Note {
                        name: note_name(&a.header.payload),
                        records,
                    }
                });
                (
                    String::from_utf8_lossy(&l.name).into_owned(),
                    notes.collect::<Vec<_>>(),
                    l.curves.len(),
                )
            }
            Backend::Opj(rf) => {
                let l = rf.windows[w].layers.first().ok_or("it has no sheet")?;
                let mut notes = Vec::new();
                for a in &l.annotations {
                    let Block2::Data(b2) = &a.block2 else {
                        return Err("it holds a group of objects".into());
                    };
                    notes.push(Note {
                        name: note_name(&a.header.payload),
                        records: vec![&a.block1.payload, &b2.payload, &a.block3.payload],
                    });
                }
                let name = l.header.payload.get(NAME_AT..NAME_AT + 32).unwrap_or(&[]);
                (CodePage::default().decode_cstr(name), notes, l.curves.len())
            }
        };
        if curves != 1 {
            return Err(format!("its sheet has {curves} data records, not one"));
        }
        if let Some(n) = notes
            .iter()
            .find(|n| !KEPT.contains(&n.name.as_str()) && !LEFT_OUT.contains(&n.name.as_str()))
        {
            return Err(format!("its sheet holds an object {:?}", n.name));
        }
        Ok((name, notes))
    }

    fn matrix_header(&self, w: usize) -> &[u8] {
        match &self.backend {
            Backend::Opju(o, _) => &o.tree().windows[w].layers[0].header.payload,
            Backend::Opj(rf) => &rf.windows[w].layers[0].header.payload,
        }
    }

    fn dataset_header(&self, d: usize) -> &[u8] {
        match &self.backend {
            Backend::Opju(o, _) => &o.tree().datasets[d].header.payload,
            Backend::Opj(rf) => &rf.datasets[d].header.payload,
        }
    }

    /// The matrix window `w` as the copy for `book`: the file's dataset of its first sheet, or
    /// why it cannot be used.
    fn matrix_template(&self, w: usize, book: &MatrixBook) -> std::result::Result<usize, String> {
        let id = WindowId(w as u32 + 1);
        let Some(Window::Matrix(m)) = self.before.project.root.window(id) else {
            return Err("it is not a matrix".into());
        };
        if m.sheets.first().is_none_or(|s| s.values.is_empty()) {
            return Err("its values are not in the file".into());
        }
        let wh = match &self.backend {
            Backend::Opju(o, _) => &o.tree().windows[w].header.payload,
            Backend::Opj(rf) => &rf.windows[w].header.payload,
        };
        // The comment goes into the window's label: older `.opj` headers have no room for it.
        if wh.len() < 0x97 {
            return Err("its window header is of an older form with no room for a comment".into());
        }
        let cp = self.graph.cp;
        let ds = self
            .graph
            .ds_names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&m.name))
            .ok_or("its data cannot be found")?;
        let h = self.dataset_header(ds);
        if h.len() < 0x71 || u16_at(h, DTYPE) != Some(DOUBLES) || !matches!(h[VALUE_SIZE], 0 | 8) {
            return Err("its values are not stored as doubles".into());
        }
        let (sheet, notes) = self.matrix_source(w)?;
        let lh = self.matrix_header(w);
        if lh.len() < NAME_AT + 32 {
            return Err("its sheet header is too short".into());
        }
        // Without all four extents a matrix maps to 1..=n and cannot say anything else.
        let has_all = EXTENTS.iter().all(|e| notes.iter().any(|n| n.name == *e));
        if !has_all && !book.sheets.iter().all(plain_mapping) {
            return Err("it has no place for the XY mapping".into());
        }
        let names_itself = |b: &[u8]| {
            let own = cp.encode(&m.name).unwrap_or_default();
            holds(b, &own)
        };
        if notes
            .iter()
            .any(|n| n.records.iter().any(|r| names_itself(r)))
        {
            return Err("it names itself inside its records".into());
        }
        if let Backend::Opju(o, _) = &self.backend {
            let n = &o.tree().windows[w];
            if names_itself(&n.storage.payload) || names_itself(&n.extra.payload) {
                return Err("it names itself inside its records".into());
            }
        }
        // The copied sheet's name may stand only where it can be changed.
        for s in &book.sheets {
            if s.name == sheet {
                continue;
            }
            for n in notes
                .iter()
                .filter(|n| !LEFT_OUT.contains(&n.name.as_str()))
            {
                let stuck = |r: &&[u8]| {
                    holds(r, sheet.as_bytes())
                        && match n.name.as_str() {
                            "_LGS2" => rename_lgs(r, &sheet, &s.name).is_none(),
                            _ => patch_name(r, &sheet, &s.name).is_none(),
                        }
                };
                if n.records.iter().any(stuck) {
                    return Err(format!(
                        "a record of its sheet {sheet:?} repeats the sheet name where {:?} cannot be put",
                        s.name
                    ));
                }
            }
        }
        Ok(ds)
    }

    fn matrix_from(
        mut self,
        w: usize,
        book: &MatrixBook,
        folder: &[String],
    ) -> Result<(Vec<u8>, WindowId)> {
        let ds = self.matrix_template(w, book).map_err(no)?;
        let (from, _) = self.matrix_source(w).map_err(no)?;
        let opju = self.is_opju();
        let mut h = match &self.backend {
            Backend::Opju(o, _) => o.tree().windows[w].header.payload.clone(),
            Backend::Opj(rf) => rf.windows[w].header.payload.clone(),
        };
        self.name_window(&mut h, &book.name)?;
        let label = self.window_label(&mut h, &book.label)?;
        let idx = self.window_count();
        let mut layers = Vec::new();
        for (k, s) in book.sheets.iter().enumerate() {
            let n = u32::try_from(s.values.len()).map_err(|_| no("the matrix is too large"))?;
            let mut lh = self.matrix_header(w).to_vec();
            let old_cols = u16_at(&lh, COLS);
            let small = |v: usize| {
                u16::try_from(v).map_err(|_| no("a matrix may have at most 65535 rows and columns"))
            };
            if u16_at(&lh, COLS_AGAIN) == old_cols {
                put_u16(&mut lh, COLS_AGAIN, small(s.columns)?)?;
            }
            put_u16(&mut lh, COLS, small(s.columns)?)?;
            put_u16(&mut lh, ROWS_AT, small(s.rows)?)?;
            // Older layer headers end before the id.
            if lh.len() >= ID_AT + 4 {
                let oid = self.next_object_id();
                put_u32(&mut lh, ID_AT, oid)?;
            }
            if !opju {
                let enc = CodePage::default()
                    .encode(&s.name)
                    .ok_or_else(|| no("the sheet name has characters Windows-1252 lacks"))?;
                let f = &mut lh[NAME_AT..NAME_AT + 32];
                f.fill(0);
                f[..enc.len()].copy_from_slice(&enc);
            }

            let mut header = self.dataset_header(ds).to_vec();
            let name = if k == 0 {
                book.name.clone()
            } else {
                format!("{}@{}", book.name, k + 1)
            };
            if name.len() >= DS_NAME_LEN {
                return Err(no(format!("dataset name {name:?} is longer than 24 bytes")));
            }
            if self
                .graph
                .ds_names
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&name))
            {
                return Err(no(format!("the file holds data named {name:?} already")));
            }
            let f = &mut header[DS_NAME_OFF..DS_NAME_OFF + DS_NAME_LEN];
            f.fill(0);
            f[..name.len()].copy_from_slice(name.as_bytes());
            put_u32(&mut header, COUNT, n)?;
            put_u32(&mut header, FIRST, 0)?;
            put_u32(&mut header, LAST, n)?;
            let (mut lo, mut hi) = (None::<usize>, None::<usize>);
            for (i, &v) in s.values.iter().enumerate() {
                if v.to_bits() == MISSING.to_bits() || v.is_nan() {
                    continue;
                }
                if lo.is_none_or(|j| v < s.values[j]) {
                    lo = Some(i);
                }
                if hi.is_none_or(|j| v > s.values[j]) {
                    hi = Some(i);
                }
            }
            put_u32(&mut header, AT_MIN, lo.unwrap_or(0) as u32)?;
            put_u32(&mut header, AT_MAX, hi.unwrap_or(0) as u32)?;
            let number = u16::try_from(self.n_datasets + k + 1)
                .map_err(|_| no("more than 65535 datasets"))?;
            self.matrices_data.push(NewData {
                header,
                values: s.values.clone(),
            });
            layers.push((lh, number, n));
        }
        let whole = if opju {
            Whole::Opju(self.matrix_group(w, &h, &label, &from, book, &layers)?)
        } else {
            Whole::Opj(Box::new(self.matrix_records(w, &h, &from, book, &layers)?))
        };
        let pos = self.insert_position(folder)?;
        self.news.wins.push(NewWin {
            idx,
            tpl: w,
            header: h,
            label,
            folder: folder.to_vec(),
            whole: Some(whole),
        });
        self.shift_notes(1);
        self.shift_loose(1);
        let id = WindowId(idx as u32 + 1);
        let mut model = book.clone();
        model.id = id;
        let f = self.folder_mut(folder)?;
        f.windows
            .insert(pos.min(f.windows.len()), Window::Matrix(model));
        self.edited_books.insert(id);
        let out = self.build()?;
        self.verify(&out)
            .map_err(|e| no(format!("verification failed: {e}")))?;
        Ok((out, id))
    }

    /// The curve record header of a copied sheet for dataset `number` of `n` values.
    fn matrix_curve(&self, mut header: Vec<u8>, number: u16, n: u32) -> Result<Vec<u8>> {
        put_u16(&mut header, CURVE_DATASET, number)?;
        put_u32(&mut header, CURVE_COUNT, n)?;
        Ok(header)
    }

    fn matrix_records(
        &self,
        w: usize,
        header: &[u8],
        from: &str,
        book: &MatrixBook,
        layers: &[(Vec<u8>, u16, u32)],
    ) -> Result<WindowRec> {
        let Backend::Opj(rf) = &self.backend else {
            return Err(no("not an .opj file"));
        };
        let t = &rf.windows[w].layers[0];
        let mut out = Vec::new();
        for (s, (lh, number, n)) in book.sheets.iter().zip(layers) {
            let mut annotations: Vec<AnnotationRec> = Vec::new();
            for a in &t.annotations {
                let name = note_name(&a.header.payload);
                if LEFT_OUT.contains(&name.as_str()) {
                    continue;
                }
                let mut a = a.clone();
                if EXTENTS.contains(&name.as_str()) {
                    a.block1.payload = extent_text(extent(s, &name), a.block1.payload.len());
                } else if s.name != from
                    && name == "_LGS2"
                    && let Block2::Data(b2) = &mut a.block2
                    && let Some(new) = rename_lgs(&b2.payload, from, &s.name)
                {
                    put_u16(&mut a.block1.payload, 5, new.len() as u16)?;
                    b2.payload = new;
                } else if s.name != from && name != "_LGS2" {
                    if name == "__LayerGridStyle"
                        && let Block2::Data(b2) = &mut a.block2
                        && let Some((b1, new)) =
                            rename_grid(&a.block1.payload, &b2.payload, from, &s.name)
                    {
                        a.block1.payload = b1;
                        b2.payload = new;
                    }
                    let fix = |r: &mut Record| {
                        if let Some(new) = patch_name(&r.payload, from, &s.name) {
                            r.payload = new;
                        }
                    };
                    fix(&mut a.block1);
                    fix(&mut a.block3);
                    if let Block2::Data(b2) = &mut a.block2 {
                        fix(b2);
                    }
                }
                annotations.push(a);
            }
            let curve = self.matrix_curve(t.curves[0].header.payload.clone(), *number, *n)?;
            out.push(LayerRec {
                header: Record::new(lh.clone()),
                annotations,
                curves: vec![CurveRec {
                    header: Record::new(curve),
                    data: Record::new(Vec::new()),
                }],
                axis_breaks: t.axis_breaks.clone(),
                axis_params: t.axis_params.clone(),
            });
        }
        Ok(WindowRec {
            header: Record::new(header.to_vec()),
            layers: out,
        })
    }

    fn matrix_group(
        &self,
        w: usize,
        header: &[u8],
        label: &[u8],
        from: &str,
        book: &MatrixBook,
        layers: &[(Vec<u8>, u16, u32)],
    ) -> Result<Group> {
        let Backend::Opju(o, _) = &self.backend else {
            return Err(no("not an .opju file"));
        };
        let tw = &o.tree().windows[w];
        let tl = &tw.layers[0];
        let as_read = |g: &mut Group, kind: &'static str, r: &Rec| {
            g.bytes.extend_from_slice(&self.bytes[r.offset..r.end]);
            g.recs.push((kind, r.payload.clone()));
        };
        let mut g = Group::default();
        g.bytes.extend(encode::token_record(header));
        g.bytes.extend(name_bytes(label));
        g.recs.push(("window record", header.to_vec()));
        as_read(&mut g, "window record", &tw.storage);
        as_read(&mut g, "window record", &tw.extra);
        g.recs.push(("window label", label.to_vec()));
        for (s, (lh, number, n)) in book.sheets.iter().zip(layers) {
            g.bytes.extend(encode::token_record(lh));
            g.bytes.extend(name_bytes(s.name.as_bytes()));
            g.recs.push(("layer record", lh.clone()));
            as_read(&mut g, "layer record", &tl.storage);
            // A sheet's own settings are not copied (`new-windows.md`).
            if tl.extra.payload.first() == Some(&1) && tl.extra.payload != PLAIN_EXTRA {
                g.bytes.extend(name_bytes(&PLAIN_EXTRA));
                g.recs.push(("layer record", PLAIN_EXTRA.to_vec()));
            } else {
                as_read(&mut g, "layer record", &tl.extra);
            }
            g.recs.push(("sheet name", s.name.as_bytes().to_vec()));
            for a in &tl.annotations {
                let name = note_name(&a.header.payload);
                if LEFT_OUT.contains(&name.as_str()) {
                    continue;
                }
                let renamed = (name == "_LGS2" && s.name != from)
                    .then(|| rename_lgs(&a.block2.payload, from, &s.name))
                    .flatten();
                let mut recs: Vec<&Rec> =
                    vec![&a.header, &a.storage, &a.block1, &a.block2, &a.block3];
                recs.extend(a.extras.iter());
                for (k, r) in recs.into_iter().enumerate() {
                    if k == 2 && EXTENTS.contains(&name.as_str()) {
                        let text = extent_text(extent(s, &name), r.payload.len());
                        g.bytes.extend(encode::token_record(&text));
                        g.recs.push(("annotation record", text));
                    } else if k == 2
                        && let Some(new) = &renamed
                    {
                        let mut b1 = r.payload.clone();
                        put_u16(&mut b1, 5, new.len() as u16)?;
                        g.bytes.extend(encode::token_record(&b1));
                        g.recs.push(("annotation record", b1));
                    } else if k == 3
                        && let Some(new) = &renamed
                    {
                        g.bytes.extend(lz4_record(new));
                        g.recs.push(("annotation record", new.clone()));
                    } else if s.name != from
                        && name != "_LGS2"
                        && let Some(new) = patch_name(&r.payload, from, &s.name)
                    {
                        g.bytes.extend(lz4_record(&new));
                        g.recs.push(("annotation record", new));
                    } else {
                        as_read(&mut g, "annotation record", r);
                    }
                }
            }
            g.bytes.extend_from_slice(&LIST_END);
            let curve = self.matrix_curve(tl.curves[0].header.payload.clone(), *number, *n)?;
            let it = [
                ("column header", Item::Token(curve)),
                ("column storage", Item::Raw(Vec::new())),
                ("column label", Item::Label(Vec::new())),
                ("column extra", Item::Raw(Vec::new())),
            ];
            for (kind, item) in it {
                item.write(&mut g.bytes);
                g.recs.push((kind, item.payload().into_owned()));
            }
            g.bytes.extend_from_slice(&LIST_END);
            for _ in 0..4 {
                g.bytes.extend_from_slice(&LIST_END);
            }
            as_read(&mut g, "layer tail", &tl.tail);
        }
        g.bytes.extend_from_slice(&LIST_END);
        g.bytes.extend(encode::raw_record(&[]));
        g.recs.push(("window tail", Vec::new()));
        Ok(g)
    }
}

impl ProjectEdit {
    /// The windows of the file a matrix holding `book` may be copied from, or why there is
    /// none, without writing anything.
    fn matrix_windows(&self, book: &MatrixBook, folder: &[String]) -> Result<Vec<usize>> {
        self.check_text_allowed("a new matrix")?;
        self.check_new_window()?;
        // A `_` would make the data a worksheet column's.
        if !valid_book_name(&book.name) || book.name.contains('_') {
            return Err(no(format!(
                "matrix name {:?}: a letter, then letters or digits, at most 18",
                book.name
            )));
        }
        if self.name_taken(&book.name) {
            return Err(no(format!("a window named {:?} exists already", book.name)));
        }
        if let Some(why) = valid_label(&book.label) {
            return Err(no(why));
        }
        if book.sheets.is_empty() || book.sheets.len() > 255 {
            return Err(no("a matrix needs 1 to 255 sheets"));
        }
        for (k, s) in book.sheets.iter().enumerate() {
            if s.rows == 0
                || s.columns == 0
                || s.rows.checked_mul(s.columns) != Some(s.values.len())
            {
                return Err(no("a sheet's values do not fill its rows and columns"));
            }
            if s.rows > usize::from(u16::MAX) || s.columns > usize::from(u16::MAX) {
                return Err(no("a matrix may have at most 65535 rows and columns"));
            }
            if ![s.x.0, s.x.1, s.y.0, s.y.1].iter().all(|v| v.is_finite()) {
                return Err(no("the XY mapping is not a number"));
            }
            if s.name.is_empty()
                || s.name.len() > 31
                || s.name.chars().any(|c| c.is_control() || c == '@')
                || book.sheets[..k].iter().any(|p| p.name == s.name)
            {
                return Err(no(format!("sheet name {:?} cannot be stored", s.name)));
            }
        }
        self.check_folder(folder)?;
        let mut why = None;
        let mut fit = Vec::new();
        for w in 0..self.window_count() {
            if !matches!(
                self.before.project.root.window(WindowId(w as u32 + 1)),
                Some(Window::Matrix(_))
            ) {
                continue;
            }
            match self.matrix_template(w, book) {
                Ok(_) => fit.push(w),
                Err(e) => why = why.or(Some(e)),
            }
        }
        if fit.is_empty() {
            return Err(no(match why {
                Some(w) => format!("no matrix of the file can be copied: {w}"),
                None => "the file holds no matrix to copy".into(),
            }));
        }
        Ok(fit)
    }

    /// Why [`ProjectEdit::add_matrix`] would refuse `book`, as far as that can be told without
    /// writing the file.
    pub fn matrix_refusal(&self, book: &MatrixBook, folder: &[String]) -> Option<String> {
        self.matrix_windows(book, folder)
            .err()
            .map(|e| e.to_string())
    }
}

/// `bytes` with `book` added as a new matrix window in `folder`, and its window id.
pub(super) fn apply(
    bytes: &[u8],
    book: &MatrixBook,
    folder: &[String],
) -> Result<(Vec<u8>, WindowId)> {
    let fit = ProjectEdit::open(bytes.to_vec())?.matrix_windows(book, folder)?;
    let mut failed = None;
    for w in fit.into_iter().take(TRIES) {
        match ProjectEdit::open(bytes.to_vec())?.matrix_from(w, book, folder) {
            Ok(r) => return Ok(r),
            Err(e) => failed = failed.or(Some(e)),
        }
    }
    Err(failed.unwrap_or_else(|| no("the file holds no matrix to copy")))
}
