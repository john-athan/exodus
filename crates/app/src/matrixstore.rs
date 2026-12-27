//! Matrices made in Exodus that the Origin file cannot take (it has no matrix to copy), kept
//! beside the project in `<project file>.exodus-matrices`. Values are stored as their 8 bytes,
//! so they come back bit for bit. The format is described in `docs/companion-graphs.md`.

use exodus_model::{Folder, MatrixBook, MatrixSheet, Window, WindowId};
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"exodus-matrices 1\n";
/// Ceilings of a file this reader takes.
const MAX_BYTES: u64 = 1 << 30;
const MAX_MATRICES: usize = 10_000;
const MAX_SHEETS: usize = 1_000;
const MAX_STRING: usize = 1 << 20;
const MAX_DEPTH: usize = 256;

/// A matrix window and the folder it belongs to (names from the root).
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    pub folder: Vec<String>,
    pub book: MatrixBook,
}

pub fn path_for(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".exodus-matrices");
    file.with_file_name(name)
}

fn put_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u64).to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_len(out, s.len());
    out.extend_from_slice(s.as_bytes());
}

pub fn encode(matrices: &[Stored]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    put_len(&mut out, matrices.len());
    for m in matrices {
        let MatrixBook {
            id: _,
            name,
            label,
            sheets,
        } = &m.book;
        put_len(&mut out, m.folder.len());
        m.folder.iter().for_each(|f| put_str(&mut out, f));
        put_str(&mut out, name);
        put_str(&mut out, label);
        put_len(&mut out, sheets.len());
        for MatrixSheet {
            name,
            rows,
            columns,
            values,
            x,
            y,
        } in sheets
        {
            put_str(&mut out, name);
            put_len(&mut out, *rows);
            put_len(&mut out, *columns);
            for v in [x.0, x.1, y.0, y.1].iter().chain(values) {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (a, b) = self.0.split_at_checked(n).ok_or("it is cut short")?;
        self.0 = b;
        Ok(a)
    }

    fn len(&mut self, max: usize) -> Result<usize, String> {
        let n = u64::from_le_bytes(self.bytes(8)?.try_into().expect("8 bytes"));
        usize::try_from(n)
            .ok()
            .filter(|&n| n <= max)
            .ok_or_else(|| "a size in it is out of range".to_string())
    }

    fn str(&mut self) -> Result<String, String> {
        let n = self.len(MAX_STRING)?;
        String::from_utf8(self.bytes(n)?.to_vec()).map_err(|_| "a name is not UTF-8".into())
    }

    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(
            self.bytes(8)?.try_into().expect("8 bytes"),
        ))
    }
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Stored>, String> {
    let Some(rest) = bytes.strip_prefix(MAGIC) else {
        return Err("it is not a matrices file of this version".into());
    };
    let mut r = Reader(rest);
    let mut out = Vec::new();
    for _ in 0..r.len(MAX_MATRICES)? {
        let folder = (0..r.len(MAX_DEPTH)?)
            .map(|_| r.str())
            .collect::<Result<Vec<_>, _>>()?;
        let (name, label) = (r.str()?, r.str()?);
        let mut sheets = Vec::new();
        for _ in 0..r.len(MAX_SHEETS)? {
            let name = r.str()?;
            let rows = r.len(u32::MAX as usize)?;
            let columns = r.len(u32::MAX as usize)?;
            let x = (r.f64()?, r.f64()?);
            let y = (r.f64()?, r.f64()?);
            // The values must be in the file before room is made for them.
            let size = rows
                .checked_mul(columns)
                .and_then(|n| n.checked_mul(8))
                .ok_or("a matrix is too large")?;
            let values = r
                .bytes(size)?
                .as_chunks::<8>()
                .0
                .iter()
                .map(|c| f64::from_le_bytes(*c))
                .collect();
            sheets.push(MatrixSheet {
                name,
                rows,
                columns,
                values,
                x,
                y,
            });
        }
        out.push(Stored {
            folder,
            book: MatrixBook {
                id: WindowId::NONE,
                name,
                label,
                sheets,
            },
        });
    }
    if !r.0.is_empty() {
        return Err("it has bytes after its end".into());
    }
    Ok(out)
}

/// The matrices kept beside `file`; none when there is no such file.
pub fn read(file: &Path) -> Result<Vec<Stored>, String> {
    let path = path_for(file);
    let size = match std::fs::metadata(&path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    if size > MAX_BYTES {
        return Err("it is larger than 1 GB".into());
    }
    decode(&std::fs::read(&path).map_err(|e| e.to_string())?)
}

/// Writes the matrices beside `file`, or removes the companion when there are none. What is
/// written is read back before it replaces anything.
pub fn write(file: &Path, matrices: &[Stored]) -> std::io::Result<()> {
    let path = path_for(file);
    if matrices.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let bytes = encode(matrices);
    let bad = |e: String| std::io::Error::new(std::io::ErrorKind::InvalidData, e);
    if bytes.len() as u64 > MAX_BYTES {
        return Err(bad("the matrices are larger than 1 GB together".into()));
    }
    decode(&bytes).map_err(bad)?;
    crate::save::write_atomic(&path, &bytes)
}

impl crate::view::Viewer {
    /// The matrices made here that the project holds now, with their folders.
    pub(crate) fn made_matrices(&self) -> Vec<Stored> {
        fn walk(f: &Folder, path: &mut Vec<String>, made: &[String], out: &mut Vec<Stored>) {
            for w in &f.windows {
                if let Window::Matrix(m) = w
                    && made.contains(&m.name)
                {
                    out.push(Stored {
                        folder: path.clone(),
                        book: m.clone(),
                    });
                }
            }
            for s in &f.folders {
                path.push(s.name.clone());
                walk(s, path, made, out);
                path.pop();
            }
        }
        let mut out = Vec::new();
        walk(
            &self.project.root,
            &mut Vec::new(),
            &self.images.made,
            &mut out,
        );
        out
    }

    /// Reads the matrices kept beside `file` into their folders, as the project is opened.
    pub(crate) fn load_matrices(&mut self, file: &Path) {
        self.images.in_file.clear();
        let stored = match read(file) {
            Ok(s) => s,
            Err(why) => {
                let msg = format!(
                    "Matrices made in Exodus not loaded: {}: {why}; the file is left as it is",
                    path_for(file).display()
                );
                self.reader_warnings.push(msg.clone());
                self.status_note = Some(msg.clone());
                self.images.frozen = Some(msg);
                return;
            }
        };
        if stored.is_empty() {
            return;
        }
        for Stored { folder, mut book } in stored {
            let taken = |v: &Self, n: &str| {
                v.project
                    .root
                    .all_windows()
                    .iter()
                    .any(|w| w.name().eq_ignore_ascii_case(n))
            };
            if taken(self, &book.name) {
                let new = (1..)
                    .map(|n| format!("MBook{n}"))
                    .find(|n| !taken(self, n))
                    .expect("an unused name exists");
                self.reader_warnings.push(format!(
                    "{} made in Exodus is now {new}: the Origin file has a window of that name",
                    book.name
                ));
                book.name = new;
            }
            book.id = self.project.next_window_id();
            let path = self.folder_by_names(&folder).unwrap_or_default();
            let mut f = &mut self.project.root;
            for &i in &path {
                f = &mut f.folders[i];
            }
            self.images.made.push(book.name.clone());
            f.windows.push(Window::Matrix(book));
        }
        self.rows = crate::rows::flatten(&self.project);
        self.file_ranges = crate::bandzoom::file_ranges(&self.project, &self.rows);
        self.graphs.clear();
        self.folder = self.opening_folder();
        self.ws = self.arrange_folder(&self.folder);
    }

    /// Writes the matrices companion beside `target`, after a save of the project. Returns
    /// whether the companion changed.
    pub(crate) fn persist_matrices(&mut self, target: &Path) -> bool {
        if let Some(why) = self.images.frozen.clone() {
            // The one that could not be read is never written over.
            if !self.images.made.is_empty() {
                self.status_note = Some(why);
                self.images.failed = true;
            }
            return false;
        }
        // What the file holds by now is not kept beside it as well.
        let mut now = self.made_matrices();
        now.retain(|m| !self.images.in_file.contains(&m.book.name));
        let before = read(target).ok().unwrap_or_default();
        let changed = encode(&before) != encode(&now);
        match write(target, &now) {
            Ok(()) => {
                self.images.failed = false;
                changed
            }
            Err(e) => {
                self.status_note = Some(format!(
                    "Matrices not saved: {}: {e}",
                    path_for(target).display()
                ));
                self.images.failed = true;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every bit comes back: a NaN with a payload, the missing value, -0.
    #[test]
    fn matrices_come_back_bit_for_bit() {
        let values = vec![
            f64::from_bits(0x7ff8_0000_0000_1234),
            exodus_model::MISSING,
            -0.0,
            1.5,
            f64::INFINITY,
            2.0,
        ];
        let m = Stored {
            folder: vec!["A".into()],
            book: MatrixBook {
                id: WindowId::NONE,
                name: "MBook1".into(),
                label: "Gaussian, sigma 2 px".into(),
                sheets: vec![MatrixSheet {
                    name: "MSheet1".into(),
                    rows: 2,
                    columns: 3,
                    values: values.clone(),
                    x: (0.0, 2.0),
                    y: (5.0, -5.0),
                }],
            },
        };
        let bytes = encode(std::slice::from_ref(&m));
        let back = decode(&bytes).unwrap();
        let bits = |v: &[f64]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&back[0].book.sheets[0].values), bits(&values));
        assert_eq!(back[0].folder, m.folder);
        assert_eq!(back[0].book.sheets[0].y, (5.0, -5.0));
        // Cut anywhere, or with a size that asks for more than is there: refused.
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_err(), "cut at {n}");
        }
    }
}
