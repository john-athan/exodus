//! The only file of this crate with `unsafe`: hand-written declarations of the Win32, COM,
//! Direct2D, DirectWrite and WIC calls Exodus makes, and a safe API over them.
//!
//! COM objects are called through their vtables by slot number (`vcall!`); every slot number
//! was read off the Windows SDK headers (the mingw-w64 copies), with the interface's base
//! interfaces counted first. Nothing in this file keeps a raw pointer past the call that made
//! it except inside [`Com`], which owns one reference and releases it when dropped.
//!
//! Everything runs on one thread (the main thread): the factories are single threaded and kept
//! per thread.

#![allow(
    non_snake_case,
    non_camel_case_types,
    clippy::upper_case_acronyms,
    clippy::too_many_arguments,
    clippy::chunks_exact_to_as_chunks
)]

use crate::Error;
use exodus_scene::{Color, LineCap, LineJoin, PathCommand, Point, Rect, Stroke};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::ptr;

pub type Hwnd = isize;

// ---------------------------------------------------------------------------------------------
// Raw types
// ---------------------------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MSG {
    hwnd: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: POINT,
}

#[repr(C)]
struct WNDCLASSEXW {
    size: u32,
    style: u32,
    proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu_name: *const u16,
    class_name: *const u16,
    icon_small: isize,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: isize,
    erase: i32,
    paint: RECT,
    restore: i32,
    update: i32,
    reserved: [u8; 32],
}

#[repr(C)]
struct BITMAPINFO {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    colors_used: u32,
    colors_important: u32,
    /// The one palette entry the declaration of the C struct has; unused at 32 bits.
    palette: [u32; 1],
}

#[repr(C)]
struct TRACKMOUSEEVENT {
    size: u32,
    flags: u32,
    track: isize,
    hover: u32,
}

#[repr(C)]
struct COMPOSITIONFORM {
    style: u32,
    pos: POINT,
    area: RECT,
}

#[repr(C)]
struct CANDIDATEFORM {
    index: u32,
    style: u32,
    pos: POINT,
    area: RECT,
}

#[repr(C)]
struct TOOLINFOW {
    size: u32,
    flags: u32,
    hwnd: isize,
    id: usize,
    rect: RECT,
    instance: isize,
    text: *mut u16,
    param: isize,
    reserved: *mut c_void,
}

