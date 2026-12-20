//! The only file with `unsafe`: what the page provides (imports, `exodus.js` is the other
//! side of each) and what the page calls (exports, thin wrappers over `host`).
//!
//! Numbers cross as numbers; text and pixels cross as a pointer and a length into this
//! module's memory, which the page reads or writes while the call lasts. The page gets a
//! block to write into with `exodus_alloc` and gives it back with `exodus_free`.

use crate::draw::{Sink, TextDraw};
use crate::host;
use crate::text::Measured;
use exodus_scene::{Color, LineCap, LineJoin, Rect, Stroke};
use exodus_shell::Mapping;

#[link(wasm_import_module = "exodus")]
unsafe extern "C" {
    fn target_begin(kind: u32, w: u32, h: u32, sx: f64, sy: f64);
    fn target_end();
    fn target_read(ptr: *mut u8, len: usize) -> u32;
    fn draw_path(
        ops: *const f64,
        n: usize,
        fill: u32,
        stroke: u32,
        width: f64,
        flags: u32,
        dash: *const f64,
        ndash: usize,
    );
    fn draw_text(
        at_x: f64,
        at_y: f64,
        rotation: f64,
        x: f64,
        y: f64,
        ptr: *const u8,
        len: usize,
        face: u32,
        size: f64,
        color: u32,
        underline: f64,
    );
    fn push_clip(x: f64, y: f64, w: f64, h: f64);
    fn pop_clip();
    fn draw_image(
        key_lo: u32,
        key_hi: u32,
        ptr: *const u8,
        w: u32,
        h: u32,
        x: f64,
        y: f64,
        rw: f64,
        rh: f64,
    );
    fn layer_begin(id: u32, x: f64, y: f64, w: f64, h: f64);
    fn layer_end(id: u32);
    fn layer_reuse(id: u32, cx: f64, cy: f64, cw: f64, ch: f64, sx: f64, sy: f64, dx: f64, dy: f64);
    fn layers_retain(ptr: *const u32, n: usize);
    fn measure(ptr: *const u8, len: usize, face: u32, size: f64, out: *mut f64);
    fn now() -> f64;
    fn wall() -> f64;
    fn download(
        name_ptr: *const u8,
        name_len: usize,
        mime_ptr: *const u8,
        mime_len: usize,
        data_ptr: *const u8,
        data_len: usize,
    );
    fn write_project(
        name_ptr: *const u8,
        name_len: usize,
        data_ptr: *const u8,
        data_len: usize,
        target: u32,
    ) -> u32;
    fn detach_file();
    fn project_access() -> u32;
    fn set_appearance(dark: u32);
    fn pick_file();
    fn pick_example();
    fn set_title(ptr: *const u8, len: usize, edited: u32);
    fn describe_focus(ptr: *const u8, len: usize);
    fn show_error(ptr: *const u8, len: usize);
    fn show_tooltip(ptr: *const u8, len: usize);
    fn clipboard_write(ptr: *const u8, len: usize);
    fn clipboard_write_data(
        mime_ptr: *const u8,
        mime_len: usize,
        data_ptr: *const u8,
        data_len: usize,
    );
    fn clipboard_read();
    fn log_error(ptr: *const u8, len: usize);
}

fn rgba(c: Color) -> u32 {
    u32::from(c.r) << 24 | u32::from(c.g) << 16 | u32::from(c.b) << 8 | u32::from(c.a)
}

// -- the safe face of the imports ------------------------------------------------------------------

/// Starts drawing into the page's canvas (`kind` 0) or a bitmap of `w` by `h` pixels the page
/// makes (`kind` 1), with `sx`, `sy` device pixels to a point.
pub fn begin_target(kind: u32, w: u32, h: u32, sx: f64, sy: f64) {
    // SAFETY: numbers only.
    unsafe { target_begin(kind, w, h, sx, sy) }
}

pub fn end_target() {
    // SAFETY: no arguments.
    unsafe { target_end() }
}

