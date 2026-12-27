//! Pictures that come into the project as matrices: PNG, JPEG and TIFF files (File > Import,
//! or dropped on the window), and the picture an image matrix of an Origin file keeps in place
//! of values. The values are the stored samples; a colour picture gives three sheets, red,
//! green and blue, without any mixing.

use crate::paint::Painter;
use crate::processview::{Flow, rect};
use crate::view::Viewer;
use exodus_image::Image;
use exodus_model::{Window, WindowId};
use exodus_opj::MatrixPicture;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The largest picture file read.
const MAX_FILE: u64 = 512 << 20;

/// The file name extensions imported as matrices.
pub const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "tif", "tiff"];

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The picture of one image matrix, as shown.
#[derive(Clone)]
pub struct Shown {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub full: (usize, usize),
}

#[derive(Default)]
pub struct StoredPictures {
    /// The pictures of the file, read when first asked for.
    found: Option<Vec<MatrixPicture>>,
    shown: Vec<((WindowId, usize), Shown)>,
}

/// The sheets of a picture's channels.
fn sheets(width: usize, height: usize, channels: Vec<Vec<f64>>) -> Vec<(String, Image)> {
    let same = channels.windows(2).all(|c| c[0] == c[1]);
    let names: &[&str] = if channels.len() == 1 {
        &["MSheet1"]
    } else if same {
        &["Grey"]
    } else {
        &["Red", "Green", "Blue"]
    };
    names
        .iter()
        .zip(channels)
        .filter_map(|(n, data)| {
            let mut img = Image::new(width, height, data).ok()?;
            // Positions are pixel indices from 0 until a pixel size is given.
            img.x = (0.0, (width - 1) as f64);
            img.y = (0.0, (height - 1) as f64);
            Some((n.to_string(), img))
        })
        .collect()
}

impl Viewer {
    /// Reads each picture file into a new matrix, one undo step each.
    pub(crate) fn import_pictures(&mut self, paths: &[PathBuf]) {
        let mut made = 0;
        let mut problems = Vec::new();
        for path in paths {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let read = std::fs::metadata(path)
                .map_err(|e| e.to_string())
                .and_then(|m| {
                    if m.len() > MAX_FILE {
                        Err("it is larger than 512 MB".into())
                    } else {
                        std::fs::read(path).map_err(|e| e.to_string())
                    }
                })
                .and_then(|b| crate::platform::picture_values(&b));
            match read {
                Ok((w, h, channels)) => {
                    let colour = channels.len() == 3;
                    let sheets = sheets(w, h, channels);
                    let what = match (colour, sheets.len()) {
                        (true, 3) => ", red, green and blue as three sheets",
                        (true, _) => ", a colour file whose three channels are equal",
                        _ => "",
                    };
                    let added = self.add_matrix(sheets, &format!("Imported from {name}{what}"));
                    // What was asked for comes to the front.
                    if let Some(row) = added.and_then(|id| self.row_of(id)) {
                        self.open_row(row, false);
                    }
                    made += 1;
                }
                Err(why) => problems.push(format!("{name}: {why}")),
            }
        }
        if !problems.is_empty() {
            let done = if made > 0 {
                format!("Imported {made}; not imported: ")
            } else {
                "Not imported: ".to_string()
            };
            self.flash = Some(done + &problems.join("; "));
        }
    }

    /// The picture the file keeps for a matrix sheet without values.
    fn stored_of(&mut self, on: (WindowId, usize)) -> Option<&MatrixPicture> {
        if self.images.stored.found.is_none() {
            let empty: Vec<String> = self
                .project
                .root
                .all_windows()
                .iter()
                .filter_map(|w| match w {
                    Window::Matrix(m) if m.sheets.iter().all(|s| s.values.is_empty()) => {
                        Some(m.name.clone())
                    }
                    _ => None,
                })
                .collect();
            let found = match &self.save.doc {
                Some(doc) if !empty.is_empty() => {
                    exodus_opj::read_matrix_pictures(&doc.bytes, &empty).unwrap_or_default()
                }
                _ => Vec::new(),
            };
            self.images.stored.found = Some(found);
        }
        let name = self.project.root.window(on.0)?.name();
        self.images
            .stored
            .found
            .as_ref()?
            .iter()
            .find(|p| p.window == name && p.sheet == on.1)
    }

    /// That picture reduced for the screen.
    pub(crate) fn stored_view(&mut self, on: (WindowId, usize)) -> Option<Shown> {
        if let Some((_, s)) = self.images.stored.shown.iter().find(|s| s.0 == on) {
            return Some(s.clone());
        }
        let (width, height, rgba, full) =
            crate::platform::picture_view(&self.stored_of(on)?.png, 1024)?;
        let shown = Shown {
            width: width as u32,
            height: height as u32,
            rgba: Arc::new(rgba),
            full,
        };
        self.images.stored.shown.push((on, shown.clone()));
        Some(shown)
    }

    pub(crate) fn no_picture_text(&mut self, on: (WindowId, usize)) -> String {
        match self.stored_of(on) {
            Some(p) => format!(
                "This image matrix keeps a picture of {} x {} pixels in the file and no values.",
                p.width, p.height
            ),
            None => "This matrix holds no values.".into(),
        }
    }

    pub(crate) fn stored_picture_controls(
        &mut self,
        p: &mut Painter<'_>,
        f: &mut Flow,
        on: (WindowId, usize),
    ) {
        if self.stored_of(on).is_none() {
            return;
        }
        let b = rect(f.x, f.y, f.w, 28.0);
        self.an_button(
            p,
            "img:read",
            b,
            "Read the picture as a new matrix",
            (false, true),
        );
        f.y += 36.0;
    }

    pub(crate) fn read_stored_picture(&mut self, on: (WindowId, usize)) {
        let Some(picture) = self.stored_of(on) else {
            return;
        };
        let (png, window) = (picture.png.clone(), picture.window.clone());
        match crate::platform::picture_values(&png) {
            Ok((w, h, channels)) => {
                let label = format!("Read from the picture stored in {window}");
                self.add_matrix(sheets(w, h, channels), &label);
            }
            Err(why) => self.images.refusal = Some(why),
        }
    }
}