#[repr(C)]
struct INITCOMMONCONTROLSEX {
    size: u32,
    classes: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUID {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> GUID {
    GUID { d1, d2, d3, d4 }
}

const IID_ID2D1_FACTORY: GUID = guid(
    0x06152247,
    0x6f50,
    0x465a,
    [0x92, 0x45, 0x11, 0x8b, 0xfd, 0x3b, 0x60, 0x07],
);
const IID_IDWRITE_FACTORY: GUID = guid(
    0xb859ee5a,
    0xd838,
    0x4b5b,
    [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48],
);
const CLSID_WIC_FACTORY: GUID = guid(
    0xcacaf262,
    0x9370,
    0x4615,
    [0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a],
);
const IID_IWIC_FACTORY: GUID = guid(
    0xec5ec8a9,
    0xc395,
    0x4314,
    [0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70],
);
const CONTAINER_PNG: GUID = guid(
    0x1b7cfaf4,
    0x713f,
    0x473c,
    [0xbb, 0xcd, 0x61, 0x37, 0x42, 0x5f, 0xae, 0xaf],
);
const CONTAINER_TIFF: GUID = guid(
    0x163bcc30,
    0xe2e9,
    0x4f0b,
    [0x96, 0x1d, 0xa3, 0xe9, 0xfd, 0xb7, 0x88, 0xa3],
);
const PIXEL_PBGRA: GUID = guid(
    0x6fddc324,
    0x4e03,
    0x4bfe,
    [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x10],
);
const PIXEL_BGRA: GUID = guid(
    0x6fddc324,
    0x4e03,
    0x4bfe,
    [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0f],
);
const CLSID_FILE_OPEN_DIALOG: GUID = guid(
    0xdc1c5a9c,
    0xe88a,
    0x4dde,
    [0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7],
);
const CLSID_FILE_SAVE_DIALOG: GUID = guid(
    0xc0b4e2f3,
    0xba21,
    0x4773,
    [0x8d, 0xba, 0x33, 0x5e, 0xc9, 0x46, 0xeb, 0x8b],
);
const IID_IFILE_DIALOG: GUID = guid(
    0x42f85136,
    0xdb7e,
    0x439c,
    [0x85, 0xf1, 0xe4, 0x07, 0x5d, 0x13, 0x5f, 0xc8],
);
const IID_ISHELL_ITEM: GUID = guid(
    0x43826d1e,
    0xe718,
    0x42ee,
    [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe],
);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct P2F {
    x: f32,
    y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RectF {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SizeF {
    width: f32,
    height: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SizeU {
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ColorF {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Matrix3x2 {
    m11: f32,
    m12: f32,
    m21: f32,
    m22: f32,
    dx: f32,
    dy: f32,
}

impl Matrix3x2 {
    const IDENTITY: Matrix3x2 = Matrix3x2 {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        dx: 0.0,
        dy: 0.0,
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PixelFormat {
    format: u32,
    alpha_mode: u32,
}

#[repr(C)]
struct RenderTargetProperties {
    kind: u32,
    pixel_format: PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
    usage: u32,
    min_level: u32,
}

#[repr(C)]
struct HwndRenderTargetProperties {
    hwnd: isize,
    pixel_size: SizeU,
    present_options: u32,
}

#[repr(C)]
struct BitmapProperties {
    pixel_format: PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
}

#[repr(C)]
struct StrokeStyleProperties {
    start_cap: u32,
    end_cap: u32,
    dash_cap: u32,
    line_join: u32,
    miter_limit: f32,
    dash_style: u32,
    dash_offset: f32,
}

#[repr(C)]
struct BezierSegment {
    p1: P2F,
    p2: P2F,
    p3: P2F,
}

#[repr(C)]
#[derive(Default)]
struct DWriteTextMetrics {
    left: f32,
    top: f32,
    width: f32,
    width_with_trailing: f32,
    height: f32,
    layout_width: f32,
    layout_height: f32,
    max_bidi_depth: u32,
    line_count: u32,
}

#[repr(C)]
#[derive(Default)]
struct DWriteLineMetrics {
    length: u32,
    trailing_whitespace: u32,
    newline: u32,
    height: f32,
    baseline: f32,
    trimmed: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DWriteTextRange {
    start: u32,
    length: u32,
}

#[repr(C)]
struct WicRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[repr(C)]
struct FilterSpec {
    name: *const u16,
    spec: *const u16,
}

#[repr(C)]
struct GLYPHMETRICS {
    black_box_x: u32,
    black_box_y: u32,
    origin: POINT,
    cell_inc_x: i16,
    cell_inc_y: i16,
}

#[repr(C)]
struct FIXED {
    fract: u16,
    value: i16,
}

#[repr(C)]
struct MAT2 {
    m11: FIXED,
    m12: FIXED,
    m21: FIXED,
    m22: FIXED,
}

// ---------------------------------------------------------------------------------------------
// Imports
// ---------------------------------------------------------------------------------------------

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(class: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *mut c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn DestroyWindow(hwnd: isize) -> i32;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn GetClientRect(hwnd: isize, rect: *mut RECT) -> i32;
    fn GetWindowLongW(hwnd: isize, index: i32) -> i32;
    fn SetFocus(hwnd: isize) -> isize;
    fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32)
    -> i32;
    fn AdjustWindowRectExForDpi(
        rect: *mut RECT,
        style: u32,
        menu: i32,
        ex_style: u32,
        dpi: u32,
    ) -> i32;
    fn GetDpiForWindow(hwnd: isize) -> u32;
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    fn GetMessageW(msg: *mut MSG, hwnd: isize, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> isize;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> i32;
    fn SendMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn SetTimer(hwnd: isize, id: usize, ms: u32, proc: *const c_void) -> usize;
    fn KillTimer(hwnd: isize, id: usize) -> i32;
    fn InvalidateRect(hwnd: isize, rect: *const RECT, erase: i32) -> i32;
    fn BeginPaint(hwnd: isize, ps: *mut PAINTSTRUCT) -> isize;
    fn EndPaint(hwnd: isize, ps: *const PAINTSTRUCT) -> i32;
    fn LoadCursorW(instance: isize, name: usize) -> isize;
    fn LoadIconW(instance: isize, name: usize) -> isize;
    fn SetCursor(cursor: isize) -> isize;
    fn SetCapture(hwnd: isize) -> isize;
    fn ReleaseCapture() -> i32;
    fn TrackMouseEvent(t: *mut TRACKMOUSEEVENT) -> i32;
    fn GetKeyState(vk: i32) -> i16;
    fn GetKeyboardState(state: *mut u8) -> i32;
    fn ToUnicodeEx(
        vk: u32,
        scan: u32,
        state: *const u8,
        buf: *mut u16,
        cch: i32,
        flags: u32,
        layout: isize,
    ) -> i32;
    fn GetKeyboardLayout(thread: u32) -> isize;
    fn CreateMenu() -> isize;
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
    fn SetMenu(hwnd: isize, menu: isize) -> i32;
    fn DrawMenuBar(hwnd: isize) -> i32;
    fn EnableMenuItem(menu: isize, id: u32, flags: u32) -> i32;
    fn CheckMenuItem(menu: isize, id: u32, flags: u32) -> u32;
    fn ModifyMenuW(menu: isize, pos: u32, flags: u32, id: usize, text: *const u16) -> i32;
    fn GetMenuItemCount(menu: isize) -> i32;
    fn DeleteMenu(menu: isize, pos: u32, flags: u32) -> i32;
    fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn SetWindowTextW(hwnd: isize, text: *const u16) -> i32;
    fn GetDoubleClickTime() -> u32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetSysColor(index: i32) -> u32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, ini: u32) -> i32;
    fn OpenClipboard(hwnd: isize) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, handle: isize) -> isize;
    fn GetClipboardData(format: u32) -> isize;
    fn CloseClipboard() -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn ScreenToClient(hwnd: isize, p: *mut POINT) -> i32;
    fn ClientToScreen(hwnd: isize, p: *mut POINT) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut RECT) -> i32;
    fn UpdateWindow(hwnd: isize) -> i32;
    fn IsZoomed(hwnd: isize) -> i32;
    fn PrintWindow(hwnd: isize, dc: isize, flags: u32) -> i32;
    fn GetDC(hwnd: isize) -> isize;
    fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetModuleFileNameW(module: isize, buf: *mut u16, size: u32) -> u32;
    fn GlobalAlloc(flags: u32, bytes: usize) -> isize;
    fn GlobalFree(handle: isize) -> isize;
    fn GlobalLock(handle: isize) -> *mut c_void;
    fn GlobalUnlock(handle: isize) -> i32;
    fn GlobalSize(handle: isize) -> usize;
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn DeleteDC(dc: isize) -> i32;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_family: u32,
        face: *const u16,
    ) -> isize;
    fn SelectObject(dc: isize, object: isize) -> isize;
    fn DeleteObject(object: isize) -> i32;
    fn CreateDIBSection(
        dc: isize,
        info: *const BITMAPINFO,
        usage: u32,
        bits: *mut *mut c_void,
        section: isize,
        offset: u32,
    ) -> isize;
    fn BitBlt(
        dst: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: isize,
        sx: i32,
        sy: i32,
        rop: u32,
    ) -> i32;
    fn GdiFlush() -> i32;
    fn GetGlyphOutlineW(
        dc: isize,
        ch: u32,
        format: u32,
        metrics: *mut GLYPHMETRICS,
        size: u32,
        buffer: *mut c_void,
        matrix: *const MAT2,
    ) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragAcceptFiles(hwnd: isize, accept: i32);
    fn DragQueryFileW(drop: isize, index: u32, buf: *mut u16, cch: u32) -> u32;
    fn DragFinish(drop: isize);
    fn DragQueryPoint(drop: isize, p: *mut POINT) -> i32;
    fn SHAddToRecentDocs(flags: u32, pv: *const c_void);
    fn SHChangeNotify(event: i32, flags: u32, a: *const c_void, b: *const c_void);
    fn SHCreateItemFromParsingName(
        path: *const u16,
        bind: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    fn CoCreateInstance(
        clsid: *const GUID,
        outer: *mut c_void,
        context: u32,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(p: *mut c_void);
    fn CreateStreamOnHGlobal(h: isize, delete: i32, out: *mut *mut c_void) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: isize,
        sub: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn RegCreateKeyExW(
        key: isize,
        sub: *const u16,
        reserved: u32,
        class: *mut u16,
        options: u32,
        access: u32,
        security: *mut c_void,
        result: *mut isize,
        disposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        key: isize,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> i32;
    fn RegCloseKey(key: isize) -> i32;
    fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
    fn RegDeleteKeyValueW(key: isize, sub: *const u16, value: *const u16) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "imm32")]
unsafe extern "system" {
    fn ImmGetContext(hwnd: isize) -> isize;
    fn ImmReleaseContext(hwnd: isize, himc: isize) -> i32;
    fn ImmGetCompositionStringW(himc: isize, index: u32, buf: *mut c_void, len: u32) -> i32;
    fn ImmSetCompositionWindow(himc: isize, form: *const COMPOSITIONFORM) -> i32;
    fn ImmSetCandidateWindow(himc: isize, form: *const CANDIDATEFORM) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn InitCommonControlsEx(icc: *const INITCOMMONCONTROLSEX) -> i32;
}

#[link(name = "d2d1")]
unsafe extern "system" {
    fn D2D1CreateFactory(
        kind: u32,
        iid: *const GUID,
        options: *const c_void,
        out: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "dwrite")]
unsafe extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const GUID, out: *mut *mut c_void) -> i32;
}

// ---------------------------------------------------------------------------------------------
// COM
// ---------------------------------------------------------------------------------------------

/// Calls slot `$idx` of the vtable of the COM object `$obj` as `fn($types) -> $ret`.
/// Must be used inside an `unsafe` block whose caller knows the slot has that signature.
macro_rules! vcall {
    ($obj:expr, $idx:expr, fn($($t:ty),* $(,)?) -> $r:ty $(, $a:expr)* $(,)?) => {{
        let o: *mut c_void = $obj;
        let f: unsafe extern "system" fn(*mut c_void $(, $t)*) -> $r =
            std::mem::transmute(*(*(o as *const *const usize)).add($idx));
        f(o $(, $a)*)
    }};
}

fn failed(hr: i32) -> bool {
    hr < 0
}

/// One owned reference to a COM object.
pub struct Com(*mut c_void);

impl Com {
    fn new(p: *mut c_void) -> Option<Com> {
        (!p.is_null()).then_some(Com(p))
    }
    fn get(&self) -> *mut c_void {
        self.0
    }
}

impl Clone for Com {
    fn clone(&self) -> Com {
        // SAFETY: IUnknown::AddRef is slot 1 of every COM vtable.
        unsafe { vcall!(self.0, 1, fn() -> u32) };
        Com(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release is slot 2 of every COM vtable; this is our reference.
        unsafe { vcall!(self.0, 2, fn() -> u32) };
    }
}

impl std::fmt::Debug for Com {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Com({:p})", self.0)
    }
}

/// A nul-terminated UTF-16 copy of `s`.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// The string at `p` up to its nul.
///
/// # Safety
/// `p` points to a nul-terminated UTF-16 string.
unsafe fn from_wide_ptr(p: *const u16) -> String {
    let mut n = 0;
    // SAFETY: the caller promised a terminating nul.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

// The caches below are never dropped: a thread-local destructor runs while the process
// exits, after Direct2D, DirectWrite and WIC may have shut down, and a Release then crashes
// (exit 127 in CI, after every script that rendered a PNG). The system frees them at exit.
thread_local! {
    static COM_READY: Cell<bool> = const { Cell::new(false) };
    static D2D: ManuallyDrop<RefCell<Option<Com>>> = const { ManuallyDrop::new(RefCell::new(None)) };
    static DWRITE: ManuallyDrop<RefCell<Option<Com>>> = const { ManuallyDrop::new(RefCell::new(None)) };
    static WIC: ManuallyDrop<RefCell<Option<Com>>> = const { ManuallyDrop::new(RefCell::new(None)) };
}

/// Starts COM on this thread (once).
pub fn init_com() {
    COM_READY.with(|r| {
        if !r.get() {
            r.set(true);
            // SAFETY: COINIT_APARTMENTTHREADED; a second call or a different mode already set
            // by the host returns a harmless failure code.
            unsafe { CoInitializeEx(ptr::null_mut(), 0x2) };
        }
    });
}

fn d2d_factory() -> Result<*mut c_void, Error> {
    init_com();
    D2D.with(|f| {
        let mut f = f.borrow_mut();
        if f.is_none() {
            let mut out = ptr::null_mut();
            // SAFETY: D2D1_FACTORY_TYPE_SINGLE_THREADED, no options, `out` receives a factory.
            let hr = unsafe { D2D1CreateFactory(0, &IID_ID2D1_FACTORY, ptr::null(), &mut out) };
            if failed(hr) {
                return Err(Error::Platform("D2D1CreateFactory"));
            }
            *f = Com::new(out);
        }
        f.as_ref()
            .map(Com::get)
            .ok_or(Error::Platform("D2D1CreateFactory"))
    })
}

fn dwrite_factory() -> Result<*mut c_void, Error> {
    init_com();
    DWRITE.with(|f| {
        let mut f = f.borrow_mut();
        if f.is_none() {
            let mut out = ptr::null_mut();
            // SAFETY: DWRITE_FACTORY_TYPE_SHARED; `out` receives a factory.
            let hr = unsafe { DWriteCreateFactory(0, &IID_IDWRITE_FACTORY, &mut out) };
            if failed(hr) {
                return Err(Error::Platform("DWriteCreateFactory"));
            }
            *f = Com::new(out);
        }
        f.as_ref()
            .map(Com::get)
            .ok_or(Error::Platform("DWriteCreateFactory"))
    })
}

fn wic_factory() -> Result<*mut c_void, Error> {
    init_com();
    WIC.with(|f| {
        let mut f = f.borrow_mut();
        if f.is_none() {
            let mut out = ptr::null_mut();
            // SAFETY: CLSCTX_INPROC_SERVER; `out` receives an IWICImagingFactory.
            let hr = unsafe {
                CoCreateInstance(
                    &CLSID_WIC_FACTORY,
                    ptr::null_mut(),
                    0x1,
                    &IID_IWIC_FACTORY,
                    &mut out,
                )
            };
            if failed(hr) {
                return Err(Error::Platform("WICImagingFactory"));
            }
            *f = Com::new(out);
        }
        f.as_ref()
            .map(Com::get)
            .ok_or(Error::Platform("WICImagingFactory"))
    })
}

// ---------------------------------------------------------------------------------------------
// Time, system settings
// ---------------------------------------------------------------------------------------------

/// Seconds on a monotonic clock (the performance counter), the base of frame timestamps.
pub fn media_time() -> f64 {
    let (mut count, mut freq) = (0_i64, 0_i64);
    // SAFETY: both calls write one i64.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut freq);
    }
    if freq <= 0 {
        0.0
    } else {
        count as f64 / freq as f64
    }
}

/// Whether the system asks for less motion (Settings > Accessibility > Visual effects >
/// Animation effects is off).
pub fn reduce_motion() -> bool {
    let mut on: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION (0x1042) writes one BOOL.
    let ok = unsafe { SystemParametersInfoW(0x1042, 0, (&mut on as *mut i32).cast(), 0) };
    ok != 0 && on == 0
}

fn personalization(setting: &str) -> Option<u32> {
    let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let name = wide(setting);
    let mut value: u32 = 1;
    let mut size: u32 = 4;
    // SAFETY: HKEY_CURRENT_USER, RRF_RT_REG_DWORD; `value` has the 4 bytes `size` says.
    let status = unsafe {
        RegGetValueW(
            0x8000_0001_u32 as i32 as isize,
            sub.as_ptr(),
            name.as_ptr(),
            0x10,
            ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

/// Personalization > Colors, and Accessibility > Contrast themes. A
/// contrast theme can use light paper while apps are set to dark or
/// vice versa. Follow the brightness of its actual window colour.
pub fn display_settings() -> (bool, exodus_shell::DisplayOptions) {
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    let mut hc = HighContrast {
        size: std::mem::size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: ptr::null_mut(),
    };
    // SAFETY: SPI_GETHIGHCONTRAST receives a writable HIGHCONTRASTW and
    // its exact size. Only HCF_HIGHCONTRASTON is read after success.
    let ok =
        unsafe { SystemParametersInfoW(0x0042, hc.size, (&mut hc as *mut HighContrast).cast(), 0) };
    let contrast = ok != 0 && hc.flags & 1 != 0;
    let dark = if contrast {
        // SAFETY: COLOR_WINDOW, returns a COLORREF (BGR).
        let color = unsafe { GetSysColor(5) };
        let (r, g, b) = (color & 255, (color >> 8) & 255, (color >> 16) & 255);
        299 * r + 587 * g + 114 * b < 128000
    } else {
        personalization("AppsUseLightTheme") == Some(0)
    };
    (
        dark,
        exodus_shell::DisplayOptions {
            contrast,
            opaque: contrast || personalization("EnableTransparency") == Some(0),
        },
    )
}

/// Lines a wheel notch scrolls (the system setting; 3 by default).
pub fn wheel_scroll_lines() -> u32 {
    let mut lines: u32 = 3;
    // SAFETY: SPI_GETWHEELSCROLLLINES (0x68) writes one UINT.
    unsafe { SystemParametersInfoW(0x68, 0, (&mut lines as *mut u32).cast(), 0) };
    lines.clamp(1, 100)
}

/// The double click time in milliseconds and the half side of the box a double click stays in
/// (pixels).
pub fn double_click() -> (u32, f64) {
    // SAFETY: plain reads; SM_CXDOUBLECLK is 36.
    unsafe {
        (
            GetDoubleClickTime(),
            f64::from(GetSystemMetrics(36).max(2)) / 2.0,
        )
    }
}

/// The time of the message being handled is not kept; this is the tick clock in milliseconds.
pub fn tick_ms() -> u32 {
    (media_time() * 1000.0) as u64 as u32
}

pub fn set_process_dpi_aware() {
    // SAFETY: DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 is -4; fails harmlessly when the
    // manifest already set it.
    unsafe { SetProcessDpiAwarenessContext(-4) };
}

/// The path of the running program.
pub fn module_path() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = vec![0_u16; 1024];
    // SAFETY: the buffer has 1024 units, which is what the size says.
    let n = unsafe { GetModuleFileNameW(0, buf.as_mut_ptr(), 1024) } as usize;
    (n > 0 && n < 1024).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])))
}

// ---------------------------------------------------------------------------------------------
// Registry: file types
// ---------------------------------------------------------------------------------------------

const HKCU: isize = 0x8000_0001_u32 as i32 as isize;

fn reg_set(subkey: &str, name: Option<&str>, value: &str) -> bool {
    let sub = wide(subkey);
    let mut key: isize = 0;
    // SAFETY: KEY_WRITE (0x20006), REG_OPTION_NON_VOLATILE; `key` receives the handle.
    let status = unsafe {
        RegCreateKeyExW(
            HKCU,
            sub.as_ptr(),
            0,
            ptr::null_mut(),
            0,
            0x20006,
            ptr::null_mut(),
            &mut key,
            ptr::null_mut(),
        )
    };
    if status != 0 {
        return false;
    }
    let name = name.map(wide);
    let data = wide(value);
    // SAFETY: REG_SZ; the data is the UTF-16 text with its nul, `size` in bytes.
    let status = unsafe {
        RegSetValueExW(
            key,
            name.as_ref().map_or(ptr::null(), |n| n.as_ptr()),
            0,
            1,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    // SAFETY: `key` is the handle opened above.
    unsafe { RegCloseKey(key) };
    status == 0
}

/// Registers `extensions` (without dots) to open with `exe` for the current user, under
/// `HKEY_CURRENT_USER\Software\Classes`. Needs no administrator rights.
pub fn register_file_types(
    exe: &Path,
    prog_id: &str,
    description: &str,
    extensions: &[String],
) -> bool {
    let exe = exe.to_string_lossy();
    let mut ok = reg_set(&format!("Software\\Classes\\{prog_id}"), None, description);
    ok &= reg_set(
        &format!("Software\\Classes\\{prog_id}\\DefaultIcon"),
        None,
        &format!("\"{exe}\",0"),
    );
    ok &= reg_set(
        &format!("Software\\Classes\\{prog_id}\\shell\\open\\command"),
        None,
        &format!("\"{exe}\" \"%1\""),
    );
    for e in extensions {
        ok &= reg_set(
            &format!("Software\\Classes\\.{e}\\OpenWithProgids"),
            Some(prog_id),
            "",
        );
    }
    // SHCNE_ASSOCCHANGED, SHCNF_IDLIST.
    // SAFETY: no item identifiers are passed.
    unsafe { SHChangeNotify(0x0800_0000, 0, ptr::null(), ptr::null()) };
    ok
}

/// Removes what [`register_file_types`] wrote.
pub fn unregister_file_types(prog_id: &str, extensions: &[String]) -> bool {
    let mut ok = true;
    let sub = wide(&format!("Software\\Classes\\{prog_id}"));
    // SAFETY: deletes a key tree below HKEY_CURRENT_USER; a missing key (2) is not an error.
    let s = unsafe { RegDeleteTreeW(HKCU, sub.as_ptr()) };
    ok &= s == 0 || s == 2;
    let name = wide(prog_id);
    for e in extensions {
        let sub = wide(&format!("Software\\Classes\\.{e}\\OpenWithProgids"));
        // SAFETY: deletes one value below HKEY_CURRENT_USER; a missing one (2) is fine.
        let s = unsafe { RegDeleteKeyValueW(HKCU, sub.as_ptr(), name.as_ptr()) };
        ok &= s == 0 || s == 2;
    }
    // SHCNE_ASSOCCHANGED, SHCNF_IDLIST.
    // SAFETY: no item identifiers are passed.
    unsafe { SHChangeNotify(0x0800_0000, 0, ptr::null(), ptr::null()) };
    ok
}

/// Tells the shell a document was opened (Recent items, the jump list).
pub fn add_recent_document(path: &Path) {
    let w = wide_path(path);
    // SHARD_PATHW = 3.
    // SAFETY: `w` is a nul-terminated UTF-16 path that lives through the call.
    unsafe { SHAddToRecentDocs(3, w.as_ptr().cast()) };
}

// ---------------------------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------------------------

pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_ACTIVATEAPP: u32 = 0x001C;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
pub const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
pub const WM_IME_COMPOSITION: u32 = 0x010F;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_INITMENUPOPUP: u32 = 0x0117;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_XBUTTONUP: u32 = 0x020C;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_DROPFILES: u32 = 0x0233;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_USER: u32 = 0x0400;

pub const GCS_COMPSTR: u32 = 0x0008;
pub const GCS_CURSORPOS: u32 = 0x0080;
pub const GCS_RESULTSTR: u32 = 0x0800;

/// The window procedure type: a safe function, the glue to Win32 is in this file.
pub type WndProc = extern "system" fn(Hwnd, u32, usize, isize) -> isize;

/// Registers the window class of the application windows.
pub fn register_class(name: &str, proc: WndProc) -> Result<(), Error> {
    let class = wide(name);
    // SAFETY: standard class registration; the class name outlives the call (Windows copies
    // it), the icon is resource 1 of this executable when it has one, else the system's.
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let mut icon = LoadIconW(instance, 1);
        if icon == 0 {
            icon = LoadIconW(0, 32512);
        }
        let wc = WNDCLASSEXW {
            size: std::mem::size_of::<WNDCLASSEXW>() as u32,
            // CS_HREDRAW | CS_VREDRAW would repaint on resize; the paint handler does that.
            style: 0,
            proc: Some(proc),
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon,
            cursor: LoadCursorW(0, 32512),
            background: 0,
            menu_name: ptr::null(),
            class_name: class.as_ptr(),
            icon_small: icon,
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(Error::Platform("RegisterClassExW"));
        }
        let icc = INITCOMMONCONTROLSEX {
            size: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            // ICC_WIN95_CLASSES: tooltips among others.
            classes: 0xFF,
        };
        InitCommonControlsEx(&icc);
    }
    Ok(())
}

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const CW_USEDEFAULT: i32 = i32::MIN;

/// Creates an application window whose client area is `width` by `height` points at the
/// density of the primary display (a window that opens on another display is resized by
/// WM_DPICHANGED). `pos` is the top left corner in pixels or `None` for the system's choice.
pub fn create_window(
    class: &str,
    title: &str,
    width: f64,
    height: f64,
    pos: Option<(i32, i32)>,
) -> Result<Hwnd, Error> {
    let class = wide(class);
    let title = wide(title);
    // SAFETY: standard window creation; the AdjustWindowRect call needs a DPI, the system's is
    // the best guess before the window exists (its menu bar is not counted: the menu is set
    // after, and the client size is corrected below).
    unsafe {
        let dpi = 96;
        let mut r = RECT {
            left: 0,
            top: 0,
            right: crate::input::to_pixels(width, dpi),
            bottom: crate::input::to_pixels(height, dpi),
        };
        AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 1, 0, dpi);
        let (x, y) = pos.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            r.right - r.left,
            r.bottom - r.top,
            0,
            0,
            GetModuleHandleW(ptr::null()),
            ptr::null_mut(),
        );
        if hwnd == 0 {
            return Err(Error::Platform("CreateWindowExW"));
        }
        Ok(hwnd)
    }
}

/// Resizes the window so its client area is `width` by `height` pixels (the frame and the menu
/// bar are added, at the window's own DPI).
pub fn set_client_size(hwnd: Hwnd, width: i32, height: i32) {
    // SAFETY: `hwnd` is a live window of this thread; the rectangle is ours.
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 1, 0, dpi);
        // SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE.
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            r.right - r.left,
            r.bottom - r.top,
            0x2 | 0x4 | 0x10,
        );
    }
}