/// The pixels of the bitmap made with `begin_target(1, ..)`, RGBA, straight alpha.
pub fn read_target(width: usize, height: usize) -> Option<Vec<u8>> {
    let mut out = vec![0_u8; width * height * 4];
    // SAFETY: the page writes at most `len` bytes at `ptr`, into the block just made.
    let ok = unsafe { target_read(out.as_mut_ptr(), out.len()) };
    (ok != 0).then_some(out)
}

pub fn media_time() -> f64 {
    // SAFETY: no arguments.
    unsafe { now() }
}

pub fn wall_time() -> f64 {
    // SAFETY: no arguments.
    unsafe { wall() }
}

/// A standalone export is always a download.
pub fn save_file(name: &str, mime: &str, bytes: &[u8]) {
    // SAFETY: the page reads the three blocks during the call and keeps no pointer.
    unsafe {
        download(
            name.as_ptr(),
            name.len(),
            mime.as_ptr(),
            mime.len(),
            bytes.as_ptr(),
            bytes.len(),
        )
    }
}

/// Returns an operation ID. The page copies both slices before returning.
pub fn begin_write(name: &str, bytes: &[u8], target: exodus_shell::ProjectTarget) -> u32 {
    // SAFETY: both slices live for the call. No pointer is retained by the page.
    unsafe {
        write_project(
            name.as_ptr(),
            name.len(),
            bytes.as_ptr(),
            bytes.len(),
            target as u32,
        )
    }
}

/// The user has confirmed they are keeping a downloaded copy as their new document.
pub fn detach() {
    // SAFETY: no arguments or result.
    unsafe { detach_file() }
}

/// Reflect an explicit choice in the page and subsequent documents.
pub fn appearance(dark: bool) {
    // SAFETY: the import accepts a boolean encoded in one integer.
    unsafe { set_appearance(u32::from(dark)) }
}

/// Bit 0 indicates an open file handle, bit 1 a Save As picker.
pub fn file_access() -> u32 {
    // SAFETY: no inputs or pointers. The result is a bit set.
    unsafe { project_access() }
}

/// The message names the actual destination on success, or the reason on failure.
#[unsafe(no_mangle)]
pub extern "C" fn exodus_delivery(ptr: *const u8, len: usize, operation: u32, status: u32) -> u32 {
    use exodus_shell::Delivery;
    let message = string(ptr, len);
    host::delivery(
        operation,
        match status {
            1 => Delivery::Written(message),
            2 => Delivery::Downloaded(message),
            3 => Delivery::Cancelled,
            _ => Delivery::Failed(message),
        },
    )
}

/// Asks the page to open its file picker. It must come from inside an event the person made.
pub fn open_example() {
    // SAFETY: no parameters. The page queues the request after this event.
    unsafe { pick_example() }
}

pub fn open_picker() {
    // SAFETY: no arguments.
    unsafe { pick_file() }
}

pub fn title(text: &str, edited: bool) {
    // SAFETY: read during the call.
    unsafe { set_title(text.as_ptr(), text.len(), u32::from(edited)) }
}

pub fn describe(text: &str) {
    // SAFETY: the page reads this UTF-8 slice during the call.
    unsafe { describe_focus(text.as_ptr(), text.len()) }
}

pub fn error(text: &str) {
    // SAFETY: read during the call.
    unsafe { show_error(text.as_ptr(), text.len()) }
}

pub fn tooltip(text: &str) {
    // SAFETY: read during the call.
    unsafe { show_tooltip(text.as_ptr(), text.len()) }
}

pub fn write_clipboard(text: &str) {
    // SAFETY: read during the call.
    unsafe { clipboard_write(text.as_ptr(), text.len()) }
}

pub fn write_clipboard_data(mime: &str, bytes: &[u8]) {
    // SAFETY: both read during the call.
    unsafe {
        clipboard_write_data(mime.as_ptr(), mime.len(), bytes.as_ptr(), bytes.len());
    }
}

/// Asks for the clipboard's text; it comes back through `exodus_paste`.
pub fn read_clipboard() {
    // SAFETY: no arguments.
    unsafe { clipboard_read() }
}

pub fn log(text: &str) {
    // SAFETY: read during the call.
    unsafe { log_error(text.as_ptr(), text.len()) }
}

