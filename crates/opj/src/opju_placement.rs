//! Where each window of an `.opj` or `.opju` project sat in Origin's MDI area, from the window and note
//! headers, and which folder holds it.
//!
//! The header fields are the `.opj` ones (liborigin, `getWindowProperties`): the frame
//! rectangle as four `i16` at 0x1B (left, top, right, bottom), the state in the low bits of
//! 0x32 (`01` minimized, else `02` maximized), the title mode and the hidden flag at 0x69
//! (`01` label, `02` name, neither both; `08` hidden), the creation and last-modification
//! times as `f64` Julian days at 0x73 and 0x7B. See `docs/format/opju.md` for the proof.
//!
//! The file lists its windows from the back of Origin's stack to the front: the last one is
//! the active window. Which folder Project Explorer showed is a flag in the folder's header
//! ([`current_folder`]).

use crate::codepage::CodePage;
use crate::opju_tree::{FolderNode, Tree};
use crate::records::{FolderRec, RecordFile};
use exodus_model::WindowId;

/// The window rectangle in pixels of Origin's MDI client area, as stored: for a minimized or
/// maximized window this is the rectangle it returns to (Windows keeps the restore
/// rectangle), not the icon or the full area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowState {
    #[default]
    Normal,
    Minimized,
    Maximized,
}

/// What the window's title bar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitleMode {
    Name,
    Label,
    #[default]
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedKind {
    /// A workbook, matrix, graph or layout page (the window list of the file).
    Window,
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowPlacement {
    /// The window's id, as the reader gives it to the model's window ([`WindowId`]): two
    /// windows of one name are told apart by it.
    pub id: WindowId,
    /// The short name, as in the model (`Book1`, `Graph2`), or the note's name.
    pub name: String,
    pub kind: PlacedKind,
    /// Folder names from the root (the root itself included); empty when the project tree
    /// does not list the window.
    pub folder: Vec<String>,
    pub rect: PixelRect,
    pub state: WindowState,
    pub hidden: bool,
    pub title: TitleMode,
    /// Julian days (`2451544.5` is 2000-01-01 00:00 UTC); `None` when the header is too short.
    pub created: Option<f64>,
    pub modified: Option<f64>,
}

fn i16_at(h: &[u8], at: usize) -> Option<i32> {
    Some(i16::from_le_bytes(h.get(at..at + 2)?.try_into().ok()?).into())
}

fn i32_at(h: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(h.get(at..at + 4)?.try_into().ok()?))
}

fn f64_at(h: &[u8], at: usize) -> Option<f64> {
    let v = f64::from_le_bytes(h.get(at..at + 8)?.try_into().ok()?);
    // A plausible Julian day (years 1900 to 2200), else the field is not one.
    (2_415_020.0..2_524_594.0).contains(&v).then_some(v)
}

/// A note header has its own layout: the rectangle as four `i32` at 0, the dates at 0x20 and
/// 0x28; its state, hidden flag and title mode are not located (left at their defaults).
fn place_note(header: &[u8], name: String, folder: Vec<String>) -> WindowPlacement {
    WindowPlacement {
        id: WindowId::NONE,
        name,
        kind: PlacedKind::Note,
        folder,
        rect: PixelRect {
            left: i32_at(header, 0).unwrap_or(0),
            top: i32_at(header, 4).unwrap_or(0),
            right: i32_at(header, 8).unwrap_or(0),
            bottom: i32_at(header, 12).unwrap_or(0),
        },
        state: WindowState::Normal,
        hidden: false,
        title: TitleMode::Both,
        created: f64_at(header, 0x20),
        modified: f64_at(header, 0x28),
    }
}

fn place(header: &[u8], name: String, kind: PlacedKind, folder: Vec<String>) -> WindowPlacement {
    let rect = PixelRect {
        left: i16_at(header, 0x1B).unwrap_or(0),
        top: i16_at(header, 0x1D).unwrap_or(0),
        right: i16_at(header, 0x1F).unwrap_or(0),
        bottom: i16_at(header, 0x21).unwrap_or(0),
    };
    let s = header.get(0x32).copied().unwrap_or(0);
    let state = if s & 0x01 != 0 {
        WindowState::Minimized
    } else if s & 0x02 != 0 {
        WindowState::Maximized
    } else {
        WindowState::Normal
    };
    let t = header.get(0x69).copied().unwrap_or(0);
    let title = if t & 0x01 != 0 {
        TitleMode::Label
    } else if t & 0x02 != 0 {
        TitleMode::Name
    } else {
        TitleMode::Both
    };
    WindowPlacement {
        id: WindowId::NONE,
        name,
        kind,
        folder,
        rect,
        state,
        hidden: t & 0x08 != 0,
        title,
        created: f64_at(header, 0x73),
        modified: f64_at(header, 0x7B),
    }
}