/// Moves and sizes the window to `rect` (pixels), as WM_DPICHANGED suggests.
pub fn set_window_rect(hwnd: Hwnd, rect: RECT) {
    // SAFETY: a live window; SWP_NOZORDER | SWP_NOACTIVATE.
    unsafe {
        SetWindowPos(
            hwnd,
            0,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            0x4 | 0x10,
        );
    }
}

pub fn show_window(hwnd: Hwnd) {
    // SAFETY: a live window; SW_SHOW is 5.
    unsafe {
        ShowWindow(hwnd, 5);
        SetForegroundWindow(hwnd);
    }
}

/// The window's style bits (GWL_STYLE).
pub fn window_style(hwnd: Hwnd) -> u32 {
    // SAFETY: a live window; GWL_STYLE is -16.
    unsafe { GetWindowLongW(hwnd, -16) as u32 }
}

/// Maximizes the window, or restores it when it is maximized. Returns the result of the system
/// command and whether the window did not follow it, so ShowWindow was called as well.
pub fn maximize_toggle(hwnd: Hwnd) -> (isize, bool) {
    // SAFETY: WM_SYSCOMMAND with SC_MAXIMIZE (0xF030) or SC_RESTORE (0xF120); ShowWindow with
    // SW_MAXIMIZE (3) or SW_RESTORE (9); a live window of this thread.
    unsafe {
        // The press that asked for this holds the mouse capture; a system command while the
        // window has it is not carried out.
        ReleaseCapture();
        // The style bit WS_MAXIMIZE says whether the window is maximized; GWL_STYLE is -16.
        let was = GetWindowLongW(hwnd, -16) as u32 & 0x0100_0000 != 0;
        let sent = SendMessageW(hwnd, 0x0112, if was { 0xF120 } else { 0xF030 }, 0);
        let now = GetWindowLongW(hwnd, -16) as u32 & 0x0100_0000 != 0;
        if now == was {
            ShowWindow(hwnd, if was { 9 } else { 3 });
            return (sent, true);
        }
        (sent, false)
    }
}

pub fn destroy_window(hwnd: Hwnd) {
    // SAFETY: a live window of this thread.
    unsafe { DestroyWindow(hwnd) };
}

pub fn set_title(hwnd: Hwnd, title: &str) {
    let t = wide(title);
    // SAFETY: a live window; `t` is nul-terminated.
    unsafe { SetWindowTextW(hwnd, t.as_ptr()) };
}

pub fn set_focus(hwnd: Hwnd) {
    // SAFETY: a live window of this thread.
    unsafe { SetFocus(hwnd) };
}

/// The suggested window rectangle a WM_DPICHANGED carries in its lParam.
pub fn rect_from_lparam(l: isize) -> RECT {
    // SAFETY: for WM_DPICHANGED the lParam is a pointer to a RECT valid during the message.
    unsafe { *(l as *const RECT) }
}

/// Starts moving the window by its caption, as if the person had pressed there.
pub fn begin_window_drag(hwnd: Hwnd) {
    // The move loop follows the physical mouse and only ends when its button comes up: with
    // the button not down (synthetic input, or a press that was already released) it would
    // wait for a release that never comes. VK_LBUTTON is 1.
    if !key_down(1) {
        return;
    }
    // SAFETY: WM_NCLBUTTONDOWN with HTCAPTION (2) starts the system's move loop.
    unsafe {
        ReleaseCapture();
        SendMessageW(hwnd, 0x00A1, 2, 0);
    }
}

/// Dark title bar and the dark default for the window's own controls.
pub fn set_dark_title_bar(hwnd: Hwnd, dark: bool) {
    let v: i32 = i32::from(dark);
    // DWMWA_USE_IMMERSIVE_DARK_MODE is 20 (19 before Windows 10 20H1); an unknown attribute
    // fails harmlessly.
    // SAFETY: a live window; the value is one BOOL.
    unsafe {
        let p = (&v as *const i32).cast::<c_void>();
        if DwmSetWindowAttribute(hwnd, 20, p, 4) != 0 {
            DwmSetWindowAttribute(hwnd, 19, p, 4);
        }
    }
}

pub fn dpi_of(hwnd: Hwnd) -> u32 {
    // SAFETY: a live window.
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 { 96 } else { d }
}

/// The client area in pixels.
pub fn client_size(hwnd: Hwnd) -> (i32, i32) {
    let mut r = RECT::default();
    // SAFETY: a live window; `r` is ours.
    unsafe { GetClientRect(hwnd, &mut r) };
    (r.right - r.left, r.bottom - r.top)
}

