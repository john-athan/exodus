//! Hand-written bindings to the Objective-C runtime, AppKit, CoreGraphics, CoreText,
//! CoreFoundation and ImageIO. This is the only module of the workspace with `unsafe`. Everything
//! it exports is a safe function or type; each unsafe block says why it holds.

#![allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::upper_case_acronyms
)]

use crate::Error;
use crate::app::{Appearance, Event, Modifiers, MouseButton, Size};
use ordinate_scene::{Color, LineCap, LineJoin, Point, Rect};
use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

// ---------------------------------------------------------------------------------------------
// Raw declarations
// ---------------------------------------------------------------------------------------------

type Id = *mut c_void;
type Class = *mut c_void;
type Sel = *mut c_void;
type Imp = unsafe extern "C" fn();
type EvFn = extern "C" fn(Id, Sel, Id);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGAffineTransform {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

/// Stands in for C structs and constants we only take the address of.
#[repr(C)]
struct Opaque([u8; 0]);

fn cg_rect(r: Rect) -> CGRect {
    CGRect {
        origin: CGPoint { x: r.x, y: r.y },
        size: CGSize {
            width: r.width,
            height: r.height,
        },
    }
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    fn objc_registerClassPair(class: Class);
    fn class_addMethod(class: Class, sel: Sel, imp: Imp, types: *const c_char) -> bool;
}

// Linked so the classes exist at run time; `objc_getClass` finds them by name.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        len: isize,
        encoding: u32,
        is_external: bool,
    ) -> *const c_void;
    fn CFDictionaryCreate(
        alloc: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFAttributedStringCreate(
        alloc: *const c_void,
        string: *const c_void,
        attributes: *const c_void,
    ) -> *const c_void;
    fn CFDataCreateMutable(alloc: *const c_void, capacity: isize) -> *mut c_void;
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    static kCFTypeDictionaryKeyCallBacks: Opaque;
    static kCFTypeDictionaryValueCallBacks: Opaque;
    static kCFBooleanTrue: *const c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: *const c_void;
    fn CGColorSpaceCreateWithName(name: *const c_void) -> *const c_void;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *const c_void,
        bitmap_info: u32,
    ) -> *mut c_void;
    fn CGBitmapContextGetData(ctx: *mut c_void) -> *mut c_void;
    fn CGBitmapContextGetBytesPerRow(ctx: *mut c_void) -> usize;
    fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *const c_void;
    fn CGContextSaveGState(ctx: *mut c_void);
    fn CGContextRestoreGState(ctx: *mut c_void);
    fn CGContextTranslateCTM(ctx: *mut c_void, tx: f64, ty: f64);
    fn CGContextScaleCTM(ctx: *mut c_void, sx: f64, sy: f64);
    fn CGContextRotateCTM(ctx: *mut c_void, angle: f64);
    fn CGContextBeginPath(ctx: *mut c_void);
    fn CGContextMoveToPoint(ctx: *mut c_void, x: f64, y: f64);
    fn CGContextAddLineToPoint(ctx: *mut c_void, x: f64, y: f64);
    fn CGContextAddCurveToPoint(
        ctx: *mut c_void,
        c1x: f64,
        c1y: f64,
        c2x: f64,
        c2y: f64,
        x: f64,
        y: f64,
    );
    fn CGContextClosePath(ctx: *mut c_void);
    fn CGContextStrokePath(ctx: *mut c_void);
    fn CGContextFillPath(ctx: *mut c_void);
    fn CGContextSetLineWidth(ctx: *mut c_void, width: f64);
    fn CGContextSetLineCap(ctx: *mut c_void, cap: i32);
    fn CGContextSetLineJoin(ctx: *mut c_void, join: i32);
    fn CGContextSetLineDash(ctx: *mut c_void, phase: f64, lengths: *const f64, count: usize);
    fn CGContextSetRGBFillColor(ctx: *mut c_void, r: f64, g: f64, b: f64, a: f64);
    fn CGContextSetRGBStrokeColor(ctx: *mut c_void, r: f64, g: f64, b: f64, a: f64);
    fn CGContextClipToRect(ctx: *mut c_void, rect: CGRect);
    fn CGContextFillRect(ctx: *mut c_void, rect: CGRect);
    fn CGContextSetTextMatrix(ctx: *mut c_void, t: CGAffineTransform);
    fn CGContextSetTextPosition(ctx: *mut c_void, x: f64, y: f64);
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    static kCTFontAttributeName: *const c_void;
    static kCTForegroundColorFromContextAttributeName: *const c_void;
    fn CTFontCreateWithName(name: *const c_void, size: f64, matrix: *const c_void)
    -> *const c_void;
    fn CTFontCreateUIFontForLanguage(
        ui_type: u32,
        size: f64,
        language: *const c_void,
    ) -> *const c_void;
    fn CTFontCreateCopyWithSymbolicTraits(
        font: *const c_void,
        size: f64,
        matrix: *const c_void,
        value: u32,
        mask: u32,
    ) -> *const c_void;
    fn CTFontGetUnderlinePosition(font: *const c_void) -> f64;
    fn CTFontGetUnderlineThickness(font: *const c_void) -> f64;
    fn CTLineCreateWithAttributedString(string: *const c_void) -> *const c_void;
    fn CTLineGetTypographicBounds(
        line: *const c_void,
        ascent: *mut f64,
        descent: *mut f64,
        leading: *mut f64,
    ) -> f64;
    fn CTLineDraw(line: *const c_void, ctx: *mut c_void);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        uti: *const c_void,
        count: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(dest: *mut c_void, image: *const c_void, props: *const c_void);
    fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
}

