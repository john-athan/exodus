//! Small, locally packaged UI assets. Author-supplied pages do not use these.
use exodus_scene::{Item, Rect};
use std::sync::{Arc, OnceLock};

pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl Bitmap {
    pub fn from_png(bytes: &[u8]) -> Self {
        let (width, height, rgba) = exodus_opj::fidelity::decode_preview(bytes)
            .expect("the packaged PNG assets are checked in tests");
        Self {
            width,
            height,
            rgba: Arc::new(rgba),
        }
    }

    pub fn place(&self, rect: Rect) -> Item {
        Item::Image {
            rect,
            width: self.width,
            height: self.height,
            rgba: Arc::clone(&self.rgba),
        }
    }
}

/// As in the packaged icon set, the glass occupies 80.5% of the square.
pub fn mark(rect: Rect) -> Item {
    static MARK: OnceLock<Bitmap> = OnceLock::new();
    MARK.get_or_init(|| Bitmap::from_png(include_bytes!("../../../web/icon-192.png")))
        .place(rect)
}