pub fn invalidate(hwnd: Hwnd) {
    // SAFETY: a live window; a null rectangle is the whole client area; no erase.
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

/// Runs `f` between BeginPaint and EndPaint.
pub fn paint<R>(hwnd: Hwnd, f: impl FnOnce() -> R) -> R {
    // SAFETY: called while handling WM_PAINT of `hwnd`.
    unsafe {
        let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
        BeginPaint(hwnd, &mut ps);
        let r = f();
        EndPaint(hwnd, &ps);
        r
    }
}

pub fn def_window_proc(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: forwards a message this thread's window procedure received.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

pub fn post_message(hwnd: Hwnd, msg: u32, w: usize, l: isize) {
    // SAFETY: posting to a window handle is safe even when it died.
    unsafe { PostMessageW(hwnd, msg, w, l) };
}

pub fn post_quit(code: i32) {
    // SAFETY: ends the loop of this thread.
    unsafe { PostQuitMessage(code) };
}

/// The message loop: runs until WM_QUIT.
pub fn run_message_loop() {
    // SAFETY: the standard loop; `msg` is ours.
    unsafe {
        let mut msg = std::mem::zeroed::<MSG>();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn set_timer(hwnd: Hwnd, id: usize, ms: u32) {
    // SAFETY: a live window; no callback, the window procedure gets WM_TIMER.
    unsafe { SetTimer(hwnd, id, ms, ptr::null()) };
}

pub fn kill_timer(hwnd: Hwnd, id: usize) {
    // SAFETY: a live window; a missing timer is not an error.
    unsafe { KillTimer(hwnd, id) };
}

pub fn capture(hwnd: Hwnd, on: bool) {
    // SAFETY: the mouse capture of this thread.
    unsafe {
        if on {
            SetCapture(hwnd);
        } else {
            ReleaseCapture();
        }
    }
}

/// Asks for WM_MOUSELEAVE once.
pub fn track_mouse_leave(hwnd: Hwnd) {
    let mut t = TRACKMOUSEEVENT {
        size: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        flags: 0x2, // TME_LEAVE
        track: hwnd,
        hover: 0,
    };
    // SAFETY: `t` is ours.
    unsafe { TrackMouseEvent(&mut t) };
}

/// The system cursor named `id` (IDC_ARROW 32512, IDC_IBEAM 32513, IDC_CROSS 32515,
/// IDC_SIZEALL 32646, IDC_SIZENS 32645, IDC_SIZEWE 32644, IDC_HAND 32649).
pub fn set_system_cursor(id: usize) {
    // SAFETY: loads a shared system cursor.
    unsafe {
        SetCursor(LoadCursorW(0, id));
    }
}

pub fn key_down(vk: i32) -> bool {
    // SAFETY: a plain read of the key state of the message being handled.
    unsafe { GetKeyState(vk) < 0 }
}

/// The text a key press types, with the keyboard state of the message being handled but
/// without Control (so Ctrl+C reports "c"). Empty for keys that type nothing and for dead keys
/// (which are not consumed: the system keeps its state).
pub fn key_text(vk: u32, scan: u32) -> String {
    let mut state = [0_u8; 256];
    let mut buf = [0_u16; 8];
    // SAFETY: `state` has 256 bytes, `buf` 8 units; flag 4 leaves the dead key state alone.
    let n = unsafe {
        if GetKeyboardState(state.as_mut_ptr()) == 0 {
            return String::new();
        }
        state[0x11] = 0;
        state[0xA2] = 0;
        state[0xA3] = 0;
        let layout = GetKeyboardLayout(0);
        ToUnicodeEx(vk, scan, state.as_ptr(), buf.as_mut_ptr(), 8, 0x4, layout)
    };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

/// A screen point as client pixels of `hwnd`.
pub fn screen_to_client(hwnd: Hwnd, x: i32, y: i32) -> (i32, i32) {
    let mut p = POINT { x, y };
    // SAFETY: a live window; `p` is ours.
    unsafe { ScreenToClient(hwnd, &mut p) };
    (p.x, p.y)
}

/// Shows a message with an OK button, owned by `hwnd` (0 for none).
pub fn message_box(hwnd: Hwnd, title: &str, text: &str) {
    let (t, c) = (wide(text), wide(title));
    // MB_OK | MB_ICONINFORMATION.
    // SAFETY: nul-terminated strings that live through the call.
    unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), 0x40) };
}

// ---------------------------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------------------------

pub type Menu = isize;

pub fn create_menu_bar() -> Menu {
    // SAFETY: creates an empty menu.
    unsafe { CreateMenu() }
}

pub fn create_popup() -> Menu {
    // SAFETY: creates an empty popup menu.
    unsafe { CreatePopupMenu() }
}

/// Appends a command item.
pub fn menu_item(menu: Menu, id: u16, text: &str) {
    let t = wide(text);
    // MF_STRING.
    // SAFETY: `menu` is ours; Windows copies the text.
    unsafe { AppendMenuW(menu, 0x0, usize::from(id), t.as_ptr()) };
}

pub fn menu_separator(menu: Menu) {
    // MF_SEPARATOR.
    // SAFETY: `menu` is ours.
    unsafe { AppendMenuW(menu, 0x800, 0, ptr::null()) };
}

/// Appends `sub` as a submenu titled `text`.
pub fn menu_submenu(menu: Menu, sub: Menu, text: &str) {
    let t = wide(text);
    // MF_POPUP.
    // SAFETY: both menus are ours; the parent owns the submenu from here.
    unsafe { AppendMenuW(menu, 0x10, sub as usize, t.as_ptr()) };
}

pub fn set_menu(hwnd: Hwnd, menu: Menu) {
    // SAFETY: a live window and a menu of ours, which the window owns from here.
    unsafe {
        SetMenu(hwnd, menu);
        DrawMenuBar(hwnd);
    }
}

/// Enables or disables, checks or unchecks, and retitles the item `id`.
pub fn menu_update(menu: Menu, id: u16, enabled: bool, checked: bool, text: &str) {
    let t = wide(text);
    // MF_BYCOMMAND 0, MF_STRING 0, MF_CHECKED 0x8, MF_UNCHECKED 0, MF_GRAYED 0x1,
    // MF_ENABLED 0.
    // SAFETY: `menu` is ours; Windows copies the text.
    unsafe {
        ModifyMenuW(menu, u32::from(id), 0, usize::from(id), t.as_ptr());
        EnableMenuItem(menu, u32::from(id), if enabled { 0 } else { 0x1 });
        CheckMenuItem(menu, u32::from(id), if checked { 0x8 } else { 0 });
    }
}

/// Removes every item of `menu`.
pub fn menu_clear(menu: Menu) {
    // SAFETY: `menu` is ours; MF_BYPOSITION.
    unsafe {
        while GetMenuItemCount(menu) > 0 {
            if DeleteMenu(menu, 0, 0x400) == 0 {
                break;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clipboard
// ---------------------------------------------------------------------------------------------

/// Something to put on the clipboard.
pub enum ClipItem {
    Text(String),
    /// Bytes under a format registered by name ("PNG", "application/pdf").
    Named(&'static str, Vec<u8>),
}

fn global_with(bytes: &[u8]) -> Option<isize> {
    // GMEM_MOVEABLE.
    // SAFETY: allocates, fills and unlocks a block the clipboard then owns.
    unsafe {
        let h = GlobalAlloc(0x2, bytes.len().max(1));
        if h == 0 {
            return None;
        }
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalFree(h);
            return None;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len());
        GlobalUnlock(h);
        Some(h)
    }
}

/// Replaces the clipboard's contents with `items`.
pub fn clipboard_set(hwnd: Hwnd, items: &[ClipItem]) -> bool {
    // SAFETY: the clipboard is opened, emptied, filled and closed here; ownership of each
    // block moves to the system when SetClipboardData succeeds.
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        for item in items {
            let (format, bytes) = match item {
                ClipItem::Text(t) => {
                    let mut b: Vec<u8> = t.encode_utf16().flat_map(u16::to_le_bytes).collect();
                    b.extend_from_slice(&[0, 0]);
                    (13, b)
                }
                ClipItem::Named(name, bytes) => {
                    let n = wide(name);
                    (RegisterClipboardFormatW(n.as_ptr()), bytes.clone())
                }
            };
            if format == 0 {
                continue;
            }
            if let Some(h) = global_with(&bytes)
                && SetClipboardData(format, h) == 0
            {
                GlobalFree(h);
            }
        }
        CloseClipboard();
    }
    true
}

/// The clipboard's text, if it has any.
pub fn clipboard_text(hwnd: Hwnd) -> Option<String> {
    // SAFETY: opens the clipboard, copies the text out of the locked block, closes it.
    unsafe {
        if IsClipboardFormatAvailable(13) == 0 || OpenClipboard(hwnd) == 0 {
            return None;
        }
        let mut text = None;
        let h = GetClipboardData(13);
        if h != 0 {
            let p = GlobalLock(h).cast::<u16>();
            if !p.is_null() {
                let max = GlobalSize(h) / 2;
                let mut n = 0;
                while n < max && *p.add(n) != 0 {
                    n += 1;
                }
                text = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        text
    }
}

// ---------------------------------------------------------------------------------------------
// Dropped files
// ---------------------------------------------------------------------------------------------

pub fn accept_drops(hwnd: Hwnd) {
    // SAFETY: a live window.
    unsafe { DragAcceptFiles(hwnd, 1) };
}

/// The files of a WM_DROPFILES (`hdrop` is its wParam), and the drop point in client pixels.
/// Releases the drop.
pub fn take_dropped_files(hdrop: usize) -> (Vec<PathBuf>, (i32, i32)) {
    use std::os::windows::ffi::OsStringExt;
    let h = hdrop as isize;
    // SAFETY: `h` is the HDROP the message carries; each query fills a buffer we sized from
    // the length it answered first.
    unsafe {
        let n = DragQueryFileW(h, u32::MAX, ptr::null_mut(), 0);
        let mut files = Vec::new();
        for i in 0..n {
            let len = DragQueryFileW(h, i, ptr::null_mut(), 0) as usize;
            let mut buf = vec![0_u16; len + 1];
            let got = DragQueryFileW(h, i, buf.as_mut_ptr(), (len + 1) as u32) as usize;
            files.push(PathBuf::from(std::ffi::OsString::from_wide(
                &buf[..got.min(len)],
            )));
        }
        let mut p = POINT::default();
        DragQueryPoint(h, &mut p);
        DragFinish(h);
        (files, (p.x, p.y))
    }
}

// ---------------------------------------------------------------------------------------------
// Input methods
// ---------------------------------------------------------------------------------------------

/// What the input method of `hwnd` has: the text still being composed with the selected part
/// (in UTF-16 units), and the committed result.
pub fn ime_strings(hwnd: Hwnd, flags: u32) -> (Option<(String, usize, usize)>, Option<String>) {
    // SAFETY: the input context is acquired, read through buffers sized by the first call
    // of each pair, and released.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return (None, None);
        }
        let read = |index: u32| -> Option<String> {
            let bytes = ImmGetCompositionStringW(himc, index, ptr::null_mut(), 0);
            if bytes < 0 {
                return None;
            }
            let mut buf = vec![0_u16; bytes as usize / 2 + 1];
            let got = ImmGetCompositionStringW(himc, index, buf.as_mut_ptr().cast(), bytes as u32);
            if got < 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..got as usize / 2]))
        };
        let comp = if flags & GCS_COMPSTR != 0 {
            let s = read(GCS_COMPSTR).unwrap_or_default();
            let cursor = ImmGetCompositionStringW(himc, GCS_CURSORPOS, ptr::null_mut(), 0);
            let cursor = if cursor < 0 {
                s.encode_utf16().count()
            } else {
                cursor as usize
            };
            Some((s, cursor, cursor))
        } else {
            None
        };
        let result = if flags & GCS_RESULTSTR != 0 {
            read(GCS_RESULTSTR)
        } else {
            None
        };
        ImmReleaseContext(hwnd, himc);
        (comp, result)
    }
}

/// Puts the input method's candidate and composition windows at `(x, y)` (client pixels).
pub fn ime_place(hwnd: Hwnd, x: i32, y: i32) {
    // SAFETY: the input context is acquired and released around two placements.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return;
        }
        let comp = COMPOSITIONFORM {
            style: 0x2, // CFS_POINT
            pos: POINT { x, y },
            area: RECT::default(),
        };
        ImmSetCompositionWindow(himc, &comp);
        let cand = CANDIDATEFORM {
            index: 0,
            style: 0x40, // CFS_CANDIDATEPOS
            pos: POINT { x, y },
            area: RECT::default(),
        };
        ImmSetCandidateWindow(himc, &cand);
        ImmReleaseContext(hwnd, himc);
    }
}

// ---------------------------------------------------------------------------------------------
// Tooltip
// ---------------------------------------------------------------------------------------------

/// A tracking tooltip: shown at a point, hidden on demand.
pub struct Tooltip {
    tip: Hwnd,
    owner: Hwnd,
    text: RefCell<Vec<u16>>,
    shown: Cell<bool>,
}

impl Tooltip {
    pub fn new(owner: Hwnd) -> Option<Tooltip> {
        let class = wide("tooltips_class32");
        // WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP; WS_EX_TOPMOST.
        // SAFETY: creates a tooltip window owned by `owner` and registers one tracking tool.
        unsafe {
            let tip = CreateWindowExW(
                0x8,
                class.as_ptr(),
                ptr::null(),
                0x8000_0000 | 0x2 | 0x1,
                0,
                0,
                0,
                0,
                owner,
                0,
                GetModuleHandleW(ptr::null()),
                ptr::null_mut(),
            );
            if tip == 0 {
                return None;
            }
            let t = Tooltip {
                tip,
                owner,
                text: RefCell::new(wide("")),
                shown: Cell::new(false),
            };
            let mut info = t.info();
            // TTM_ADDTOOLW; TTM_SETMAXTIPWIDTH.
            SendMessageW(tip, WM_USER + 50, 0, &mut info as *mut TOOLINFOW as isize);
            SendMessageW(tip, WM_USER + 24, 0, 400);
            Some(t)
        }
    }

    fn info(&self) -> TOOLINFOW {
        // TTF_TRACK | TTF_ABSOLUTE.
        TOOLINFOW {
            size: std::mem::size_of::<TOOLINFOW>() as u32,
            flags: 0x20 | 0x80,
            hwnd: self.owner,
            id: 1,
            rect: RECT::default(),
            instance: 0,
            text: self.text.borrow_mut().as_mut_ptr(),
            param: 0,
            reserved: ptr::null_mut(),
        }
    }

    /// Shows `text` with its corner at `(x, y)` client pixels of the owner window.
    pub fn show(&self, text: &str, x: i32, y: i32) {
        *self.text.borrow_mut() = wide(text);
        let mut p = POINT { x, y };
        // SAFETY: the tool info points into `self.text`, which lives as long as `self`.
        unsafe {
            ClientToScreen(self.owner, &mut p);
            let mut info = self.info();
            // TTM_UPDATETIPTEXTW; TTM_TRACKPOSITION; TTM_TRACKACTIVATE.
            SendMessageW(
                self.tip,
                WM_USER + 57,
                0,
                &mut info as *mut TOOLINFOW as isize,
            );
            SendMessageW(
                self.tip,
                WM_USER + 18,
                0,
                (((p.y + 20) as u32 & 0xFFFF) << 16 | ((p.x + 12) as u32 & 0xFFFF)) as isize,
            );
            SendMessageW(
                self.tip,
                WM_USER + 17,
                1,
                &mut info as *mut TOOLINFOW as isize,
            );
        }
        self.shown.set(true);
    }

    pub fn hide(&self) {
        if !self.shown.replace(false) {
            return;
        }
        // SAFETY: as in `show`.
        unsafe {
            let mut info = self.info();
            SendMessageW(
                self.tip,
                WM_USER + 17,
                0,
                &mut info as *mut TOOLINFOW as isize,
            );
        }
    }
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        // SAFETY: the tooltip window is ours; it dies with its owner anyway.
        unsafe { DestroyWindow(self.tip) };
    }
}

// ---------------------------------------------------------------------------------------------
// File dialogs
// ---------------------------------------------------------------------------------------------