const kCFStringEncodingUTF8: u32 = 0x0800_0100;
const kCTFontUIFontSystem: u32 = 2;
const kCTFontUIFontUserFixedPitch: u32 = 1;
const kCTFontItalicTrait: u32 = 1;
/// NSFontWeightRegular and NSFontWeightSemibold.
const WEIGHT_REGULAR: f64 = 0.0;
const WEIGHT_SEMIBOLD: f64 = 0.3;
const kCGImageAlphaPremultipliedLast: u32 = 1;

// ---------------------------------------------------------------------------------------------
// Owned CoreFoundation objects
// ---------------------------------------------------------------------------------------------

/// A CoreFoundation-family object (CF, CG, CT) that is released on drop.
struct Cf(NonNull<c_void>);

impl Cf {
    /// Takes ownership of a pointer returned by a `Create` or `Copy` function.
    fn own(ptr: *const c_void, what: &'static str) -> Result<Cf, Error> {
        NonNull::new(ptr.cast_mut())
            .map(Cf)
            .ok_or(Error::Platform(what))
    }

    fn ptr(&self) -> *const c_void {
        self.0.as_ptr()
    }

    fn mut_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: we own one retain count on this object and `self` is never used again.
        unsafe { CFRelease(self.0.as_ptr()) }
    }
}

fn cf_string(s: &str) -> Result<Cf, Error> {
    // SAFETY: the pointer and length describe the live `s`; the bytes are copied.
    let p = unsafe {
        CFStringCreateWithBytes(
            ptr::null(),
            s.as_ptr(),
            s.len() as isize,
            kCFStringEncodingUTF8,
            false,
        )
    };
    Cf::own(p, "CFStringCreateWithBytes")
}

// ---------------------------------------------------------------------------------------------
// Drawing context
// ---------------------------------------------------------------------------------------------

/// A CGContext that something else owns, borrowed for `'a`. Every method is a plain CoreGraphics
/// call on it.
pub struct Context<'a> {
    raw: *mut c_void,
    _owner: PhantomData<&'a ()>,
}

impl Context<'_> {
    fn borrowed<'a>(raw: *mut c_void) -> Context<'a> {
        Context {
            raw,
            _owner: PhantomData,
        }
    }

    pub fn save(&self) {
        // SAFETY (all methods below): `raw` is a live CGContext for the lifetime of `self`, and
        // the arguments are plain numbers.
        unsafe { CGContextSaveGState(self.raw) }
    }
    pub fn restore(&self) {
        unsafe { CGContextRestoreGState(self.raw) }
    }
    pub fn translate(&self, x: f64, y: f64) {
        unsafe { CGContextTranslateCTM(self.raw, x, y) }
    }
    pub fn scale(&self, x: f64, y: f64) {
        unsafe { CGContextScaleCTM(self.raw, x, y) }
    }
    pub fn rotate(&self, radians: f64) {
        unsafe { CGContextRotateCTM(self.raw, radians) }
    }
    pub fn begin_path(&self) {
        unsafe { CGContextBeginPath(self.raw) }
    }
    pub fn move_to(&self, p: Point) {
        unsafe { CGContextMoveToPoint(self.raw, p.x, p.y) }
    }
    pub fn line_to(&self, p: Point) {
        unsafe { CGContextAddLineToPoint(self.raw, p.x, p.y) }
    }
    pub fn curve_to(&self, c1: Point, c2: Point, end: Point) {
        unsafe { CGContextAddCurveToPoint(self.raw, c1.x, c1.y, c2.x, c2.y, end.x, end.y) }
    }
    pub fn close_path(&self) {
        unsafe { CGContextClosePath(self.raw) }
    }
    pub fn stroke_path(&self) {
        unsafe { CGContextStrokePath(self.raw) }
    }
    pub fn fill_path(&self) {
        unsafe { CGContextFillPath(self.raw) }
    }
    pub fn set_line_width(&self, w: f64) {
        unsafe { CGContextSetLineWidth(self.raw, w) }
    }
    pub fn set_line_cap(&self, cap: LineCap) {
        let v = match cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            LineCap::Square => 2,
        };
        unsafe { CGContextSetLineCap(self.raw, v) }
    }
    pub fn set_line_join(&self, join: LineJoin) {
        let v = match join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
        };
        unsafe { CGContextSetLineJoin(self.raw, v) }
    }
    /// An empty slice, or one that cannot make a dash pattern, gives a solid line.
    pub fn set_dash(&self, dash: &[f64]) {
        let usable = !dash.is_empty()
            && dash.iter().all(|d| d.is_finite() && *d >= 0.0)
            && dash.iter().sum::<f64>() > 0.0;
        if usable {
            // SAFETY: the pointer and count describe `dash`, which CoreGraphics copies.
            unsafe { CGContextSetLineDash(self.raw, 0.0, dash.as_ptr(), dash.len()) }
        } else {
            // SAFETY: a null pattern with count 0 is the documented way to clear dashing.
            unsafe { CGContextSetLineDash(self.raw, 0.0, ptr::null(), 0) }
        }
    }
    pub fn set_fill(&self, c: Color) {
        let (r, g, b, a) = unit(c);
        unsafe { CGContextSetRGBFillColor(self.raw, r, g, b, a) }
    }
    pub fn set_stroke(&self, c: Color) {
        let (r, g, b, a) = unit(c);
        unsafe { CGContextSetRGBStrokeColor(self.raw, r, g, b, a) }
    }
    pub fn clip_rect(&self, r: Rect) {
        unsafe { CGContextClipToRect(self.raw, cg_rect(r)) }
    }
    pub fn fill_rect(&self, r: Rect) {
        unsafe { CGContextFillRect(self.raw, cg_rect(r)) }
    }
    /// Makes CoreText draw upright in a context whose y axis points down.
    pub fn set_text_flip(&self) {
        let t = CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        unsafe { CGContextSetTextMatrix(self.raw, t) }
    }
    pub fn set_text_position(&self, x: f64, y: f64) {
        unsafe { CGContextSetTextPosition(self.raw, x, y) }
    }
}