/// One folder of either tree: its name, its leaves (`u32 kind`, `u32 index`), its folders.
trait TreeFolder {
    fn header(&self) -> &[u8];
    fn name(&self) -> String;
    fn leaves(&self) -> Vec<&[u8]>;
    fn subfolders(&self) -> Vec<&Self>;
}

impl TreeFolder for FolderNode {
    fn header(&self) -> &[u8] {
        &self.header.payload
    }
    fn name(&self) -> String {
        CodePage::Utf8.decode_cstr(&self.name)
    }
    fn leaves(&self) -> Vec<&[u8]> {
        self.leaves.iter().map(|l| l.payload.as_slice()).collect()
    }
    fn subfolders(&self) -> Vec<&Self> {
        self.folders.iter().collect()
    }
}

impl TreeFolder for FolderRec {
    fn header(&self) -> &[u8] {
        &self.header.payload
    }
    fn name(&self) -> String {
        CodePage::Windows1252.decode_cstr(&self.name.payload)
    }
    fn leaves(&self) -> Vec<&[u8]> {
        self.files
            .iter()
            .map(|l| l.data.payload.as_slice())
            .collect()
    }
    fn subfolders(&self) -> Vec<&Self> {
        self.folders.iter().collect()
    }
}

/// Window and note index to folder path, from the project tree.
fn folders<F: TreeFolder>(
    f: &F,
    path: &mut Vec<String>,
    windows: &mut [Vec<String>],
    notes: &mut [Vec<String>],
) {
    path.push(f.name());
    for p in f.leaves() {
        let (Some(kind), Some(id)) = (
            p.get(0..4)
                .map(|b| u32::from_le_bytes(b.try_into().expect("4"))),
            p.get(4..8)
                .map(|b| u32::from_le_bytes(b.try_into().expect("4"))),
        ) else {
            continue;
        };
        let list = if kind == 0x10_0000 {
            &mut *notes
        } else {
            &mut *windows
        };
        if let Some(slot) = list.get_mut(id as usize) {
            slot.clone_from(path);
        }
    }
    for sub in f.subfolders() {
        folders(sub, path, windows, notes);
    }
    path.pop();
}

fn assemble<F: TreeFolder>(
    root: Option<&F>,
    windows: Vec<&[u8]>,
    notes: Vec<(&[u8], String)>,
    cp: CodePage,
) -> Vec<WindowPlacement> {
    let mut wf = vec![Vec::new(); windows.len()];
    let mut nf = vec![Vec::new(); notes.len()];
    if let Some(root) = root {
        folders(root, &mut Vec::new(), &mut wf, &mut nf);
    }
    let mut out: Vec<WindowPlacement> = windows
        .into_iter()
        .zip(wf)
        .map(|(h, f)| {
            let name = cp.decode_cstr(h.get(2..27).unwrap_or_default());
            place(h, name, PlacedKind::Window, f)
        })
        .collect();
    out.extend(
        notes
            .into_iter()
            .zip(nf)
            .map(|((h, name), f)| place_note(h, name, f)),
    );
    // The reader numbers the windows from 1 in this order, windows first, then notes.
    for (i, p) in out.iter_mut().enumerate() {
        p.id = WindowId(u32::try_from(i + 1).unwrap_or(u32::MAX));
    }
    out
}