/// Draws into whatever target is begun, through the page's context.
pub struct Canvas;

impl Sink for Canvas {
    fn path(&mut self, ops: &[f64], fill: Option<Color>, stroke: Option<&Stroke>) {
        let mut flags = 0_u32;
        let (mut fill_c, mut stroke_c, mut width) = (0, 0, 0.0);
        let empty: [f64; 0] = [];
        let mut dash: &[f64] = &empty;
        if let Some(c) = fill {
            flags |= 1;
            fill_c = rgba(c);
        }
        if let Some(s) = stroke {
            flags |= 2;
            stroke_c = rgba(s.color);
            width = s.width;
            flags |= (match s.cap {
                LineCap::Butt => 0,
                LineCap::Round => 1,
                LineCap::Square => 2,
            }) << 2;
            flags |= (match s.join {
                LineJoin::Miter => 0,
                LineJoin::Round => 1,
                LineJoin::Bevel => 2,
            }) << 4;
            dash = &s.dash;
        }
        // SAFETY: both blocks are read during the call.
        unsafe {
            draw_path(
                ops.as_ptr(),
                ops.len(),
                fill_c,
                stroke_c,
                width,
                flags,
                dash.as_ptr(),
                dash.len(),
            );
        }
    }

    fn text(&mut self, t: &TextDraw<'_>) {
        // SAFETY: the text is read during the call.
        unsafe {
            draw_text(
                t.at.x,
                t.at.y,
                t.rotation,
                t.x,
                t.y,
                t.text.as_ptr(),
                t.text.len(),
                t.face,
                t.size,
                rgba(t.color),
                t.underline,
            );
        }
    }

    fn push_clip(&mut self, r: Rect) {
        // SAFETY: numbers only.
        unsafe { push_clip(r.x, r.y, r.width, r.height) }
    }

    fn pop_clip(&mut self) {
        // SAFETY: no arguments.
        unsafe { pop_clip() }
    }

    fn image(&mut self, key: u64, rect: Rect, width: u32, height: u32, pixels: &[u8]) {
        // SAFETY: the pixels are read during the call, and only if the page has none kept
        // under `key`.
        unsafe {
            draw_image(
                key as u32,
                (key >> 32) as u32,
                pixels.as_ptr(),
                width,
                height,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
            );
        }
    }

    fn layer_begin(&mut self, id: u32, r: Rect) {
        // SAFETY: numbers only.
        unsafe { layer_begin(id, r.x, r.y, r.width, r.height) }
    }

    fn layer_end(&mut self, id: u32) {
        // SAFETY: numbers only.
        unsafe { layer_end(id) }
    }

    fn layer_reuse(&mut self, id: u32, clip: Rect, map: Mapping) {
        // SAFETY: numbers only.
        unsafe {
            layer_reuse(
                id,
                clip.x,
                clip.y,
                clip.width,
                clip.height,
                map.sx,
                map.sy,
                map.dx,
                map.dy,
            );
        }
    }

    fn layers_retain(&mut self, ids: &[u32]) {
        // SAFETY: read during the call.
        unsafe { layers_retain(ids.as_ptr(), ids.len()) }
    }

    fn measure(&mut self, text: &str, face: u32, size: f64) -> Measured {
        measure_text(text, face, size)
    }
}

/// Width, ascent and descent of `text` in the browser's font for `face` at `size` points.
pub fn measure_text(text: &str, face: u32, size: f64) -> Measured {
    let mut out = [0.0_f64; 3];
    // SAFETY: the page writes three numbers at `out`, which has room for them.
    unsafe { measure(text.as_ptr(), text.len(), face, size, out.as_mut_ptr()) };
    (out[0], out[1], out[2])
}

// -- the exports --------------------------------------------------------------------------------------------

/// A block of `len` bytes in this memory for the page to write into.
#[unsafe(no_mangle)]
pub extern "C" fn exodus_alloc(len: usize) -> *mut u8 {
    let mut block = vec![0_u8; len.max(1)];
    let ptr = block.as_mut_ptr();
    std::mem::forget(block);
    ptr
}