fn unit(c: Color) -> (f64, f64, f64, f64) {
    (
        f64::from(c.r) / 255.0,
        f64::from(c.g) / 255.0,
        f64::from(c.b) / 255.0,
        f64::from(c.a) / 255.0,
    )
}

// ---------------------------------------------------------------------------------------------
// Offscreen bitmap
// ---------------------------------------------------------------------------------------------

/// An RGBA, 8 bits per channel, premultiplied, sRGB bitmap context that CoreGraphics allocates.
pub struct Bitmap {
    ctx: Cf,
    pub width: usize,
    pub height: usize,
}

impl Bitmap {
    pub fn new(width: usize, height: usize) -> Result<Bitmap, Error> {
        // SAFETY: the name is a constant CFString that CoreGraphics provides.
        let space = Cf::own(
            unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) },
            "CGColorSpaceCreateWithName",
        )?;
        // SAFETY: a null data pointer asks CoreGraphics to allocate and own the pixels; the
        // colour space is live for the call and retained by the context.
        let ctx = Cf::own(
            unsafe {
                CGBitmapContextCreate(
                    ptr::null_mut(),
                    width,
                    height,
                    8,
                    0,
                    space.ptr(),
                    kCGImageAlphaPremultipliedLast,
                )
            },
            "CGBitmapContextCreate",
        )?;
        Ok(Bitmap { ctx, width, height })
    }

    pub fn context(&self) -> Context<'_> {
        Context::borrowed(self.ctx.mut_ptr())
    }

    /// The pixels as tightly packed rows, top row first, 4 bytes per pixel.
    pub fn pixels(&self) -> Result<Vec<u8>, Error> {
        // SAFETY: `ctx` is a live bitmap context that owns its pixel memory.
        let (data, stride) = unsafe {
            (
                CGBitmapContextGetData(self.ctx.mut_ptr()),
                CGBitmapContextGetBytesPerRow(self.ctx.mut_ptr()),
            )
        };
        if data.is_null() {
            return Err(Error::Platform("CGBitmapContextGetData"));
        }
        // SAFETY: the context owns `stride * height` bytes at `data`, alive while `self` is,
        // and nothing writes to it during this copy.
        let all = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), stride * self.height) };
        let row = self.width * 4;
        let mut out = Vec::with_capacity(row * self.height);
        for y in 0..self.height {
            out.extend_from_slice(&all[y * stride..y * stride + row]);
        }
        Ok(out)
    }

    pub fn png(&self) -> Result<Vec<u8>, Error> {
        // SAFETY: `ctx` is live; the call returns a new image that shares or copies the pixels.
        let image = Cf::own(
            unsafe { CGBitmapContextCreateImage(self.ctx.mut_ptr()) },
            "CGBitmapContextCreateImage",
        )?;
        // SAFETY: a mutable CFData with default allocator and unlimited capacity.
        let data = Cf::own(
            unsafe { CFDataCreateMutable(ptr::null(), 0) }.cast_const(),
            "CFDataCreateMutable",
        )?;
        let uti = cf_string("public.png")?;
        // SAFETY: all three objects are live; the destination retains `data`.
        let dest = Cf::own(
            unsafe {
                CGImageDestinationCreateWithData(data.mut_ptr(), uti.ptr(), 1, ptr::null())
                    .cast_const()
            },
            "CGImageDestinationCreateWithData",
        )?;
        // SAFETY: `dest` and `image` are live; Finalize completes the single image.
        let ok = unsafe {
            CGImageDestinationAddImage(dest.mut_ptr(), image.ptr(), ptr::null());
            CGImageDestinationFinalize(dest.mut_ptr())
        };
        if !ok {
            return Err(Error::Platform("CGImageDestinationFinalize"));
        }
        // SAFETY: `data` is live; the slice is copied before `data` can drop.
        let bytes = unsafe {
            let len = CFDataGetLength(data.ptr()).max(0) as usize;
            std::slice::from_raw_parts(CFDataGetBytePtr(data.ptr()), len).to_vec()
        };
        Ok(bytes)
    }
}