const FOS_OVERWRITEPROMPT: u32 = 0x2;
const FOS_NOCHANGEDIR: u32 = 0x8;
const FOS_ALLOWMULTISELECT: u32 = 0x200;
const FOS_PATHMUSTEXIST: u32 = 0x800;
const FOS_FILEMUSTEXIST: u32 = 0x1000;
const FOS_FORCEFILESYSTEM: u32 = 0x40;

fn shell_item_path(item: *mut c_void) -> Option<PathBuf> {
    let mut name: *mut u16 = ptr::null_mut();
    // SAFETY: IShellItem::GetDisplayName (slot 5) with SIGDN_FILESYSPATH answers a
    // CoTaskMem string that is freed here.
    unsafe {
        let hr = vcall!(
            item,
            5,
            fn(u32, *mut *mut u16) -> i32,
            0x8005_8000,
            &mut name
        );
        if failed(hr) || name.is_null() {
            return None;
        }
        let s = from_wide_ptr(name);
        CoTaskMemFree(name.cast());
        Some(PathBuf::from(s))
    }
}

fn folder_item(dir: &Path) -> Option<Com> {
    let w = wide_path(dir);
    let mut out = ptr::null_mut();
    // SAFETY: the path is a nul-terminated UTF-16 string; `out` receives an IShellItem.
    let hr = unsafe {
        SHCreateItemFromParsingName(w.as_ptr(), ptr::null_mut(), &IID_ISHELL_ITEM, &mut out)
    };
    if failed(hr) { None } else { Com::new(out) }
}

fn make_dialog(save: bool) -> Option<Com> {
    init_com();
    let clsid = if save {
        &CLSID_FILE_SAVE_DIALOG
    } else {
        &CLSID_FILE_OPEN_DIALOG
    };
    let mut out = ptr::null_mut();
    // SAFETY: CLSCTX_INPROC_SERVER; asks for IFileDialog, which both dialogs implement.
    let hr = unsafe { CoCreateInstance(clsid, ptr::null_mut(), 0x1, &IID_IFILE_DIALOG, &mut out) };
    if failed(hr) { None } else { Com::new(out) }
}

fn set_dialog_options(dlg: &Com, add: u32) {
    // SAFETY: IFileDialog::GetOptions (slot 10) and SetOptions (slot 9).
    unsafe {
        let mut opts = 0_u32;
        vcall!(dlg.get(), 10, fn(*mut u32) -> i32, &mut opts);
        vcall!(
            dlg.get(),
            9,
            fn(u32) -> i32,
            opts | add | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR
        );
    }
}

fn set_types(dlg: &Com, types: &[(String, String)]) {
    if types.is_empty() {
        return;
    }
    let names: Vec<Vec<u16>> = types.iter().map(|(n, _)| wide(n)).collect();
    let specs: Vec<Vec<u16>> = types.iter().map(|(_, s)| wide(s)).collect();
    let raw: Vec<FilterSpec> = names
        .iter()
        .zip(&specs)
        .map(|(n, s)| FilterSpec {
            name: n.as_ptr(),
            spec: s.as_ptr(),
        })
        .collect();
    // SAFETY: IFileDialog::SetFileTypes (slot 4) copies the specs; SetFileTypeIndex (slot 5)
    // is one based.
    unsafe {
        vcall!(
            dlg.get(),
            4,
            fn(u32, *const FilterSpec) -> i32,
            raw.len() as u32,
            raw.as_ptr()
        );
        vcall!(dlg.get(), 5, fn(u32) -> i32, 1);
    }
}

/// The open dialog: the files chosen (one, or several when `multiple`), none when cancelled.
/// `types` are (name, pattern) pairs such as ("Origin projects", "*.opj;*.opju").
pub fn open_dialog(
    owner: Hwnd,
    title: &str,
    types: &[(String, String)],
    multiple: bool,
) -> Vec<PathBuf> {
    let Some(dlg) = make_dialog(false) else {
        return Vec::new();
    };
    set_dialog_options(
        &dlg,
        FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | if multiple { FOS_ALLOWMULTISELECT } else { 0 },
    );
    set_types(&dlg, types);
    let t = wide(title);
    let mut files = Vec::new();
    // SAFETY: IFileDialog::SetTitle (17), Show (3); IFileOpenDialog::GetResults (27) answers an
    // IShellItemArray with GetCount (7) and GetItemAt (8); every object is released.
    unsafe {
        vcall!(dlg.get(), 17, fn(*const u16) -> i32, t.as_ptr());
        if failed(vcall!(dlg.get(), 3, fn(isize) -> i32, owner)) {
            return files;
        }
        let mut array = ptr::null_mut();
        if failed(vcall!(
            dlg.get(),
            27,
            fn(*mut *mut c_void) -> i32,
            &mut array
        )) {
            return files;
        }
        let Some(array) = Com::new(array) else {
            return files;
        };
        let mut n = 0_u32;
        vcall!(array.get(), 7, fn(*mut u32) -> i32, &mut n);
        for i in 0..n {
            let mut item = ptr::null_mut();
            if !failed(vcall!(
                array.get(),
                8,
                fn(u32, *mut *mut c_void) -> i32,
                i,
                &mut item
            )) && let Some(item) = Com::new(item)
                && let Some(p) = shell_item_path(item.get())
            {
                files.push(p);
            }
        }
    }
    files
}

/// The save dialog for a file ending in `extension` (no dot), starting in `directory` with
/// `name`; the path chosen, none when cancelled.
pub fn save_dialog(
    owner: Hwnd,
    directory: Option<&Path>,
    name: &str,
    extension: &str,
) -> Option<PathBuf> {
    let dlg = make_dialog(true)?;
    set_dialog_options(&dlg, FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
    set_types(
        &dlg,
        &[(
            format!("{} files", extension.to_uppercase()),
            format!("*.{extension}"),
        )],
    );
    let n = wide(name);
    let e = wide(extension);
    let folder = directory.and_then(folder_item);
    // SAFETY: IFileDialog::SetFolder (12), SetFileName (15), SetDefaultExtension (22), Show
    // (3), GetResult (20).
    unsafe {
        if let Some(f) = &folder {
            vcall!(dlg.get(), 12, fn(*mut c_void) -> i32, f.get());
        }
        vcall!(dlg.get(), 15, fn(*const u16) -> i32, n.as_ptr());
        vcall!(dlg.get(), 22, fn(*const u16) -> i32, e.as_ptr());
        if failed(vcall!(dlg.get(), 3, fn(isize) -> i32, owner)) {
            return None;
        }
        let mut item = ptr::null_mut();
        if failed(vcall!(
            dlg.get(),
            20,
            fn(*mut *mut c_void) -> i32,
            &mut item
        )) {
            return None;
        }
        let item = Com::new(item)?;
        shell_item_path(item.get())
    }
}

// ---------------------------------------------------------------------------------------------
// Text: DirectWrite
// ---------------------------------------------------------------------------------------------

type FormatKey = (String, u32, bool, u32);

thread_local! {
    static FORMATS: ManuallyDrop<RefCell<HashMap<FormatKey, Com>>> = ManuallyDrop::new(RefCell::new(HashMap::new()));
    static FAMILIES: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
}

/// Whether the system has a font family called `name`.
pub fn font_exists(name: &str) -> bool {
    if let Some(known) = FAMILIES.with(|f| f.borrow().get(name).copied()) {
        return known;
    }
    let found = (|| -> Result<bool, Error> {
        let factory = dwrite_factory()?;
        let n = wide(name);
        // SAFETY: IDWriteFactory::GetSystemFontCollection (slot 3) answers a collection,
        // whose FindFamilyName (slot 5) fills an index and a BOOL.
        unsafe {
            let mut coll = ptr::null_mut();
            if failed(vcall!(
                factory,
                3,
                fn(*mut *mut c_void, i32) -> i32,
                &mut coll,
                0
            )) {
                return Ok(false);
            }
            let Some(coll) = Com::new(coll) else {
                return Ok(false);
            };
            let (mut index, mut exists) = (0_u32, 0_i32);
            let hr = vcall!(
                coll.get(),
                5,
                fn(*const u16, *mut u32, *mut i32) -> i32,
                n.as_ptr(),
                &mut index,
                &mut exists
            );
            Ok(!failed(hr) && exists != 0)
        }
    })()
    .unwrap_or(false);
    FAMILIES.with(|f| f.borrow_mut().insert(name.to_string(), found));
    found
}

/// A font as DirectWrite takes it.
#[derive(Clone, Copy, Debug)]
pub struct FontSpec<'a> {
    pub family: &'a str,
    /// In points (device independent pixels).
    pub size: f64,
    /// 400 regular, 600 semibold, 700 bold.
    pub weight: u32,
    pub italic: bool,
    pub underline: bool,
}

/// One run of text laid out on one line: its measures and the object that draws it.
#[derive(Clone)]
pub struct TextLayout {
    com: Com,
    /// Advance width, trailing spaces included.
    pub width: f64,
    /// Baseline to the top of the line, positive.
    pub ascent: f64,
    /// Baseline to the bottom of the line, positive.
    pub descent: f64,
}

fn text_format(spec: &FontSpec<'_>) -> Result<*mut c_void, Error> {
    let key: FormatKey = (
        spec.family.to_string(),
        spec.weight,
        spec.italic,
        (spec.size as f32).to_bits(),
    );
    if let Some(f) = FORMATS.with(|c| c.borrow().get(&key).map(Com::get)) {
        return Ok(f);
    }
    let factory = dwrite_factory()?;
    let name = wide(spec.family);
    let locale = wide("en-us");
    let mut out = ptr::null_mut();
    // SAFETY: IDWriteFactory::CreateTextFormat (slot 15); DWRITE_FONT_STYLE_ITALIC 2, NORMAL 0;
    // DWRITE_FONT_STRETCH_NORMAL 5. SetWordWrapping (slot 5 of the format): NO_WRAP is 1.
    let format = unsafe {
        let hr = vcall!(
            factory,
            15,
            fn(*const u16, *mut c_void, u32, u32, u32, f32, *const u16, *mut *mut c_void) -> i32,
            name.as_ptr(),
            ptr::null_mut(),
            spec.weight,
            if spec.italic { 2 } else { 0 },
            5,
            spec.size as f32,
            locale.as_ptr(),
            &mut out
        );
        if failed(hr) {
            return Err(Error::Platform("CreateTextFormat"));
        }
        let f = Com::new(out).ok_or(Error::Platform("CreateTextFormat"))?;
        vcall!(f.get(), 5, fn(u32) -> i32, 1);
        f
    };
    let p = format.get();
    FORMATS.with(|c| c.borrow_mut().insert(key, format));
    Ok(p)
}