/// # Safety
/// `ptr` and `len` are what `exodus_alloc` returned and was asked for, once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exodus_free(ptr: *mut u8, len: usize) {
    // SAFETY: the caller gives back a block `exodus_alloc` made, of that length.
    drop(unsafe { Vec::from_raw_parts(ptr, len.max(1), len.max(1)) });
}

/// The `len` bytes at `ptr` the page wrote.
fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    // SAFETY: the page passes a block it filled and keeps alive during the call.
    unsafe { std::slice::from_raw_parts(ptr, len) }
}

fn string(ptr: *const u8, len: usize) -> String {
    String::from_utf8_lossy(bytes(ptr, len)).into_owned()
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_resize(width: f64, height: f64, dpr: f64) -> u32 {
    host::resize(width, height, dpr)
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_scheme(dark: u32, reduce_motion: u32, contrast: u32, opaque: u32) -> u32 {
    host::scheme(
        dark != 0,
        reduce_motion != 0,
        exodus_shell::DisplayOptions {
            contrast: contrast != 0,
            opaque: opaque != 0,
        },
    )
}

/// Pointer kinds are 0 down, 1 up, 2 move, 3 drag, 4 query touch target,
/// 5 cancel. `button` 0 left, 1 right, 2 other. `mods` shift 1,
/// alt 2, command 4, control 8.
#[unsafe(no_mangle)]
pub extern "C" fn exodus_pointer(
    kind: u32,
    x: f64,
    y: f64,
    button: u32,
    mods: u32,
    clicks: u32,
) -> u32 {
    host::pointer(kind, x, y, button, mods, clicks)
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_wheel(x: f64, y: f64, dx: f64, dy: f64, precise: u32, mods: u32) -> u32 {
    host::wheel(x, y, dx, dy, precise != 0, mods)
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_magnify(x: f64, y: f64, delta: f64, mods: u32) -> u32 {
    host::magnify(x, y, delta, mods)
}

/// A key went down: `text` is what it types, `key` the Mac virtual key code the app knows,
/// `ch` the character the key has without shift (for the menu's shortcuts).
#[unsafe(no_mangle)]
pub extern "C" fn exodus_key(
    text_ptr: *const u8,
    text_len: usize,
    key: u32,
    ch_ptr: *const u8,
    ch_len: usize,
    mods: u32,
    repeat: u32,
) -> u32 {
    host::key(
        string(text_ptr, text_len),
        key as u16,
        &string(ch_ptr, ch_len),
        mods,
        repeat != 0,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_text(ptr: *const u8, len: usize) -> u32 {
    host::text(string(ptr, len))
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_compose(ptr: *const u8, len: usize, from: u32, to: u32) -> u32 {
    host::compose(string(ptr, len), from as usize, to as usize)
}

/// `kind` 0 copy, 1 cut.
#[unsafe(no_mangle)]
pub extern "C" fn exodus_clipboard(kind: u32) -> u32 {
    host::clipboard(kind)
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_paste(ptr: *const u8, len: usize) -> u32 {
    host::paste(string(ptr, len))
}

/// A file the person chose or dropped.
#[unsafe(no_mangle)]
pub extern "C" fn exodus_open(
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
    example: u32,
) -> u32 {
    host::open(
        &string(name_ptr, name_len),
        bytes(data_ptr, data_len).to_vec(),
        example != 0,
    )
}

/// One display frame: `now` is the page's `performance.now()` in milliseconds.
#[unsafe(no_mangle)]
pub extern "C" fn exodus_frame(now_ms: f64) -> u32 {
    host::frame(now_ms / 1000.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn exodus_tooltip(x: f64, y: f64) {
    host::tooltip_at(x, y);
}

/// Writes the text field's caret box (x, y, width, height) at `out`; 0 when no field has the
/// keyboard.
///
/// # Safety
/// `out` has room for four numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exodus_caret(out: *mut f64) -> u32 {
    match host::caret() {
        Some(r) => {
            // SAFETY: the caller reserved four numbers at `out`.
            unsafe {
                out.write(r.x);
                out.add(1).write(r.y);
                out.add(2).write(r.width);
                out.add(3).write(r.height);
            }
            1
        }
        None => 0,
    }
}