// ---------------------------------------------------------------------------------------------
// Fonts and text lines
// ---------------------------------------------------------------------------------------------

pub struct Font(Cf);

impl Clone for Font {
    fn clone(&self) -> Font {
        // SAFETY: the font is live; the extra retain count is owned by the new `Cf`.
        let p = unsafe { CFRetain(self.0.ptr()) };
        Font(Cf(
            NonNull::new(p.cast_mut()).expect("CFRetain returns its argument")
        ))
    }
}

/// Which face of the system's interface fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiFace {
    /// The system UI font (SF Pro on current macOS).
    Text,
    /// The system monospaced font (SF Mono), for numbers in grids.
    Mono,
}

impl Font {
    /// `name` is a PostScript name such as `Helvetica-Bold`. CoreText substitutes a default face
    /// for an unknown name, so this fails only when it is out of memory.
    pub fn new(name: &str, size: f64) -> Result<Font, Error> {
        let name = cf_string(name)?;
        // SAFETY: `name` is a live CFString; a null matrix means identity.
        let f = unsafe { CTFontCreateWithName(name.ptr(), size, ptr::null()) };
        Cf::own(f, "CTFontCreateWithName").map(Font)
    }
    /// Offset of the underline's centre from the baseline, negative below it.
    pub fn underline_position(&self) -> f64 {
        // SAFETY (both getters): the font is live and the getters only read it.
        unsafe { CTFontGetUnderlinePosition(self.0.ptr()) }
    }
    pub fn underline_thickness(&self) -> f64 {
        unsafe { CTFontGetUnderlineThickness(self.0.ptr()) }
    }
}

/// One shaped line of text in one font.
pub struct Line {
    line: Cf,
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
}