/// Lays out `text` in one line in `spec`'s font.
pub fn text_layout(spec: &FontSpec<'_>, text: &str) -> Result<TextLayout, Error> {
    let factory = dwrite_factory()?;
    let format = text_format(spec)?;
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let w: Vec<u16> = clean.encode_utf16().collect();
    let mut out = ptr::null_mut();
    // SAFETY: IDWriteFactory::CreateTextLayout (slot 18) with a UTF-16 string that lives through
    // the call; the layout's SetUnderline (slot 36), GetLineMetrics (59) and GetMetrics (60) fill
    // structures of ours.
    unsafe {
        let hr = vcall!(
            factory,
            18,
            fn(*const u16, u32, *mut c_void, f32, f32, *mut *mut c_void) -> i32,
            w.as_ptr(),
            w.len() as u32,
            format,
            1.0e6,
            1.0e6,
            &mut out
        );
        if failed(hr) {
            return Err(Error::Platform("CreateTextLayout"));
        }
        let com = Com::new(out).ok_or(Error::Platform("CreateTextLayout"))?;
        if spec.underline && !w.is_empty() {
            vcall!(
                com.get(),
                36,
                fn(i32, DWriteTextRange) -> i32,
                1,
                DWriteTextRange {
                    start: 0,
                    length: w.len() as u32
                }
            );
        }
        let mut m = DWriteTextMetrics::default();
        if failed(vcall!(
            com.get(),
            60,
            fn(*mut DWriteTextMetrics) -> i32,
            &mut m
        )) {
            return Err(Error::Platform("GetMetrics"));
        }
        let mut line = DWriteLineMetrics::default();
        let mut count = 0_u32;
        let hr = vcall!(
            com.get(),
            59,
            fn(*mut DWriteLineMetrics, u32, *mut u32) -> i32,
            &mut line,
            1,
            &mut count
        );
        // An empty string answers one line too; if not, fall back to the font's size.
        let (ascent, descent) = if failed(hr) && count == 0 && line.height == 0.0 {
            (0.8 * spec.size, 0.2 * spec.size)
        } else {
            (
                f64::from(line.baseline),
                f64::from((line.height - line.baseline).max(0.0)),
            )
        };
        Ok(TextLayout {
            com,
            width: f64::from(m.width_with_trailing),
            ascent,
            descent,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Pictures: WIC
// ---------------------------------------------------------------------------------------------

/// A raster file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Png,
    Tiff,
}

/// A bitmap in memory, 8 bits per channel BGRA with premultiplied alpha, that Direct2D draws
/// into and WIC encodes.
pub struct WicBitmap {
    com: Com,
    pub width: usize,
    pub height: usize,
}

impl WicBitmap {
    pub fn new(width: usize, height: usize) -> Result<WicBitmap, Error> {
        let f = wic_factory()?;
        let mut out = ptr::null_mut();
        // SAFETY: IWICImagingFactory::CreateBitmap (slot 17), WICBitmapCacheOnDemand 1.
        let hr = unsafe {
            vcall!(
                f,
                17,
                fn(u32, u32, *const GUID, u32, *mut *mut c_void) -> i32,
                width as u32,
                height as u32,
                &PIXEL_PBGRA,
                1,
                &mut out
            )
        };
        if failed(hr) {
            return Err(Error::Platform("CreateBitmap"));
        }
        Ok(WicBitmap {
            com: Com::new(out).ok_or(Error::Platform("CreateBitmap"))?,
            width,
            height,
        })
    }

    /// The pixels as BGRA rows from the top, premultiplied.
    fn bgra(&self) -> Result<Vec<u8>, Error> {
        let rect = WicRect {
            x: 0,
            y: 0,
            width: self.width as i32,
            height: self.height as i32,
        };
        let mut lock = ptr::null_mut();
        // SAFETY: IWICBitmap::Lock (slot 8, WICBitmapLockRead 1); IWICBitmapLock::GetStride
        // (4) and GetDataPointer (5) describe a buffer that lives until the lock is released;
        // rows are copied before that.
        unsafe {
            if failed(vcall!(
                self.com.get(),
                8,
                fn(*const WicRect, u32, *mut *mut c_void) -> i32,
                &rect,
                1,
                &mut lock
            )) {
                return Err(Error::Platform("IWICBitmap::Lock"));
            }
            let lock = Com::new(lock).ok_or(Error::Platform("IWICBitmap::Lock"))?;
            let (mut stride, mut size, mut data) = (0_u32, 0_u32, ptr::null_mut::<u8>());
            vcall!(lock.get(), 4, fn(*mut u32) -> i32, &mut stride);
            vcall!(
                lock.get(),
                5,
                fn(*mut u32, *mut *mut u8) -> i32,
                &mut size,
                &mut data
            );
            let row = self.width * 4;
            if data.is_null()
                || (stride as usize) < row
                || (size as usize) < stride as usize * (self.height - 1) + row
            {
                return Err(Error::Platform("IWICBitmapLock::GetDataPointer"));
            }
            let mut out = Vec::with_capacity(row * self.height);
            for y in 0..self.height {
                out.extend_from_slice(std::slice::from_raw_parts(
                    data.add(y * stride as usize),
                    row,
                ));
            }
            Ok(out)
        }
    }

    /// The pixels as RGBA rows from the top, alpha premultiplied.
    pub fn pixels(&self) -> Result<Vec<u8>, Error> {
        let mut px = self.bgra()?;
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        Ok(px)
    }

    /// A PNG or TIFF file of the pixels that records `dpi` when given.
    pub fn encode(&self, container: Container, dpi: Option<f64>) -> Result<Vec<u8>, Error> {
        let mut px = self.bgra()?;
        // The file formats hold straight alpha.
        for p in px.chunks_exact_mut(4) {
            let a = u32::from(p[3]);
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let f = wic_factory()?;
        let guid = match container {
            Container::Png => &CONTAINER_PNG,
            Container::Tiff => &CONTAINER_TIFF,
        };
        let stride = (self.width * 4) as u32;
        // SAFETY: CreateStreamOnHGlobal makes a growing memory stream; IWICImagingFactory::
        // CreateEncoder (slot 8); IWICBitmapEncoder Initialize (3), CreateNewFrame (10), Commit
        // (11); IWICBitmapFrameEncode Initialize (3), SetSize (4), SetResolution (5),
        // SetPixelFormat (6), WritePixels (10), Commit (12); IStream Seek (5) and Read (3).
        // Every object is released by its Com.
        unsafe {
            let mut stream = ptr::null_mut();
            if failed(CreateStreamOnHGlobal(0, 1, &mut stream)) {
                return Err(Error::Platform("CreateStreamOnHGlobal"));
            }
            let stream = Com::new(stream).ok_or(Error::Platform("CreateStreamOnHGlobal"))?;
            let mut enc = ptr::null_mut();
            if failed(vcall!(
                f,
                8,
                fn(*const GUID, *const GUID, *mut *mut c_void) -> i32,
                guid,
                ptr::null(),
                &mut enc
            )) {
                return Err(Error::Platform("CreateEncoder"));
            }
            let enc = Com::new(enc).ok_or(Error::Platform("CreateEncoder"))?;
            // WICBitmapEncoderNoCache is 2.
            if failed(vcall!(
                enc.get(),
                3,
                fn(*mut c_void, u32) -> i32,
                stream.get(),
                2
            )) {
                return Err(Error::Platform("IWICBitmapEncoder::Initialize"));
            }
            let (mut frame, mut props) = (ptr::null_mut(), ptr::null_mut());
            if failed(vcall!(
                enc.get(),
                10,
                fn(*mut *mut c_void, *mut *mut c_void) -> i32,
                &mut frame,
                &mut props
            )) {
                return Err(Error::Platform("CreateNewFrame"));
            }
            let frame = Com::new(frame).ok_or(Error::Platform("CreateNewFrame"))?;
            let _props = Com::new(props);
            let mut format = PIXEL_BGRA;
            let ok = !failed(vcall!(
                frame.get(),
                3,
                fn(*mut c_void) -> i32,
                ptr::null_mut()
            )) && !failed(vcall!(
                frame.get(),
                4,
                fn(u32, u32) -> i32,
                self.width as u32,
                self.height as u32
            )) && !failed(vcall!(frame.get(), 6, fn(*mut GUID) -> i32, &mut format));
            if !ok {
                return Err(Error::Platform("IWICBitmapFrameEncode"));
            }
            if let Some(d) = dpi {
                vcall!(frame.get(), 5, fn(f64, f64) -> i32, d, d);
            }
            // The encoder may ask for another pixel format; only BGRA is written here.
            let same = format.d1 == PIXEL_BGRA.d1
                && format.d2 == PIXEL_BGRA.d2
                && format.d3 == PIXEL_BGRA.d3
                && format.d4 == PIXEL_BGRA.d4;
            if !same {
                return Err(Error::Platform("encoder does not take 32 bit BGRA"));
            }
            if failed(vcall!(
                frame.get(),
                10,
                fn(u32, u32, u32, *mut u8) -> i32,
                self.height as u32,
                stride,
                px.len() as u32,
                px.as_mut_ptr()
            )) || failed(vcall!(frame.get(), 12, fn() -> i32))
                || failed(vcall!(enc.get(), 11, fn() -> i32))
            {
                return Err(Error::Platform("encoding the pixels"));
            }
            // Seek to the end for the size, back to the start, read it all.
            let mut size = 0_u64;
            if failed(vcall!(
                stream.get(),
                5,
                fn(i64, u32, *mut u64) -> i32,
                0,
                2,
                &mut size
            )) || failed(vcall!(
                stream.get(),
                5,
                fn(i64, u32, *mut u64) -> i32,
                0,
                0,
                ptr::null_mut()
            )) {
                return Err(Error::Platform("IStream::Seek"));
            }
            let mut file = vec![0_u8; size as usize];
            let mut read = 0_u32;
            if failed(vcall!(
                stream.get(),
                3,
                fn(*mut c_void, u32, *mut u32) -> i32,
                file.as_mut_ptr().cast(),
                file.len() as u32,
                &mut read
            )) || read as usize != file.len()
            {
                return Err(Error::Platform("IStream::Read"));
            }
            Ok(file)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing: Direct2D
// ---------------------------------------------------------------------------------------------

/// A picture Direct2D keeps for one target.
#[derive(Clone)]
pub struct Image(Com);

/// How a frame ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    /// The device was lost: make the target again and redraw.
    RecreateTarget,
    Failed,
}

#[derive(Clone, Copy)]
enum Push {
    Clip,
}

#[derive(Clone, Copy)]
struct M([f64; 6]);

impl M {
    const IDENTITY: M = M([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    fn translate(self, x: f64, y: f64) -> M {
        let [a, b, c, d, e, f] = self.0;
        M([a, b, c, d, e + a * x + c * y, f + b * x + d * y])
    }
    fn scale(self, x: f64, y: f64) -> M {
        let [a, b, c, d, e, f] = self.0;
        M([a * x, b * x, c * y, d * y, e, f])
    }
    fn rotate(self, r: f64) -> M {
        let [a, b, c, d, e, f] = self.0;
        let (s, k) = r.sin_cos();
        M([
            a * k + c * s,
            b * k + d * s,
            -a * s + c * k,
            -b * s + d * k,
            e,
            f,
        ])
    }
    fn raw(self) -> Matrix3x2 {
        let [a, b, c, d, e, f] = self.0;
        Matrix3x2 {
            m11: a as f32,
            m12: b as f32,
            m21: c as f32,
            m22: d as f32,
            dx: e as f32,
            dy: f as f32,
        }
    }
}

struct GState {
    m: M,
    saves: Vec<(M, usize)>,
    pushes: Vec<Push>,
}

type StrokeKey = (u32, u32, Vec<u32>);

thread_local! {
    static STROKES: ManuallyDrop<RefCell<HashMap<StrokeKey, Com>>> = ManuallyDrop::new(RefCell::new(HashMap::new()));
}

/// A Direct2D render target with a drawing state that can be saved and restored, as a
/// CoreGraphics context can. Scene points are the target's device independent pixels.
pub struct Target {
    rt: Com,
    brush: Com,
    state: RefCell<GState>,
    is_window: bool,
}

fn color_f(c: Color) -> ColorF {
    ColorF {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0,
    }
}

fn rect_f(r: Rect) -> RectF {
    RectF {
        left: r.x as f32,
        top: r.y as f32,
        right: (r.x + r.width) as f32,
        bottom: (r.y + r.height) as f32,
    }
}

fn p2f(p: Point) -> P2F {
    P2F {
        x: p.x as f32,
        y: p.y as f32,
    }
}

impl Target {
    fn from_rt(rt: *mut c_void, is_window: bool) -> Result<Target, Error> {
        let rt = Com::new(rt).ok_or(Error::Platform("render target"))?;
        let mut brush = ptr::null_mut();
        let black = color_f(Color::BLACK);
        // SAFETY: ID2D1RenderTarget::CreateSolidColorBrush (slot 8); SetTextAntialiasMode
        // (slot 34): D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE is 2, so text looks the same on every
        // machine and over any background.
        unsafe {
            if failed(vcall!(
                rt.get(),
                8,
                fn(*const ColorF, *const c_void, *mut *mut c_void) -> i32,
                &black,
                ptr::null(),
                &mut brush
            )) {
                return Err(Error::Platform("CreateSolidColorBrush"));
            }
            vcall!(rt.get(), 34, fn(u32) -> i32, 2);
        }
        Ok(Target {
            rt,
            brush: Com::new(brush).ok_or(Error::Platform("CreateSolidColorBrush"))?,
            state: RefCell::new(GState {
                m: M::IDENTITY,
                saves: Vec::new(),
                pushes: Vec::new(),
            }),
            is_window,
        })
    }

    /// A target that draws into `bitmap` at `scale` pixels per point.
    pub fn for_bitmap(bitmap: &WicBitmap, scale: f64) -> Result<Target, Error> {
        let factory = d2d_factory()?;
        let props = RenderTargetProperties {
            kind: 0,
            // DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED.
            pixel_format: PixelFormat {
                format: 87,
                alpha_mode: 1,
            },
            dpi_x: (96.0 * scale) as f32,
            dpi_y: (96.0 * scale) as f32,
            usage: 0,
            min_level: 0,
        };
        let mut rt = ptr::null_mut();
        // SAFETY: ID2D1Factory::CreateWicBitmapRenderTarget (slot 13).
        let hr = unsafe {
            vcall!(
                factory,
                13,
                fn(*mut c_void, *const RenderTargetProperties, *mut *mut c_void) -> i32,
                bitmap.com.get(),
                &props,
                &mut rt
            )
        };
        if failed(hr) {
            return Err(Error::Platform("CreateWicBitmapRenderTarget"));
        }
        Target::from_rt(rt, false)
    }

    /// A target that draws into the client area of `hwnd` (`width` by `height` pixels) at
    /// `dpi`.
    pub fn for_window(hwnd: Hwnd, width: u32, height: u32, dpi: u32) -> Result<Target, Error> {
        let factory = d2d_factory()?;
        let props = RenderTargetProperties {
            kind: 0,
            pixel_format: PixelFormat {
                format: 0,
                alpha_mode: 0,
            },
            dpi_x: dpi as f32,
            dpi_y: dpi as f32,
            usage: 0,
            min_level: 0,
        };
        let hwnd_props = HwndRenderTargetProperties {
            hwnd,
            pixel_size: SizeU {
                width: width.max(1),
                height: height.max(1),
            },
            present_options: 0,
        };
        let mut rt = ptr::null_mut();
        // SAFETY: ID2D1Factory::CreateHwndRenderTarget (slot 14).
        let hr = unsafe {
            vcall!(
                factory,
                14,
                fn(
                    *const RenderTargetProperties,
                    *const HwndRenderTargetProperties,
                    *mut *mut c_void,
                ) -> i32,
                &props,
                &hwnd_props,
                &mut rt
            )
        };
        if failed(hr) {
            return Err(Error::Platform("CreateHwndRenderTarget"));
        }
        Target::from_rt(rt, true)
    }

    /// Resizes a window target to `width` by `height` pixels.
    pub fn resize(&self, width: u32, height: u32) {
        if !self.is_window {
            return;
        }
        let size = SizeU {
            width: width.max(1),
            height: height.max(1),
        };
        // SAFETY: ID2D1HwndRenderTarget::Resize (slot 58).
        unsafe { vcall!(self.rt.get(), 58, fn(*const SizeU) -> i32, &size) };
    }

    /// Changes the density of a window target (the window moved to another display).
    pub fn set_dpi(&self, dpi: u32) {
        // SAFETY: ID2D1RenderTarget::SetDpi (slot 51).
        unsafe {
            vcall!(
                self.rt.get(),
                51,
                fn(f32, f32) -> i32,
                dpi as f32,
                dpi as f32
            )
        };
    }

    /// Pixels per point of the target.
    pub fn device_scale(&self) -> f64 {
        let (mut x, mut y) = (96.0_f32, 96.0_f32);
        // SAFETY: ID2D1RenderTarget::GetDpi (slot 52).
        unsafe {
            vcall!(
                self.rt.get(),
                52,
                fn(*mut f32, *mut f32) -> i32,
                &mut x,
                &mut y
            )
        };
        f64::from(x) / 96.0
    }

    pub fn begin(&self) {
        let mut s = self.state.borrow_mut();
        s.m = M::IDENTITY;
        s.saves.clear();
        s.pushes.clear();
        // SAFETY: ID2D1RenderTarget::BeginDraw (slot 48), SetTransform (30), SetAntialiasMode
        // (32, PER_PRIMITIVE 0).
        unsafe {
            vcall!(self.rt.get(), 48, fn() -> i32);
            vcall!(
                self.rt.get(),
                30,
                fn(*const Matrix3x2) -> i32,
                &Matrix3x2::IDENTITY
            );
            vcall!(self.rt.get(), 32, fn(u32) -> i32, 0);
        }
    }

    /// Ends the frame: closes what a scene left open and presents.
    pub fn end(&self) -> End {
        let pushes: Vec<Push> = {
            let mut s = self.state.borrow_mut();
            s.saves.clear();
            std::mem::take(&mut s.pushes)
        };
        for p in pushes.into_iter().rev() {
            self.pop(p);
        }
        // SAFETY: ID2D1RenderTarget::EndDraw (slot 49) with no tags.
        let hr = unsafe {
            vcall!(
                self.rt.get(),
                49,
                fn(*mut u64, *mut u64) -> i32,
                ptr::null_mut(),
                ptr::null_mut()
            )
        };
        // D2DERR_RECREATE_TARGET.
        if hr == 0x8899_000C_u32 as i32 {
            End::RecreateTarget
        } else if failed(hr) {
            End::Failed
        } else {
            End::Done
        }
    }

    pub fn clear(&self, c: Color) {
        let c = color_f(c);
        // SAFETY: ID2D1RenderTarget::Clear (slot 47).
        unsafe { vcall!(self.rt.get(), 47, fn(*const ColorF) -> i32, &c) };
    }

    fn apply(&self) {
        let m = self.state.borrow().m.raw();
        // SAFETY: ID2D1RenderTarget::SetTransform (slot 30).
        unsafe { vcall!(self.rt.get(), 30, fn(*const Matrix3x2) -> i32, &m) };
    }

    fn pop(&self, p: Push) {
        // SAFETY: PopAxisAlignedClip (slot 46) undoes our own push.
        unsafe {
            match p {
                Push::Clip => vcall!(self.rt.get(), 46, fn() -> i32),
            };
        }
    }

    pub fn save(&self) {
        let mut s = self.state.borrow_mut();
        let (m, n) = (s.m, s.pushes.len());
        s.saves.push((m, n));
    }

    /// Undoes everything since the matching [`Target::save`]: the transform, clips and layers.
    pub fn restore(&self) {
        let popped: Vec<Push> = {
            let mut s = self.state.borrow_mut();
            let Some((m, n)) = s.saves.pop() else {
                return;
            };
            s.m = m;
            s.pushes.split_off(n)
        };
        for p in popped.into_iter().rev() {
            self.pop(p);
        }
        self.apply();
    }

    pub fn translate(&self, x: f64, y: f64) {
        let mut s = self.state.borrow_mut();
        s.m = s.m.translate(x, y);
        drop(s);
        self.apply();
    }

    pub fn scale(&self, x: f64, y: f64) {
        let mut s = self.state.borrow_mut();
        s.m = s.m.scale(x, y);
        drop(s);
        self.apply();
    }

    pub fn rotate(&self, radians: f64) {
        let mut s = self.state.borrow_mut();
        s.m = s.m.rotate(radians);
        drop(s);
        self.apply();
    }

    /// Clips to `r` until the matching restore.
    pub fn clip_rect(&self, r: Rect) {
        let r = rect_f(r);
        // SAFETY: ID2D1RenderTarget::PushAxisAlignedClip (slot 45), D2D1_ANTIALIAS_MODE_ALIASED 1.
        unsafe { vcall!(self.rt.get(), 45, fn(*const RectF, u32) -> i32, &r, 1) };
        self.state.borrow_mut().pushes.push(Push::Clip);
    }

    pub fn fill_rect(&self, r: Rect, c: Color) {
        self.set_color(c);
        let r = rect_f(r);
        // SAFETY: ID2D1RenderTarget::FillRectangle (slot 17).
        unsafe {
            vcall!(
                self.rt.get(),
                17,
                fn(*const RectF, *mut c_void) -> i32,
                &r,
                self.brush.get()
            )
        };
    }

    fn set_color(&self, c: Color) {
        let c = color_f(c);
        // SAFETY: ID2D1SolidColorBrush::SetColor (slot 8).
        unsafe { vcall!(self.brush.get(), 8, fn(*const ColorF) -> i32, &c) };
    }

    fn geometry(&self, commands: &[PathCommand]) -> Result<Option<Com>, Error> {
        let factory = d2d_factory()?;
        // SAFETY: ID2D1Factory::CreatePathGeometry (slot 10), ID2D1PathGeometry::Open (slot 17);
        // the sink: SetFillMode (3, WINDING 1), BeginFigure (5, FILLED 0), AddLine (10),
        // AddBezier (11), EndFigure (8, OPEN 0 or CLOSED 1), Close (9).
        unsafe {
            let mut geo = ptr::null_mut();
            if failed(vcall!(factory, 10, fn(*mut *mut c_void) -> i32, &mut geo)) {
                return Err(Error::Platform("CreatePathGeometry"));
            }
            let geo = Com::new(geo).ok_or(Error::Platform("CreatePathGeometry"))?;
            let mut sink = ptr::null_mut();
            if failed(vcall!(
                geo.get(),
                17,
                fn(*mut *mut c_void) -> i32,
                &mut sink
            )) {
                return Err(Error::Platform("ID2D1PathGeometry::Open"));
            }
            let sink = Com::new(sink).ok_or(Error::Platform("ID2D1PathGeometry::Open"))?;
            let s = sink.get();
            vcall!(s, 3, fn(u32) -> i32, 1);
            let mut open = false;
            let mut figures = 0;
            let mut start: Option<P2F> = None;
            for c in commands {
                match *c {
                    PathCommand::MoveTo(p) => {
                        if open {
                            vcall!(s, 8, fn(u32) -> i32, 0);
                        }
                        vcall!(s, 5, fn(P2F, u32) -> i32, p2f(p), 0);
                        open = true;
                        figures += 1;
                        start = Some(p2f(p));
                    }
                    PathCommand::LineTo(p) => {
                        if !open {
                            let at = start.unwrap_or_else(|| p2f(p));
                            vcall!(s, 5, fn(P2F, u32) -> i32, at, 0);
                            open = true;
                            figures += 1;
                            start = Some(at);
                        }
                        vcall!(s, 10, fn(P2F) -> i32, p2f(p));
                    }
                    PathCommand::CubicTo(a, b, p) => {
                        if !open {
                            let at = start.unwrap_or_else(|| p2f(a));
                            vcall!(s, 5, fn(P2F, u32) -> i32, at, 0);
                            open = true;
                            figures += 1;
                            start = Some(at);
                        }
                        let seg = BezierSegment {
                            p1: p2f(a),
                            p2: p2f(b),
                            p3: p2f(p),
                        };
                        vcall!(s, 11, fn(*const BezierSegment) -> i32, &seg);
                    }
                    PathCommand::Close => {
                        if open {
                            vcall!(s, 8, fn(u32) -> i32, 1);
                            open = false;
                        }
                    }
                }
            }
            if open {
                vcall!(s, 8, fn(u32) -> i32, 0);
            }
            let hr = vcall!(s, 9, fn() -> i32);
            if failed(hr) {
                return Err(Error::Platform("ID2D1GeometrySink::Close"));
            }
            Ok((figures > 0).then_some(geo))
        }
    }

    /// Fills `commands` (nonzero winding) with `c`.
    pub fn fill_path(&self, commands: &[PathCommand], c: Color) -> Result<(), Error> {
        let Some(geo) = self.geometry(commands)? else {
            return Ok(());
        };
        self.set_color(c);
        // SAFETY: ID2D1RenderTarget::FillGeometry (slot 23), no opacity brush.
        unsafe {
            vcall!(
                self.rt.get(),
                23,
                fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
                geo.get(),
                self.brush.get(),
                ptr::null_mut()
            )
        };
        Ok(())
    }

    /// Strokes `commands` with `s`.
    pub fn stroke_path(&self, commands: &[PathCommand], s: &Stroke) -> Result<(), Error> {
        let Some(geo) = self.geometry(commands)? else {
            return Ok(());
        };
        let style = stroke_style(s)?;
        self.set_color(s.color);
        // SAFETY: ID2D1RenderTarget::DrawGeometry (slot 22).
        unsafe {
            vcall!(
                self.rt.get(),
                22,
                fn(*mut c_void, *mut c_void, f32, *mut c_void) -> i32,
                geo.get(),
                self.brush.get(),
                s.width as f32,
                style.get()
            )
        };
        Ok(())
    }

    /// Draws a laid out run with its baseline origin at `(x, y + ascent)`: `(x, y)` is the top
    /// left of the line.
    pub fn draw_text(&self, layout: &TextLayout, x: f64, y: f64, c: Color) {
        self.set_color(c);
        // SAFETY: ID2D1RenderTarget::DrawTextLayout (slot 28), D2D1_DRAW_TEXT_OPTIONS_NO_SNAP 1,
        // so a glyph sits where its position says, at any scale.
        unsafe {
            vcall!(
                self.rt.get(),
                28,
                fn(P2F, *mut c_void, *mut c_void, u32) -> i32,
                P2F {
                    x: x as f32,
                    y: y as f32
                },
                layout.com.get(),
                self.brush.get(),
                1
            )
        };
    }

    /// A picture of `width` by `height` pixels of straight RGBA.
    pub fn image_from_rgba(
        &self,
        width: usize,
        height: usize,
        rgba: &[u8],
    ) -> Result<Image, Error> {
        if rgba.len() != width * height * 4 || width == 0 || height == 0 {
            return Err(Error::Platform("picture size"));
        }
        let mut px = Vec::with_capacity(rgba.len());
        for p in rgba.chunks_exact(4) {
            let a = u32::from(p[3]);
            let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
            px.extend_from_slice(&[m(p[2]), m(p[1]), m(p[0]), p[3]]);
        }
        let props = BitmapProperties {
            pixel_format: PixelFormat {
                format: 87,
                alpha_mode: 1,
            },
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut out = ptr::null_mut();
        // SAFETY: ID2D1RenderTarget::CreateBitmap (slot 4); the data is copied.
        let hr = unsafe {
            vcall!(
                self.rt.get(),
                4,
                fn(SizeU, *const c_void, u32, *const BitmapProperties, *mut *mut c_void) -> i32,
                SizeU {
                    width: width as u32,
                    height: height as u32
                },
                px.as_ptr().cast(),
                (width * 4) as u32,
                &props,
                &mut out
            )
        };
        if failed(hr) {
            return Err(Error::Platform("CreateBitmap"));
        }
        Ok(Image(Com::new(out).ok_or(Error::Platform("CreateBitmap"))?))
    }

    /// Draws `image` stretched over `r`.
    pub fn draw_image(&self, image: &Image, r: Rect) {
        let r = rect_f(r);
        // SAFETY: ID2D1RenderTarget::DrawBitmap (slot 26), opacity 1, D2D1_BITMAP_INTERPOLATION_
        // MODE_LINEAR 1, the whole bitmap as source.
        unsafe {
            vcall!(
                self.rt.get(),
                26,
                fn(*mut c_void, *const RectF, f32, u32, *const RectF) -> i32,
                image.0.get(),
                &r,
                1.0,
                1,
                ptr::null()
            )
        };
    }

    /// A target that draws into a bitmap of `pixels` pixels covering `size` points, to be kept
    /// as an [`Image`] afterwards.
    pub fn compatible(&self, pixels: (u32, u32), size: (f64, f64)) -> Result<Target, Error> {
        let dips = SizeF {
            width: size.0 as f32,
            height: size.1 as f32,
        };
        let px = SizeU {
            width: pixels.0,
            height: pixels.1,
        };
        let mut out = ptr::null_mut();
        // SAFETY: ID2D1RenderTarget::CreateCompatibleRenderTarget (slot 12), no format,
        // D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE.
        let hr = unsafe {
            vcall!(
                self.rt.get(),
                12,
                fn(*const SizeF, *const SizeU, *const PixelFormat, u32, *mut *mut c_void) -> i32,
                &dips,
                &px,
                ptr::null(),
                0,
                &mut out
            )
        };
        if failed(hr) {
            return Err(Error::Platform("CreateCompatibleRenderTarget"));
        }
        Target::from_rt(out, false)
    }

    /// The picture a [`Target::compatible`] target drew (after its `end`).
    pub fn kept_image(&self) -> Result<Image, Error> {
        let mut out = ptr::null_mut();
        // SAFETY: ID2D1BitmapRenderTarget::GetBitmap (slot 57).
        let hr = unsafe { vcall!(self.rt.get(), 57, fn(*mut *mut c_void) -> i32, &mut out) };
        if failed(hr) {
            return Err(Error::Platform("GetBitmap"));
        }
        Ok(Image(Com::new(out).ok_or(Error::Platform("GetBitmap"))?))
    }
}

fn stroke_style(s: &Stroke) -> Result<Com, Error> {
    let cap = match s.cap {
        LineCap::Butt => 0,
        LineCap::Square => 1,
        LineCap::Round => 2,
    };
    let join = match s.join {
        LineJoin::Miter => 0,
        LineJoin::Bevel => 1,
        LineJoin::Round => 2,
    };
    // Direct2D measures dashes in stroke widths; the scene in points.
    let mut dashes: Vec<f32> = if s.width > 0.0 && s.dash.iter().all(|d| d.is_finite() && *d >= 0.0)
    {
        s.dash.iter().map(|&d| (d / s.width) as f32).collect()
    } else {
        Vec::new()
    };
    if dashes.iter().all(|d| *d == 0.0) {
        dashes.clear();
    }
    if dashes.len() % 2 == 1 {
        dashes.extend_from_within(..);
    }
    let key: StrokeKey = (cap, join, dashes.iter().map(|d| d.to_bits()).collect());
    if let Some(c) = STROKES.with(|c| c.borrow().get(&key).cloned()) {
        return Ok(c);
    }
    let factory = d2d_factory()?;
    let props = StrokeStyleProperties {
        start_cap: cap,
        end_cap: cap,
        dash_cap: cap,
        line_join: join,
        miter_limit: 10.0,
        // D2D1_DASH_STYLE_SOLID 0, CUSTOM 5.
        dash_style: if dashes.is_empty() { 0 } else { 5 },
        dash_offset: 0.0,
    };
    let mut out = ptr::null_mut();
    // SAFETY: ID2D1Factory::CreateStrokeStyle (slot 11); the dashes are copied.
    let hr = unsafe {
        vcall!(
            factory,
            11,
            fn(*const StrokeStyleProperties, *const f32, u32, *mut *mut c_void) -> i32,
            &props,
            if dashes.is_empty() {
                ptr::null()
            } else {
                dashes.as_ptr()
            },
            dashes.len() as u32,
            &mut out
        )
    };
    if failed(hr) {
        return Err(Error::Platform("CreateStrokeStyle"));
    }
    let com = Com::new(out).ok_or(Error::Platform("CreateStrokeStyle"))?;
    STROKES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 256 {
            c.clear();
        }
        c.insert(key, com.clone());
    });
    Ok(com)
}

// ---------------------------------------------------------------------------------------------
// Glyph outlines through GDI (for the PDF)
// ---------------------------------------------------------------------------------------------

/// The outline of `ch` in `face` as GDI's native format (TTPOLYGONHEADER and TTPOLYCURVE
/// records, in font units of an em of `em`), with the glyph's advance in the same units.
/// `None` when the font has no such glyph.
pub fn glyph_outline(
    face: &str,
    bold: bool,
    italic: bool,
    ch: char,
    em: i32,
) -> Option<(Vec<u8>, i32)> {
    let face_w = wide(face);
    // SAFETY: a memory device context and a font created and deleted here; GetGlyphOutlineW
    // is asked for the size first, then fills a buffer of exactly that size. GGO_NATIVE (2) |
    // GGO_UNHINTED (0x100). The identity matrix is 1.0 in 16.16 fixed point.
    unsafe {
        let dc = CreateCompatibleDC(0);
        if dc == 0 {
            return None;
        }
        let font = CreateFontW(
            -em,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            u32::from(italic),
            0,
            0,
            1, // DEFAULT_CHARSET
            0,
            0,
            4, // ANTIALIASED_QUALITY
            0,
            face_w.as_ptr(),
        );
        let old = SelectObject(dc, font);
        let one = FIXED { fract: 0, value: 1 };
        let zero = FIXED { fract: 0, value: 0 };
        let mat = MAT2 {
            m11: one,
            m12: FIXED { fract: 0, value: 0 },
            m21: zero,
            m22: FIXED { fract: 0, value: 1 },
        };
        let mut gm = std::mem::zeroed::<GLYPHMETRICS>();
        let size = GetGlyphOutlineW(dc, ch as u32, 0x102, &mut gm, 0, ptr::null_mut(), &mat);
        let result = if size == u32::MAX {
            None
        } else {
            let mut buf = vec![0_u8; size as usize];
            if size == 0 {
                Some((buf, i32::from(gm.cell_inc_x)))
            } else {
                let got = GetGlyphOutlineW(
                    dc,
                    ch as u32,
                    0x102,
                    &mut gm,
                    size,
                    buf.as_mut_ptr().cast(),
                    &mat,
                );
                (got != u32::MAX).then_some((buf, i32::from(gm.cell_inc_x)))
            }
        };
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
        result
    }
}

// ---------------------------------------------------------------------------------------------
// The live-window self test: synthetic messages and what the window shows on screen
// ---------------------------------------------------------------------------------------------

/// Sends a message to `hwnd` and returns once its window procedure has handled it.
pub fn send_message(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: a live window of this thread; the caller's lParam is a value or a pointer that
    // lives through the call.
    unsafe { SendMessageW(hwnd, msg, w, l) }
}

/// Paints the window now if part of it is invalid.
pub fn update_window(hwnd: Hwnd) {
    // SAFETY: a live window of this thread.
    unsafe { UpdateWindow(hwnd) };
}

pub fn is_maximized(hwnd: Hwnd) -> bool {
    // SAFETY: a live window.
    unsafe { IsZoomed(hwnd) != 0 }
}

/// A client point in pixels as screen pixels.
pub fn client_to_screen(hwnd: Hwnd, x: i32, y: i32) -> (i32, i32) {
    let mut p = POINT { x, y };
    // SAFETY: a live window; `p` is ours.
    unsafe { ClientToScreen(hwnd, &mut p) };
    (p.x, p.y)
}

/// Sends WM_DPICHANGED for `dpi` the way the system does, with a suggested window rectangle
/// that gives a client area of `width` by `height` pixels, where the window is.
pub fn send_dpi_changed(hwnd: Hwnd, dpi: u32, width: i32, height: i32) {
    // SAFETY: a live window; both rectangles are ours and live through the call, which is
    // what the lParam of WM_DPICHANGED points at.
    unsafe {
        let mut at = RECT::default();
        GetWindowRect(hwnd, &mut at);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // The frame and the menu bar are still drawn at the density the system gave the window
        // (the system did not change it, we only say so): the rectangle must fit that.
        AdjustWindowRectExForDpi(
            &mut r,
            WS_OVERLAPPEDWINDOW,
            1,
            0,
            GetDpiForWindow(hwnd).max(96),
        );
        let suggested = RECT {
            left: at.left,
            top: at.top,
            right: at.left + (r.right - r.left),
            bottom: at.top + (r.bottom - r.top),
        };
        let w = (((dpi & 0xFFFF) << 16) | (dpi & 0xFFFF)) as usize;
        SendMessageW(hwnd, WM_DPICHANGED, w, (&raw const suggested) as isize);
    }
}

/// A picture of a window's client area: 4 bytes a pixel (B, G, R, unused), rows from the top.
pub struct Capture {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

/// The client area of `hwnd` as the system shows it. With `from_screen` the pixels are copied
/// off the screen (what a person would see, including what covers the window); otherwise the
/// window is asked to print itself with PW_RENDERFULLCONTENT, which takes what the desktop
/// compositor holds for it, Direct2D's output included, wherever the window is.
pub fn capture_client(hwnd: Hwnd, from_screen: bool) -> Option<Capture> {
    let (cw, ch) = client_size(hwnd);
    if cw <= 0 || ch <= 0 {
        return None;
    }
    let (ox, oy) = client_to_screen(hwnd, 0, 0);
    let mut wr = RECT::default();
    // SAFETY: a live window; `wr` is ours.
    unsafe { GetWindowRect(hwnd, &mut wr) };
    let (sw, sh) = if from_screen {
        (cw, ch)
    } else {
        (wr.right - wr.left, wr.bottom - wr.top)
    };
    let (x0, y0) = if from_screen {
        (0, 0)
    } else {
        (ox - wr.left, oy - wr.top)
    };
    if sw <= 0 || sh <= 0 || x0 < 0 || y0 < 0 || x0 + cw > sw || y0 + ch > sh {
        return None;
    }
    let info = BITMAPINFO {
        size: 40,
        width: sw,
        // Negative: rows from the top.
        height: -sh,
        planes: 1,
        bit_count: 32,
        compression: 0,
        size_image: 0,
        x_pels_per_meter: 0,
        y_pels_per_meter: 0,
        colors_used: 0,
        colors_important: 0,
        palette: [0],
    };
    let mut out = None;
    // SAFETY: a screen DC, a memory DC and a DIB section made here and released here; the
    // section's memory is `sw * sh * 4` bytes and is only read between the drawing and
    // DeleteObject, after GdiFlush has finished the drawing.
    unsafe {
        let screen = GetDC(0);
        let mem = CreateCompatibleDC(screen);
        let mut bits: *mut c_void = ptr::null_mut();
        let bmp = CreateDIBSection(screen, &info, 0, &mut bits, 0, 0);
        if screen != 0 && mem != 0 && bmp != 0 && !bits.is_null() {
            let old = SelectObject(mem, bmp);
            let ok = if from_screen {
                // SRCCOPY | CAPTUREBLT.
                BitBlt(mem, 0, 0, cw, ch, screen, ox, oy, 0x00CC_0020 | 0x4000_0000) != 0
            } else {
                // PW_RENDERFULLCONTENT.
                PrintWindow(hwnd, mem, 0x2) != 0
            };
            GdiFlush();
            if ok {
                let all =
                    std::slice::from_raw_parts(bits.cast::<u8>(), sw as usize * sh as usize * 4);
                let mut px = Vec::with_capacity(cw as usize * ch as usize * 4);
                for y in 0..ch as usize {
                    let start = ((y0 as usize + y) * sw as usize + x0 as usize) * 4;
                    px.extend_from_slice(&all[start..start + cw as usize * 4]);
                }
                out = Some(Capture {
                    width: cw as usize,
                    height: ch as usize,
                    bgra: px,
                });
            }
            SelectObject(mem, old);
        }
        if bmp != 0 {
            DeleteObject(bmp);
        }
        if mem != 0 {
            DeleteDC(mem);
        }
        if screen != 0 {
            ReleaseDC(0, screen);
        }
    }
    out
}