/// The folder Project Explorer showed when the file was saved: byte 2 of a folder's header is
/// 1 in exactly one folder. Its place in the tree as the index of each subfolder from the root
/// (empty is the root itself), the order the model keeps.
fn current<F: TreeFolder>(f: &F, path: &mut Vec<usize>) -> bool {
    if f.header().get(2) == Some(&1) {
        return true;
    }
    for (i, sub) in f.subfolders().into_iter().enumerate() {
        path.push(i);
        if current(sub, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn find_current<F: TreeFolder>(root: Option<&F>) -> Option<Vec<usize>> {
    let mut path = Vec::new();
    current(root?, &mut path).then_some(path)
}

/// The folder an `.opju` was left in, see [`current`].
pub fn current_folder(t: &Tree) -> Option<Vec<usize>> {
    find_current(t.root.as_ref())
}

/// The folder an `.opj` was left in, see [`current`].
pub fn current_folder_opj(rf: &RecordFile) -> Option<Vec<usize>> {
    find_current(rf.tree.as_ref().map(|t| &t.root))
}

/// Every window and note of an `.opju` walk, in file order (windows first).
pub fn placements(t: &Tree) -> Vec<WindowPlacement> {
    assemble(
        t.root.as_ref(),
        t.windows
            .iter()
            .map(|w| w.header.payload.as_slice())
            .collect(),
        t.notes
            .iter()
            .map(|n| {
                (
                    n.header.payload.as_slice(),
                    CodePage::Utf8.decode_cstr(&n.label),
                )
            })
            .collect(),
        CodePage::Utf8,
    )
}

/// The same for an `.opj` record tree: its window and note headers have the same fields.
pub fn placements_opj(rf: &RecordFile) -> Vec<WindowPlacement> {
    let cp = CodePage::Windows1252;
    assemble(
        rf.tree.as_ref().map(|t| &t.root),
        rf.windows
            .iter()
            .map(|w| w.header.payload.as_slice())
            .collect(),
        rf.notes
            .iter()
            .flatten()
            .map(|n| {
                (
                    n.header.payload.as_slice(),
                    cp.decode_cstr(&n.label.payload),
                )
            })
            .collect(),
        cp,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_of_a_header() {
        let mut h = vec![0u8; 0x83];
        h[2..7].copy_from_slice(b"Book1");
        h[0x1B..0x23].copy_from_slice(&[7, 0, 0xFE, 0xFF, 0x67, 3, 0xE4, 2]);
        h[0x32] = 0x52;
        h[0x69] = 0x0D;
        h[0x73..0x7B].copy_from_slice(&2_460_000.5f64.to_le_bytes());
        let p = place(&h, "Book1".into(), PlacedKind::Window, vec![]);
        assert_eq!(
            p.rect,
            PixelRect {
                left: 7,
                top: -2,
                right: 871,
                bottom: 740
            }
        );
        assert_eq!(p.state, WindowState::Maximized);
        assert!(p.hidden);
        assert_eq!(p.title, TitleMode::Label);
        assert_eq!(p.created, Some(2_460_000.5));
        assert_eq!(p.modified, None);
    }

    #[test]
    fn a_note_header_has_its_own_layout() {
        let mut h = vec![0u8; 88];
        for (i, v) in [168i32, 168, 408, 368].iter().enumerate() {
            h[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        h[0x20..0x28].copy_from_slice(&2_460_000.25f64.to_le_bytes());
        h[0x28..0x30].copy_from_slice(&2_460_001.0f64.to_le_bytes());
        let p = place_note(&h, "a.cif".into(), vec!["Folder1".into()]);
        assert_eq!((p.rect.left, p.rect.bottom), (168, 368));
        assert_eq!(
            (p.created, p.modified),
            (Some(2_460_000.25), Some(2_460_001.0))
        );
    }

    #[test]
    fn the_current_folder_is_found_by_its_flag_wherever_it_is() {
        struct F(Vec<F>, Vec<u8>);
        impl TreeFolder for F {
            fn header(&self) -> &[u8] {
                &self.1
            }
            fn name(&self) -> String {
                String::new()
            }
            fn leaves(&self) -> Vec<&[u8]> {
                Vec::new()
            }
            fn subfolders(&self) -> Vec<&Self> {
                self.0.iter().collect()
            }
        }
        let f = |flag: u8, subs| F(subs, vec![0x04, 0, flag, 0]);
        assert_eq!(find_current(Some(&f(1, vec![]))), Some(vec![]));
        let deep = f(
            0,
            vec![f(0, vec![]), f(0, vec![f(0, vec![]), f(1, vec![])])],
        );
        assert_eq!(find_current(Some(&deep)), Some(vec![1, 1]));
        assert_eq!(find_current(Some(&f(0, vec![f(0, vec![])]))), None);
        assert_eq!(find_current(Some(&F(vec![], vec![4]))), None);
        assert_eq!(find_current(None::<&F>), None);
    }

    #[test]
    fn a_short_header_gives_defaults() {
        let p = place(&[0u8; 10], String::new(), PlacedKind::Window, vec![]);
        assert_eq!(p.rect, PixelRect::default());
        assert_eq!(p.state, WindowState::Normal);
        assert!(!p.hidden);
    }
}