impl Line {
    pub fn new(font: &Font, text: &str) -> Result<Line, Error> {
        let string = cf_string(text)?;
        // Without the second key CoreText draws in its default black and ignores the fill
        // colour set on the context, so text of any other colour came out black.
        let keys = [
            // SAFETY: constant CFStrings exported by CoreText.
            unsafe { kCTFontAttributeName },
            unsafe { kCTForegroundColorFromContextAttributeName },
        ];
        // SAFETY: a constant CFBoolean exported by CoreFoundation.
        let values = [font.0.ptr(), unsafe { kCFBooleanTrue }];
        // SAFETY: two keys and two values, all live CF objects; the standard callbacks retain
        // them, so the dictionary stays valid after `font` drops.
        let attrs = Cf::own(
            unsafe {
                CFDictionaryCreate(
                    ptr::null(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    keys.len() as isize,
                    (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                    (&raw const kCFTypeDictionaryValueCallBacks).cast(),
                )
            },
            "CFDictionaryCreate",
        )?;
        // SAFETY: both arguments are live; the result retains what it needs.
        let attributed = Cf::own(
            unsafe { CFAttributedStringCreate(ptr::null(), string.ptr(), attrs.ptr()) },
            "CFAttributedStringCreate",
        )?;
        // SAFETY: `attributed` is live.
        let line = Cf::own(
            unsafe { CTLineCreateWithAttributedString(attributed.ptr()) },
            "CTLineCreateWithAttributedString",
        )?;
        let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
        // SAFETY: `line` is live and the three out pointers refer to locals.
        let width = unsafe {
            CTLineGetTypographicBounds(line.ptr(), &mut ascent, &mut descent, &mut leading)
        };
        Ok(Line {
            line,
            width,
            ascent,
            descent,
        })
    }

    /// Draws with the baseline start at the context's text position, in the context's fill colour.
    pub fn draw(&self, ctx: &Context<'_>) {
        // SAFETY: both objects are live.
        unsafe { CTLineDraw(self.line.ptr(), ctx.raw) }
    }
}

// ---------------------------------------------------------------------------------------------
// Objective-C helpers
// ---------------------------------------------------------------------------------------------

fn sel(name_with_nul: &'static str) -> Sel {
    debug_assert!(name_with_nul.ends_with('\0'));
    // SAFETY: the string is nul-terminated (checked above, and every caller passes a literal
    // built with `concat!(.., "\0")`).
    unsafe { sel_registerName(name_with_nul.as_ptr().cast()) }
}

fn class(name_with_nul: &'static str) -> Class {
    debug_assert!(name_with_nul.ends_with('\0'));
    // SAFETY: as in `sel`.
    unsafe { objc_getClass(name_with_nul.as_ptr().cast()) }
}

/// Sends a message with the exact function type for this call, as arm64 requires. Must be used
/// inside an `unsafe` block: the receiver must be a valid object (or nil) that answers the
/// selector with these argument and return types.
macro_rules! msg {
    ($ret:ty, $obj:expr, $name:literal $(, $t:ty => $a:expr)* $(,)?) => {{
        let f = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel $(, $t)*) -> $ret,
        >(objc_msgSend);
        f($obj, sel(concat!($name, "\0")) $(, $a)*)
    }};
}

macro_rules! add_method {
    ($cls:expr, $sel:literal, $types:literal, $f:expr, $ty:ty) => {
        add_method(
            $cls,
            concat!($sel, "\0"),
            // SAFETY: fn pointers of the same size; the runtime calls the function with the
            // arguments its type encoding names, which match `$ty`.
            unsafe { std::mem::transmute::<$ty, Imp>($f) },
            concat!($types, "\0"),
        )
    };
}

fn add_method(cls: Class, name: &'static str, imp: Imp, types: &'static str) {
    // SAFETY: `cls` is a class under construction and `types` is nul-terminated.
    let ok = unsafe { class_addMethod(cls, sel(name), imp, types.as_ptr().cast()) };
    debug_assert!(ok, "class_addMethod failed for {name}");
}

/// Creates a subclass of `superclass`, or returns the one registered earlier under that name.
fn subclass(superclass: &'static str, name: &'static str) -> (Class, bool) {
    let existing = class(name);
    if !existing.is_null() {
        return (existing, false);
    }
    // SAFETY: both names are nul-terminated literals; the superclass exists in AppKit.
    let cls = unsafe { objc_allocateClassPair(class(superclass), name.as_ptr().cast(), 0) };
    (cls, true)
}

fn ns_string(s: Id) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: `s` is an NSString; UTF8String is valid until the autorelease pool drains, and we
    // copy it right away.
    unsafe {
        let p = msg!(*const c_char, s, "UTF8String");
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

impl Font {
    /// The macOS interface font: `systemFontOfSize:weight:` or its monospaced sibling, in
    /// semibold when `bold`, slanted when `italic`. Falls back to
    /// `CTFontCreateUIFontForLanguage` when AppKit gives no font.
    pub fn interface(face: UiFace, size: f64, bold: bool, italic: bool) -> Result<Font, Error> {
        let weight = if bold {
            WEIGHT_SEMIBOLD
        } else {
            WEIGHT_REGULAR
        };
        // SAFETY: NSFont's class methods take a CGFloat size and an NSFontWeight (CGFloat) and
        // return an autoreleased NSFont, which is toll-free bridged to CTFont. The pool drains
        // only after CFRetain gave us our own count.
        let ns = unsafe {
            let pool = msg!(Id, class("NSAutoreleasePool\0"), "new");
            let f = match face {
                UiFace::Text => msg!(
                    Id,
                    class("NSFont\0"),
                    "systemFontOfSize:weight:",
                    f64 => size,
                    f64 => weight
                ),
                UiFace::Mono => msg!(
                    Id,
                    class("NSFont\0"),
                    "monospacedSystemFontOfSize:weight:",
                    f64 => size,
                    f64 => weight
                ),
            };
            let owned = if f.is_null() {
                ptr::null()
            } else {
                CFRetain(f.cast_const())
            };
            msg!((), pool, "drain");
            owned
        };
        let base = match Cf::own(ns, "NSFont systemFontOfSize:weight:") {
            Ok(f) => f,
            Err(_) => {
                let kind = match face {
                    UiFace::Text => kCTFontUIFontSystem,
                    UiFace::Mono => kCTFontUIFontUserFixedPitch,
                };
                // SAFETY: a documented UI font type, a plain size and a null language.
                Cf::own(
                    unsafe { CTFontCreateUIFontForLanguage(kind, size, ptr::null()) },
                    "CTFontCreateUIFontForLanguage",
                )?
            }
        };
        if !italic {
            return Ok(Font(base));
        }
        // SAFETY: `base` is live; the call returns a new font or null when the family has no
        // slanted face, in which case the upright one is kept.
        let slanted = unsafe {
            CTFontCreateCopyWithSymbolicTraits(
                base.ptr(),
                0.0,
                ptr::null(),
                kCTFontItalicTrait,
                kCTFontItalicTrait,
            )
        };
        Ok(Font(
            Cf::own(slanted, "CTFontCreateCopyWithSymbolicTraits").unwrap_or(base),
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------------------------

/// What the window needs from the application; implemented in `lib.rs` on top of `App`.
pub trait Host {
    fn title(&self) -> String;
    fn initial_size(&self) -> Size;
    fn draw(&mut self, ctx: &Context<'_>, size: Size);
    /// Returns whether the window should redraw.
    fn event(&mut self, event: Event) -> bool;
}

struct State {
    host: Box<dyn Host>,
    view: Id,
}

thread_local! {
    /// All AppKit callbacks arrive on the main thread, so the state is thread-local.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn dispatch(event: Event) {
    let view = STATE.with(|s| {
        // A callback that arrives while another one runs (a redraw inside an event, say) is
        // dropped instead of aliasing the host.
        let mut guard = s.try_borrow_mut().ok()?;
        let st = guard.as_mut()?;
        st.host.event(event).then_some(st.view)
    });
    if let Some(v) = view {
        // SAFETY: `v` is our live view; setNeedsDisplay: takes a BOOL.
        unsafe { msg!((), v, "setNeedsDisplay:", bool => true) }
    }
}

fn view_of_state() -> Option<Id> {
    STATE.with(|s| s.try_borrow().ok()?.as_ref().map(|st| st.view))
}

fn view_size(view: Id) -> Size {
    // SAFETY: `view` is an NSView.
    let b = unsafe { msg!(CGRect, view, "bounds") };
    Size {
        width: b.size.width,
        height: b.size.height,
    }
}

fn appearance_of(view: Id) -> Appearance {
    // SAFETY: `view` is an NSView; effectiveAppearance and name return objects or nil.
    let name = unsafe {
        let a = msg!(Id, view, "effectiveAppearance");
        if a.is_null() {
            return Appearance::Light;
        }
        ns_string(msg!(Id, a, "name"))
    };
    if name.contains("Dark") {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

fn mods_of(ev: Id) -> Modifiers {
    // SAFETY: `ev` is an NSEvent.
    let f = unsafe { msg!(usize, ev, "modifierFlags") };
    Modifiers {
        shift: f & (1 << 17) != 0,
        ctrl: f & (1 << 18) != 0,
        alt: f & (1 << 19) != 0,
        cmd: f & (1 << 20) != 0,
    }
}

/// The event's position in scene coordinates (y down) of `view`.
fn pos_of(view: Id, ev: Id) -> Point {
    // SAFETY: `view` is an NSView and `ev` an NSEvent with a window location; a nil view in
    // convertPoint:fromView: means window coordinates.
    unsafe {
        let p = msg!(CGPoint, ev, "locationInWindow");
        let q = msg!(CGPoint, view, "convertPoint:fromView:", CGPoint => p, Id => ptr::null_mut());
        let b = msg!(CGRect, view, "bounds");
        Point {
            x: q.x,
            y: b.size.height - q.y,
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Down,
    Up,
    Drag,
    Move,
}

fn mouse_event(view: Id, ev: Id, kind: Kind, button: MouseButton) {
    let pos = pos_of(view, ev);
    let mods = mods_of(ev);
    let event = match kind {
        Kind::Down => Event::MouseDown {
            pos,
            button,
            mods,
            // SAFETY: `ev` is a mouse NSEvent, which has a click count.
            clicks: unsafe { msg!(isize, ev, "clickCount") }.max(0) as u32,
        },
        Kind::Up => Event::MouseUp { pos, button, mods },
        Kind::Drag => Event::MouseDrag { pos, button, mods },
        Kind::Move => Event::MouseMove { pos, mods },
    };
    dispatch(event);
}

macro_rules! mouse_fn {
    ($name:ident, $kind:expr, $button:expr) => {
        extern "C" fn $name(this: Id, _sel: Sel, ev: Id) {
            mouse_event(this, ev, $kind, $button);
        }
    };
}

mouse_fn!(mouse_down, Kind::Down, MouseButton::Left);
mouse_fn!(mouse_up, Kind::Up, MouseButton::Left);
mouse_fn!(mouse_dragged, Kind::Drag, MouseButton::Left);
mouse_fn!(right_down, Kind::Down, MouseButton::Right);
mouse_fn!(right_up, Kind::Up, MouseButton::Right);
mouse_fn!(right_dragged, Kind::Drag, MouseButton::Right);
mouse_fn!(other_down, Kind::Down, MouseButton::Other);
mouse_fn!(other_up, Kind::Up, MouseButton::Other);
mouse_fn!(other_dragged, Kind::Drag, MouseButton::Other);
mouse_fn!(mouse_moved, Kind::Move, MouseButton::Left);

extern "C" fn scroll_wheel(this: Id, _sel: Sel, ev: Id) {
    // SAFETY: `ev` is a scroll-wheel NSEvent.
    let (dx, dy, precise) = unsafe {
        (
            msg!(f64, ev, "scrollingDeltaX"),
            msg!(f64, ev, "scrollingDeltaY"),
            msg!(bool, ev, "hasPreciseScrollingDeltas"),
        )
    };
    dispatch(Event::Scroll {
        pos: pos_of(this, ev),
        dx,
        dy,
        precise,
        mods: mods_of(ev),
    });
}

extern "C" fn magnify(this: Id, _sel: Sel, ev: Id) {
    // SAFETY: `ev` is a magnify NSEvent.
    let delta = unsafe { msg!(f64, ev, "magnification") };
    dispatch(Event::Magnify {
        pos: pos_of(this, ev),
        delta,
        mods: mods_of(ev),
    });
}

extern "C" fn key_down(_this: Id, _sel: Sel, ev: Id) {
    // SAFETY: `ev` is a key-down NSEvent.
    let (text, key, repeat) = unsafe {
        (
            ns_string(msg!(Id, ev, "characters")),
            msg!(u16, ev, "keyCode"),
            msg!(bool, ev, "isARepeat"),
        )
    };
    dispatch(Event::KeyDown {
        text,
        key,
        mods: mods_of(ev),
        repeat,
    });
}

extern "C" fn yes(_this: Id, _sel: Sel) -> bool {
    true
}

extern "C" fn yes_arg(_this: Id, _sel: Sel, _arg: Id) -> bool {
    true
}

extern "C" fn appearance_changed(this: Id, _sel: Sel) {
    dispatch(Event::AppearanceChanged(appearance_of(this)));
}

extern "C" fn draw_rect(this: Id, _sel: Sel, _dirty: CGRect) {
    let size = view_size(this);
    // SAFETY: inside drawRect: the current NSGraphicsContext is set; its CGContext lives until
    // drawRect: returns, which outlives the borrow below.
    let cg = unsafe {
        let gc = msg!(Id, class("NSGraphicsContext\0"), "currentContext");
        if gc.is_null() {
            return;
        }
        msg!(*mut c_void, gc, "CGContext")
    };
    if cg.is_null() {
        return;
    }
    STATE.with(|s| {
        if let Ok(mut guard) = s.try_borrow_mut()
            && let Some(st) = guard.as_mut()
        {
            st.host.draw(&Context::borrowed(cg), size);
        }
    });
}

extern "C" fn window_did_resize(_this: Id, _sel: Sel, _note: Id) {
    if let Some(view) = view_of_state() {
        dispatch(Event::Resize(view_size(view)));
    }
}

fn make_view_class() -> Class {
    let (cls, fresh) = subclass("NSView\0", "OrdinateView\0");
    if fresh {
        add_method!(
            cls,
            "drawRect:",
            "v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
            draw_rect,
            extern "C" fn(Id, Sel, CGRect)
        );
        add_method!(
            cls,
            "acceptsFirstResponder",
            "B@:",
            yes,
            extern "C" fn(Id, Sel) -> bool
        );
        add_method!(
            cls,
            "acceptsFirstMouse:",
            "B@:@",
            yes_arg,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        add_method!(
            cls,
            "viewDidChangeEffectiveAppearance",
            "v@:",
            appearance_changed,
            extern "C" fn(Id, Sel)
        );
        add_method!(cls, "mouseDown:", "v@:@", mouse_down, EvFn);
        add_method!(cls, "mouseUp:", "v@:@", mouse_up, EvFn);
        add_method!(cls, "mouseDragged:", "v@:@", mouse_dragged, EvFn);
        add_method!(cls, "rightMouseDown:", "v@:@", right_down, EvFn);
        add_method!(cls, "rightMouseUp:", "v@:@", right_up, EvFn);
        add_method!(cls, "rightMouseDragged:", "v@:@", right_dragged, EvFn);
        add_method!(cls, "otherMouseDown:", "v@:@", other_down, EvFn);
        add_method!(cls, "otherMouseUp:", "v@:@", other_up, EvFn);
        add_method!(cls, "otherMouseDragged:", "v@:@", other_dragged, EvFn);
        add_method!(cls, "mouseMoved:", "v@:@", mouse_moved, EvFn);
        add_method!(cls, "scrollWheel:", "v@:@", scroll_wheel, EvFn);
        add_method!(cls, "magnifyWithEvent:", "v@:@", magnify, EvFn);
        add_method!(cls, "keyDown:", "v@:@", key_down, EvFn);
        // SAFETY: the class is fully set up.
        unsafe { objc_registerClassPair(cls) };
    }
    cls
}

fn make_delegate_class() -> Class {
    let (cls, fresh) = subclass("NSObject\0", "OrdinateDelegate\0");
    if fresh {
        add_method!(
            cls,
            "windowDidResize:",
            "v@:@",
            window_did_resize,
            extern "C" fn(Id, Sel, Id)
        );
        add_method!(
            cls,
            "applicationShouldTerminateAfterLastWindowClosed:",
            "B@:@",
            yes_arg,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        // SAFETY: the class is fully set up.
        unsafe { objc_registerClassPair(cls) };
    }
    cls
}

/// The pointer shapes AppKit offers that the application asks for.
pub fn set_cursor(c: crate::app::Cursor) {
    use crate::app::Cursor;
    let name: &'static str = match c {
        Cursor::Arrow => "arrowCursor\0",
        Cursor::PointingHand => "pointingHandCursor\0",
        Cursor::OpenHand => "openHandCursor\0",
        Cursor::ClosedHand => "closedHandCursor\0",
        Cursor::IBeam => "IBeamCursor\0",
        Cursor::ResizeLeftRight => "resizeLeftRightCursor\0",
        Cursor::ResizeUpDown => "resizeUpDownCursor\0",
        Cursor::Crosshair => "crosshairCursor\0",
    };
    // SAFETY: each name is a class method of NSCursor that returns a shared cursor (never
    // nil); `set` takes no arguments. Called on the main thread from an event callback.
    unsafe {
        let f = std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, Sel) -> Id>(
            objc_msgSend,
        );
        let cur = f(class("NSCursor\0"), sel(name));
        if !cur.is_null() {
            msg!((), cur, "set");
        }
    }
}

fn shared_app() -> Id {
    // SAFETY: NSApplication is part of AppKit, which we link.
    unsafe { msg!(Id, class("NSApplication\0"), "sharedApplication") }
}

/// Terminates the process `secs` seconds after the run loop starts. For demos and tests that
/// must not leave a window open.
pub fn quit_after(secs: f64) {
    let app = shared_app();
    // SAFETY: NSApp answers terminate:, and a non-repeating timer retains its target.
    unsafe {
        msg!(
            Id,
            class("NSTimer\0"),
            "scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:",
            f64 => secs,
            Id => app,
            Sel => sel("terminate:\0"),
            Id => ptr::null_mut(),
            bool => false
        );
    }
}

fn make_menu(app: Id, title: &str) -> Result<(), Error> {
    let title = cf_string(&format!("Quit {title}"))?;
    let key = cf_string("q")?;
    // SAFETY: plain AppKit object construction on the main thread; menus retain the items and
    // submenus added to them, so we release our own counts afterwards.
    unsafe {
        let main = msg!(Id, msg!(Id, class("NSMenu\0"), "alloc"), "init");
        let app_item = msg!(Id, msg!(Id, class("NSMenuItem\0"), "alloc"), "init");
        let app_menu = msg!(Id, msg!(Id, class("NSMenu\0"), "alloc"), "init");
        let quit = msg!(
            Id,
            msg!(Id, class("NSMenuItem\0"), "alloc"),
            "initWithTitle:action:keyEquivalent:",
            *const c_void => title.ptr(),
            Sel => sel("terminate:\0"),
            *const c_void => key.ptr()
        );
        msg!((), app_menu, "addItem:", Id => quit);
        msg!((), app_item, "setSubmenu:", Id => app_menu);
        msg!((), main, "addItem:", Id => app_item);
        msg!((), app, "setMainMenu:", Id => main);
        for obj in [quit, app_menu, app_item, main] {
            msg!((), obj, "release");
        }
    }
    Ok(())
}

/// Opens the window and runs the event loop. Returns only if the loop stops; quitting from the
/// menu ends the process.
pub fn run(host: Box<dyn Host>) -> Result<(), Error> {
    let title = host.title();
    let size = host.initial_size();
    let title_cf = cf_string(&title)?;
    let view_class = make_view_class();
    let delegate_class = make_delegate_class();

    // SAFETY: everything below is AppKit setup on the main thread, in the order AppKit
    // documents. Objects we keep for the whole process (window, view, delegate) are not
    // released; objects the menu or window retain are released after handing them over.
    unsafe {
        let pool = msg!(Id, class("NSAutoreleasePool\0"), "new");
        let app = shared_app();
        msg!(bool, app, "setActivationPolicy:", isize => 0);
        make_menu(app, &title)?;

        let delegate = msg!(Id, msg!(Id, delegate_class, "alloc"), "init");
        msg!((), app, "setDelegate:", Id => delegate);

        let frame = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: size.width,
                height: size.height,
            },
        };
        let view = msg!(Id, msg!(Id, view_class, "alloc"), "initWithFrame:", CGRect => frame);
        // titled | closable | miniaturizable | resizable | full-size content view: the scene
        // draws under a transparent title bar, so the app's own title strip is the only one
        // and the window buttons sit on it.
        let window = msg!(
            Id,
            msg!(Id, class("NSWindow\0"), "alloc"),
            "initWithContentRect:styleMask:backing:defer:",
            CGRect => frame,
            usize => 15 | (1 << 15),
            usize => 2,
            bool => false
        );
        msg!((), window, "setReleasedWhenClosed:", bool => false);
        msg!((), window, "setTitle:", *const c_void => title_cf.ptr());
        msg!((), window, "setTitlebarAppearsTransparent:", bool => true);
        // NSWindowTitleHidden: the title stays for the Window menu and Mission Control.
        msg!((), window, "setTitleVisibility:", isize => 1);
        msg!((), window, "setContentView:", Id => view);
        msg!((), window, "setDelegate:", Id => delegate);
        msg!((), window, "setAcceptsMouseMovedEvents:", bool => true);
        msg!(bool, window, "makeFirstResponder:", Id => view);
        msg!((), window, "center");

        STATE.with(|s| *s.borrow_mut() = Some(State { host, view }));
        dispatch(Event::AppearanceChanged(appearance_of(view)));
        dispatch(Event::Resize(view_size(view)));

        msg!((), window, "makeKeyAndOrderFront:", Id => ptr::null_mut());
        msg!((), app, "activateIgnoringOtherApps:", bool => true);
        msg!((), app, "run");
        msg!((), pool, "drain");
    }
    Ok(())
}
