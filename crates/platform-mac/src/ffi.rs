//! Hand-written bindings to the Objective-C runtime, AppKit, CoreGraphics, CoreText,
//! CoreFoundation, QuartzCore and ImageIO. This is the only module of the workspace with `unsafe`. Everything
//! it exports is a safe function or type; each unsafe block says why it holds.

#![allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::upper_case_acronyms
)]

use crate::Error;
use crate::app::{
    Action, Appearance, Event, MenuState, Modifiers, MouseButton, Performed, Redraw, Request, Size,
};
use crate::menu;
use exodus_scene::{Color, LineCap, LineJoin, Point, Rect};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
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
    fn objc_getProtocol(name: *const c_char) -> *mut c_void;
    fn class_addProtocol(class: Class, protocol: *mut c_void) -> bool;
}

// Linked so the classes exist at run time; `objc_getClass` finds them by name.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSPasteboardURLReadingFileURLsOnlyKey: Id;
    static NSAccessibilityGroupRole: Id;
    static NSAccessibilityValueChangedNotification: Id;
    fn NSAccessibilityPostNotification(element: Id, notification: Id);
    static NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification: Id;
}

// CACurrentMediaTime: the clock display link timestamps are read on.
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    fn CACurrentMediaTime() -> f64;
}

// UTType, for the open panel's file types.
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    static NSRunLoopCommonModes: Id;
}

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
    fn CFNumberCreate(alloc: *const c_void, kind: isize, value: *const c_void) -> *const c_void;
    fn CFDataCreateMutable(alloc: *const c_void, capacity: isize) -> *mut c_void;
    fn CFDataCreate(alloc: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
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
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
    fn CGImageGetBitsPerComponent(image: *const c_void) -> usize;
    fn CGImageGetBitsPerPixel(image: *const c_void) -> usize;
    fn CGImageGetBytesPerRow(image: *const c_void) -> usize;
    fn CGImageGetBitmapInfo(image: *const c_void) -> u32;
    fn CGImageGetColorSpace(image: *const c_void) -> *const c_void;
    fn CGImageGetDecode(image: *const c_void) -> *const f64;
    fn CGImageGetDataProvider(image: *const c_void) -> *const c_void;
    fn CGDataProviderCopyData(provider: *const c_void) -> *const c_void;
    fn CGColorSpaceGetModel(space: *const c_void) -> i32;
    fn CGBitmapContextGetBytesPerRow(ctx: *mut c_void) -> usize;
    fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *const c_void;
    fn CGDataConsumerCreateWithCFData(data: *mut c_void) -> *const c_void;
    fn CGPDFContextCreate(
        consumer: *const c_void,
        media_box: *const CGRect,
        aux: *const c_void,
    ) -> *mut c_void;
    fn CGPDFContextBeginPage(ctx: *mut c_void, page_info: *const c_void);
    fn CGPDFContextEndPage(ctx: *mut c_void);
    fn CGPDFContextClose(ctx: *mut c_void);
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
    fn CGContextDrawImage(ctx: *mut c_void, rect: CGRect, image: *const c_void);
    fn CGContextGetUserSpaceToDeviceSpaceTransform(ctx: *mut c_void) -> CGAffineTransform;
    fn CGContextSetAlpha(ctx: *mut c_void, alpha: f64);
    fn CGContextBeginTransparencyLayer(ctx: *mut c_void, aux: *const c_void);
    fn CGContextEndTransparencyLayer(ctx: *mut c_void);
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
    static kCGImagePropertyDPIWidth: *const c_void;
    static kCGImagePropertyDPIHeight: *const c_void;
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        uti: *const c_void,
        count: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(dest: *mut c_void, image: *const c_void, props: *const c_void);
    fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *const c_void;
    fn CGImageSourceCreateImageAtIndex(
        source: *const c_void,
        index: usize,
        options: *const c_void,
    ) -> *const c_void;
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
    /// Draws what follows until [`Context::end_layer`] into an offscreen layer that is then
    /// composited at `alpha` (0..=1) as one image: overlapping parts drawn inside blend as one.
    pub fn begin_layer(&self, alpha: f64) {
        unsafe {
            CGContextSetAlpha(self.raw, alpha);
            CGContextBeginTransparencyLayer(self.raw, ptr::null());
        }
    }
    pub fn end_layer(&self) {
        unsafe { CGContextEndTransparencyLayer(self.raw) }
    }
    /// Device pixels per user-space unit: the larger of the two axis scales of the current
    /// transform (2 on a Retina window in points).
    pub fn device_scale(&self) -> f64 {
        // SAFETY: a plain query on a live context.
        let t = unsafe { CGContextGetUserSpaceToDeviceSpaceTransform(self.raw) };
        t.a.hypot(t.b).max(t.c.hypot(t.d))
    }
    /// Draws `image` upright into `r`, in a user space whose y axis points down.
    pub fn draw_image(&self, image: &CgImage, r: Rect) {
        self.save();
        self.translate(r.x, r.y + r.height);
        self.scale(1.0, -1.0);
        let at = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: r.width,
                height: r.height,
            },
        };
        // SAFETY: the context and the image are live for the call.
        unsafe { CGContextDrawImage(self.raw, at, image.0.ptr()) }
        self.restore();
    }
}

/// An immutable CGImage, released on drop.
pub struct CgImage(Cf);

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

    /// A bitmap holding `rgba` (`width` by `height` pixels, straight alpha, rows from the top),
    /// premultiplied as the context stores them. `None` when `rgba` is not `4 * width *
    /// height` bytes.
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Result<Option<Bitmap>, Error> {
        let row = width.checked_mul(4);
        if width == 0 || height == 0 || row.and_then(|r| r.checked_mul(height)) != Some(rgba.len())
        {
            return Ok(None);
        }
        let row = width * 4;
        let b = Bitmap::new(width, height)?;
        // SAFETY: `ctx` is a live bitmap context that owns its pixel memory.
        let (data, stride) = unsafe {
            (
                CGBitmapContextGetData(b.ctx.mut_ptr()),
                CGBitmapContextGetBytesPerRow(b.ctx.mut_ptr()),
            )
        };
        if data.is_null() || stride < row {
            return Err(Error::Platform("CGBitmapContextGetData"));
        }
        // SAFETY: the context owns `stride * height` bytes at `data`, alive while `b` is, and
        // nothing else reads or writes them during this copy.
        let all = unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), stride * height) };
        for (y, src) in rgba.chunks_exact(row).enumerate() {
            let dst = &mut all[y * stride..y * stride + row];
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                let a = u16::from(s[3]);
                for k in 0..3 {
                    d[k] = ((u16::from(s[k]) * a + 127) / 255) as u8;
                }
                d[3] = s[3];
            }
        }
        Ok(Some(b))
    }

    /// The pixels as an image that no longer depends on this bitmap (copy on write).
    pub fn image(&self) -> Result<CgImage, Error> {
        // SAFETY: `ctx` is live; the call returns a new image that shares or copies the pixels.
        Cf::own(
            unsafe { CGBitmapContextCreateImage(self.ctx.mut_ptr()) },
            "CGBitmapContextCreateImage",
        )
        .map(CgImage)
    }

    pub fn png(&self) -> Result<Vec<u8>, Error> {
        self.encode("public.png", None)
    }

    /// The pixels as a file of type `uti` (`public.png`, `public.tiff`), with the resolution
    /// `dpi` recorded in it when given.
    pub fn encode(&self, uti: &str, dpi: Option<f64>) -> Result<Vec<u8>, Error> {
        let image = self.image()?.0;
        // SAFETY: a mutable CFData with default allocator and unlimited capacity.
        let data = Cf::own(
            unsafe { CFDataCreateMutable(ptr::null(), 0) }.cast_const(),
            "CFDataCreateMutable",
        )?;
        let uti = cf_string(uti)?;
        // SAFETY: all three objects are live; the destination retains `data`.
        let dest = Cf::own(
            unsafe {
                CGImageDestinationCreateWithData(data.mut_ptr(), uti.ptr(), 1, ptr::null())
                    .cast_const()
            },
            "CGImageDestinationCreateWithData",
        )?;
        let props = match dpi {
            Some(d) => Some(dpi_properties(d)?),
            None => None,
        };
        // SAFETY: `dest` and `image` are live (so is `props` when given); Finalize completes
        // the single image.
        let ok = unsafe {
            CGImageDestinationAddImage(
                dest.mut_ptr(),
                image.ptr(),
                props.as_ref().map_or(ptr::null(), Cf::ptr),
            );
            CGImageDestinationFinalize(dest.mut_ptr())
        };
        if !ok {
            return Err(Error::Platform("CGImageDestinationFinalize"));
        }
        Ok(cf_data_bytes(&data))
    }
}

/// The image properties that record a resolution of `dpi` in both directions.
fn dpi_properties(dpi: f64) -> Result<Cf, Error> {
    // kCFNumberFloat64Type.
    const FLOAT64: isize = 6;
    // SAFETY: the value pointer refers to a live f64 that CFNumberCreate copies.
    let n = Cf::own(
        unsafe { CFNumberCreate(ptr::null(), FLOAT64, (&raw const dpi).cast()) },
        "CFNumberCreate",
    )?;
    // SAFETY: the keys are constants of ImageIO; the dictionary retains keys and values.
    let (keys, values) = unsafe {
        (
            [kCGImagePropertyDPIWidth, kCGImagePropertyDPIHeight],
            [n.ptr(), n.ptr()],
        )
    };
    // SAFETY: both arrays hold two live objects; the callbacks are the standard CF ones.
    Cf::own(
        unsafe {
            CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                2,
                (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast(),
            )
        },
        "CFDictionaryCreate",
    )
}

// ---------------------------------------------------------------------------------------------
// Picture files
// ---------------------------------------------------------------------------------------------

/// The first picture of a file, decoded but not yet read.
pub struct Picture {
    image: Cf,
}

/// The stored samples of a picture, and how they lie in its bytes.
pub struct Samples {
    pub bytes: Vec<u8>,
    pub bits_per_component: usize,
    pub bits_per_pixel: usize,
    pub bytes_per_row: usize,
    /// `CGBitmapInfo`: alpha place (low 5 bits), floating point (0x100), byte order (0x7000).
    pub info: u32,
    /// `CGColorSpaceModel`: 0 grey, 1 RGB, 2 CMYK, 5 indexed.
    pub model: i32,
    /// The picture asks for its samples to be mapped through a decode array.
    pub mapped: bool,
}

impl Picture {
    /// PNG, JPEG, TIFF or another format ImageIO reads.
    pub fn open(file: &[u8]) -> Result<Picture, Error> {
        let len = isize::try_from(file.len()).map_err(|_| Error::Platform("file too large"))?;
        // SAFETY: the pointer and length describe the live `file`; the bytes are copied.
        let data = Cf::own(
            unsafe { CFDataCreate(ptr::null(), file.as_ptr(), len) },
            "CFDataCreate",
        )?;
        // SAFETY: `data` is live; the source retains it.
        let source = Cf::own(
            unsafe { CGImageSourceCreateWithData(data.ptr(), ptr::null()) },
            "CGImageSourceCreateWithData",
        )?;
        // SAFETY: `source` is live; a file without a picture gives null.
        let image = Cf::own(
            unsafe { CGImageSourceCreateImageAtIndex(source.ptr(), 0, ptr::null()) },
            "CGImageSourceCreateImageAtIndex",
        )?;
        Ok(Picture { image })
    }

    pub fn size(&self) -> (usize, usize) {
        // SAFETY: plain queries on a live image.
        unsafe {
            (
                CGImageGetWidth(self.image.ptr()),
                CGImageGetHeight(self.image.ptr()),
            )
        }
    }

    pub fn samples(&self) -> Result<Samples, Error> {
        let i = self.image.ptr();
        // SAFETY: plain queries on a live image; the colour space and provider it returns are
        // borrowed from it and only used while `self` is alive.
        let (space, provider, mapped) = unsafe {
            (
                CGImageGetColorSpace(i),
                CGImageGetDataProvider(i),
                !CGImageGetDecode(i).is_null(),
            )
        };
        if space.is_null() || provider.is_null() {
            return Err(Error::Platform("CGImage without colour space or data"));
        }
        // SAFETY: `provider` is live; the call returns an owned copy of its bytes.
        let data = Cf::own(
            unsafe { CGDataProviderCopyData(provider) },
            "CGDataProviderCopyData",
        )?;
        // SAFETY: plain queries on a live image and its colour space.
        unsafe {
            Ok(Samples {
                bytes: cf_data_bytes(&data),
                bits_per_component: CGImageGetBitsPerComponent(i),
                bits_per_pixel: CGImageGetBitsPerPixel(i),
                bytes_per_row: CGImageGetBytesPerRow(i),
                info: CGImageGetBitmapInfo(i),
                model: CGColorSpaceGetModel(space),
                mapped,
            })
        }
    }

    /// Draws the picture, upright, into a fresh bitmap of `width` by `height`: to look at.
    pub fn draw_into(&self, width: usize, height: usize) -> Result<Bitmap, Error> {
        let bitmap = Bitmap::new(width, height)?;
        let at = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: width as f64,
                height: height as f64,
            },
        };
        // SAFETY: the context and the image are live for the call; a bitmap context draws an
        // image with its first row at the top of its memory.
        unsafe { CGContextDrawImage(bitmap.ctx.mut_ptr(), at, self.image.ptr()) }
        Ok(bitmap)
    }
}

/// A copy of the bytes of a CFData.
fn cf_data_bytes(data: &Cf) -> Vec<u8> {
    // SAFETY: `data` is a live CFData; the slice is copied before it can drop.
    unsafe {
        let len = CFDataGetLength(data.ptr()).max(0) as usize;
        std::slice::from_raw_parts(CFDataGetBytePtr(data.ptr()), len).to_vec()
    }
}

/// Draws one page of `width` by `height` points into a PDF document and returns the file.
/// `draw` gets a context whose origin is the page's bottom-left corner, y up (PDF's own).
/// Text drawn with CoreText stays text, with the fonts it uses embedded.
pub fn pdf_page(
    width: f64,
    height: f64,
    draw: impl FnOnce(&Context<'_>) -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    // SAFETY: a mutable CFData with default allocator and unlimited capacity.
    let data = Cf::own(
        unsafe { CFDataCreateMutable(ptr::null(), 0) }.cast_const(),
        "CFDataCreateMutable",
    )?;
    // SAFETY: `data` is live; the consumer retains it.
    let consumer = Cf::own(
        unsafe { CGDataConsumerCreateWithCFData(data.mut_ptr()) },
        "CGDataConsumerCreateWithCFData",
    )?;
    let media = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width, height },
    };
    // SAFETY: the consumer is live and `media` outlives the call, which copies it.
    let ctx = Cf::own(
        unsafe { CGPDFContextCreate(consumer.ptr(), &raw const media, ptr::null()) }.cast_const(),
        "CGPDFContextCreate",
    )?;
    // SAFETY: `ctx` is a live PDF context; a page is begun once and ended once, then the
    // document is closed, which flushes everything into `data`.
    unsafe { CGPDFContextBeginPage(ctx.mut_ptr(), ptr::null()) };
    let drawn = draw(&Context::borrowed(ctx.mut_ptr()));
    // SAFETY: as above.
    unsafe {
        CGPDFContextEndPage(ctx.mut_ptr());
        CGPDFContextClose(ctx.mut_ptr());
    }
    drop(ctx);
    drop(consumer);
    drawn?;
    Ok(cf_data_bytes(&data))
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
// Windows, menus, documents and text input
// ---------------------------------------------------------------------------------------------

/// What a window needs from the application; implemented in `lib.rs` on top of `App`.
pub trait Host {
    fn accessibility_value(&self) -> String;
    fn title(&self) -> String;
    fn initial_size(&self) -> Size;
    fn draw(&mut self, ctx: &Context<'_>, size: Size);
    /// Returns whether the window should redraw.
    fn event(&mut self, event: Event) -> bool;
    fn menu_state(&mut self, action: Action) -> MenuState;
    fn perform(&mut self, action: Action, pasted: Option<&str>) -> Performed;
    fn text_field(&mut self) -> Option<Rect>;
    /// The tooltip for the point `at` (the view's y-down points), if the application has one.
    fn tooltip(&mut self, at: Point) -> Option<String>;
    /// Whether the window wants display frames now. Asked after every event, menu action,
    /// frame tick and draw; the clock runs while this answers true and stops when it does not.
    fn animating(&self) -> bool;
    /// One display frame: `now` is when it will reach the screen, in seconds of
    /// [`media_time`]. Returns whether the window should redraw.
    fn advance(&mut self, now: f64) -> bool;
    /// Whether the document has unsaved changes (the close button's dot).
    fn edited(&self) -> bool;
    /// Whether closing would lose something, so quitting asks this window.
    fn needs_asking(&self) -> bool;
    /// Whether the window may close now; `false` while the application asks the person.
    fn should_close(&mut self) -> bool;
    /// What the application asks of the window now.
    fn requests(&mut self) -> Vec<crate::app::Request>;
    /// The save panel's answer, with the files the other windows show. Returns whether the
    /// window should redraw.
    fn save_panel_done(&mut self, path: Option<PathBuf>, open: &[PathBuf]) -> bool;
}

/// Makes the window for a document, or says why it cannot.
pub type Opener = Box<dyn FnMut(exodus_shell::Open<'_>) -> Result<Box<dyn Host>, String>>;

/// How the application starts.
pub struct Launch {
    /// The application's name in its menus ("About Exodus", "Quit Exodus").
    pub name: String,
    /// File name extensions it opens, lower case without the dot: the open panel shows only
    /// these, and only these are taken when dropped on a window.
    pub extensions: Vec<String>,
    /// Data file extensions the importer takes (File > Import..., and drops on a window).
    pub import_extensions: Vec<String>,
    /// Shows the welcome window when the launch opened no window (a start from the Finder).
    pub welcome_if_empty: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NSRange {
    location: usize,
    length: usize,
}

/// NSNotFound.
const NOT_FOUND: usize = isize::MAX as usize;

/// Text an input method is composing in a window.
struct Marked {
    text: String,
    /// The input method's selection inside `text`, in UTF-16 units.
    selected: NSRange,
}

struct Win {
    welcome: bool,
    window: Id,
    view: Id,
    path: Option<PathBuf>,
    host: Box<dyn Host>,
    accessibility: String,
    marked: Option<Marked>,
    clock: Clock,
    /// What the close button's dot shows now.
    edited: bool,
}

/// The frame clock of a window. Made on the first request and kept, paused, while idle: a
/// paused display link and an invalidated timer deliver no callbacks.
#[derive(Clone, Copy)]
enum Clock {
    None,
    /// `NSView.displayLink(target:selector:)` (macOS 14 and later): fires once per refresh of
    /// the screen the view is on, follows the window across screens, and stamps each frame
    /// with the time it will be shown. Retained by us; it retains the view until invalidated.
    Link {
        link: Id,
        running: bool,
    },
    /// macOS 13 has no view display link: a 60 Hz timer on the main run loop, retained by us
    /// while it runs; null when stopped.
    Timer(Id),
}

thread_local! {
    /// All AppKit callbacks arrive on the main thread, so the state is thread-local.
    static WINDOWS: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
    static OPENER: RefCell<Option<Opener>> = const { RefCell::new(None) };
    static LAUNCH: RefCell<Option<Launch>> = const { RefCell::new(None) };
    /// The application delegate, which is also every window's delegate.
    static DELEGATE: Cell<Id> = const { Cell::new(ptr::null_mut()) };
    /// Where the next window's top-left corner goes, so new windows cascade.
    static CASCADE: Cell<Option<CGPoint>> = const { Cell::new(None) };
    /// The key being handed to the input system, sent as a plain key if it turns out to be a
    /// command (Return, an arrow, Escape) rather than text.
    static PENDING_KEY: RefCell<Option<Event>> = const { RefCell::new(None) };
    /// Quit was asked while a window held unsaved changes: once that window closes, quitting
    /// goes on (and asks the next such window).
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    /// The left mouse press being handed to the application, so that a [`Request::WindowDrag`]
    /// it makes can start the drag with that very event; null at any other time.
    static PRESS: Cell<Id> = const { Cell::new(ptr::null_mut()) };
}

/// Runs `f` on the window whose view is `view`. A callback that arrives while another one runs
/// (a redraw inside an event, say) gets `None` instead of aliasing the host.
fn with_win<R>(view: Id, f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    WINDOWS.with(|w| {
        let mut guard = w.try_borrow_mut().ok()?;
        let win = guard.iter_mut().find(|x| x.view == view)?;
        Some(f(win))
    })
}

fn redraw(view: Id) {
    // SAFETY: `view` is one of our live views; setNeedsDisplay: takes a BOOL.
    unsafe { msg!((), view, "setNeedsDisplay:", bool => true) }
}

fn dispatch(view: Id, event: Event) {
    if with_win(view, |w| w.host.event(event)) == Some(true) {
        redraw(view);
    }
    sync_clock(view);
    after_input(view);
}

/// After the application had an event, an action or an answer: the close button's dot follows
/// its document, and what it asked of the window is done.
fn after_input(view: Id) {
    let Some((window, edited, changed, requests)) = with_win(view, |w| {
        let edited = w.host.edited();
        let changed = edited != w.edited;
        w.edited = edited;
        (w.window, edited, changed, w.host.requests())
    }) else {
        return;
    };
    if changed {
        // SAFETY: `window` is one of our live windows; setDocumentEdited: takes a BOOL.
        unsafe { msg!((), window, "setDocumentEdited:", bool => edited) };
    }
    for r in requests {
        match r {
            Request::Close => {
                // After this callback: closing drops the application, which is still on the
                // stack here. A quit held up by this window goes on after it.
                perform_later(window, "close\0");
                if QUITTING.with(Cell::get) {
                    perform_later(shared_app(), "terminate:\0");
                }
            }
            Request::OpenPanel => run_open_panel(),
            Request::OpenExample => open_builtin(false),
            Request::KeepOpen => QUITTING.with(|q| q.set(false)),
            Request::SavePanel {
                directory,
                name,
                extension,
            } => {
                let chosen = run_save_panel(directory.as_deref(), &name, &extension);
                if chosen.is_none() {
                    QUITTING.with(|q| q.set(false));
                }
                let open: Vec<PathBuf> = WINDOWS.with(|w| {
                    w.try_borrow()
                        .map(|g| {
                            g.iter()
                                .filter(|x| x.view != view)
                                .filter_map(|x| x.path.clone())
                                .collect()
                        })
                        .unwrap_or_default()
                });
                if with_win(view, |w| w.host.save_panel_done(chosen, &open)) == Some(true) {
                    redraw(view);
                }
                sync_clock(view);
                after_input(view);
            }
            Request::TitleDoubleClick => match title_double_click() {
                crate::app::TitleDoubleClick::Zoom => perform_later(window, "performZoom:\0"),
                crate::app::TitleDoubleClick::Miniaturize => {
                    perform_later(window, "performMiniaturize:\0")
                }
                crate::app::TitleDoubleClick::Nothing => {}
            },
            Request::WindowDrag => {
                let ev = PRESS.with(Cell::get);
                if !ev.is_null() {
                    // SAFETY: `ev` is the mouse-down NSEvent being handled right now and
                    // `window` is live; the call tracks the drag until the button is up.
                    unsafe { msg!((), window, "performWindowDragWithEvent:", Id => ev) };
                }
            }
            Request::Perform(action) => run_action(view, action),
            Request::CopyText(text) => set_pasteboard_text(&text),
            Request::Moved(path) => {
                let path = path.canonicalize().unwrap_or(path);
                let title = with_win(view, |w| {
                    w.path = Some(path.clone());
                    w.host.title()
                });
                if let Some(t) = title.and_then(|t| cf_string(&t).ok()) {
                    // SAFETY: the live window and content view copy the NSString.
                    unsafe {
                        msg!((), window, "setTitle:", *const c_void => t.ptr());
                        msg!((), view, "setAccessibilityLabel:", *const c_void => t.ptr());
                    }
                }
                note_recent(&path);
            }
        }
    }
}

/// Sends `selector` (nul-terminated, taking one object argument or none) to `target` from the
/// main loop, once the current callback has returned.
fn perform_later(target: Id, selector: &'static str) {
    // SAFETY: `target` is a live NSObject (a window or NSApp); performSelector:withObject:
    // afterDelay: retains it until the selector runs; a nil argument is allowed.
    unsafe {
        msg!(
            (),
            target,
            "performSelector:withObject:afterDelay:",
            Sel => sel(selector),
            Id => ptr::null_mut(),
            f64 => 0.0
        );
    }
}

/// The native save panel, for a file ending in `extension`: the chosen path, or `None`.
fn run_save_panel(directory: Option<&Path>, name: &str, extension: &str) -> Option<PathBuf> {
    let name = cf_string(name).ok()?;
    let ext = cf_string(extension).ok()?;
    let dir = directory.and_then(|d| cf_string(&d.to_string_lossy()).ok());
    // SAFETY: NSSavePanel, UTType and NSURL are used on the main thread as documented; every
    // object here is autoreleased or owned by AppKit, and the URL is copied into a path before
    // the pool drains. The strings are live CFStrings (NSStrings), copied by the receivers.
    unsafe {
        let panel = msg!(Id, class("NSSavePanel\0"), "savePanel");
        if panel.is_null() {
            return None;
        }
        let ut = class("UTType\0");
        if !ut.is_null() {
            let t = msg!(Id, ut, "typeWithFilenameExtension:", *const c_void => ext.ptr());
            if !t.is_null() {
                let types = msg!(Id, class("NSArray\0"), "arrayWithObject:", Id => t);
                msg!((), panel, "setAllowedContentTypes:", Id => types);
            }
        }
        msg!((), panel, "setAllowsOtherFileTypes:", bool => false);
        msg!((), panel, "setCanCreateDirectories:", bool => true);
        msg!((), panel, "setExtensionHidden:", bool => false);
        msg!((), panel, "setNameFieldStringValue:", *const c_void => name.ptr());
        if let Some(d) = &dir {
            let url = msg!(
                Id,
                class("NSURL\0"),
                "fileURLWithPath:isDirectory:",
                *const c_void => d.ptr(),
                bool => true
            );
            if !url.is_null() {
                msg!((), panel, "setDirectoryURL:", Id => url);
            }
        }
        // NSModalResponseOK.
        if msg!(isize, panel, "runModal") != 1 {
            return None;
        }
        url_path(msg!(Id, panel, "URL"))
    }
}

/// Seconds on the display clock (`CACurrentMediaTime`, the host's monotonic time). Display
/// link timestamps are on this clock, so an animation started from an event at `media_time()`
/// and drawn at a frame's timestamp is measured in one time base.
pub fn media_time() -> f64 {
    // SAFETY: a plain clock read with no arguments.
    unsafe { CACurrentMediaTime() }
}

const TIMER_INTERVAL: f64 = 1.0 / 60.0;

/// Starts or pauses the window's clock to match what its host wants. Does nothing when the
/// state already matches, so it is cheap to call after every callback.
fn sync_clock(view: Id) {
    let Some((want, clock)) = with_win(view, |w| (w.host.animating(), w.clock)) else {
        return;
    };
    let next = match (want, clock) {
        (true, Clock::None) => start_clock(view),
        (true, Clock::Timer(t)) if t.is_null() => start_timer(view),
        (
            true,
            Clock::Link {
                link,
                running: false,
            },
        ) => {
            // SAFETY: `link` is our retained CADisplayLink; `paused` is a BOOL property.
            unsafe { msg!((), link, "setPaused:", bool => false) };
            Clock::Link {
                link,
                running: true,
            }
        }
        (
            false,
            Clock::Link {
                link,
                running: true,
            },
        ) => {
            // SAFETY: as above.
            unsafe { msg!((), link, "setPaused:", bool => true) };
            Clock::Link {
                link,
                running: false,
            }
        }
        (false, Clock::Timer(t)) if !t.is_null() => {
            // SAFETY: `t` is our retained, scheduled timer; invalidate removes it from the run
            // loop, after which our count is the last one.
            unsafe {
                msg!((), t, "invalidate");
                msg!((), t, "release");
            }
            Clock::Timer(ptr::null_mut())
        }
        _ => return,
    };
    with_win(view, |w| w.clock = next);
}

/// Adds `obj` (a display link or timer) to the main run loop in the common modes, so frames
/// keep coming while a menu is open or the window is being resized.
fn add_to_main_loop(obj: Id) {
    // SAFETY: `obj` answers addToRunLoop:forMode: (CADisplayLink) or is an NSTimer, added
    // through the run loop's addTimer:forMode:; the mode is Foundation's constant string.
    unsafe {
        let run_loop = msg!(Id, class("NSRunLoop\0"), "mainRunLoop");
        if msg!(bool, obj, "respondsToSelector:", Sel => sel("addToRunLoop:forMode:\0")) {
            msg!((), obj, "addToRunLoop:forMode:", Id => run_loop, Id => NSRunLoopCommonModes);
        } else {
            msg!((), run_loop, "addTimer:forMode:", Id => obj, Id => NSRunLoopCommonModes);
        }
    }
}

fn start_clock(view: Id) -> Clock {
    // SAFETY: `view` is our live NSView; respondsToSelector: is NSObject's.
    let has_link = unsafe {
        msg!(bool, view, "respondsToSelector:", Sel => sel("displayLinkWithTarget:selector:\0"))
    };
    if !has_link {
        return start_timer(view);
    }
    // SAFETY: macOS 14 and later; the method returns an autoreleased CADisplayLink that calls
    // `exodusFrame:` on the view, which the view class defines. We retain it.
    let link = unsafe {
        let link = msg!(
            Id,
            view,
            "displayLinkWithTarget:selector:",
            Id => view,
            Sel => sel("exodusFrame:\0")
        );
        if link.is_null() {
            return start_timer(view);
        }
        msg!(Id, link, "retain")
    };
    add_to_main_loop(link);
    Clock::Link {
        link,
        running: true,
    }
}

fn start_timer(view: Id) -> Clock {
    // SAFETY: the unscheduled timer retains its target (the view) and is retained once by us;
    // it calls `exodusFrame:` with itself as the argument.
    let timer = unsafe {
        let t = msg!(
            Id,
            class("NSTimer\0"),
            "timerWithTimeInterval:target:selector:userInfo:repeats:",
            f64 => TIMER_INTERVAL,
            Id => view,
            Sel => sel("exodusFrame:\0"),
            Id => ptr::null_mut(),
            bool => true
        );
        if t.is_null() {
            return Clock::None;
        }
        msg!(Id, t, "retain")
    };
    add_to_main_loop(timer);
    Clock::Timer(timer)
}

/// Stops the clock for good; the window is closing. Breaks the link's and timer's hold on the
/// view.
fn end_clock(clock: Clock) {
    let obj = match clock {
        Clock::Link { link, .. } => link,
        Clock::Timer(t) => t,
        Clock::None => return,
    };
    if obj.is_null() {
        return;
    }
    // SAFETY: `obj` is our retained display link or timer; both answer invalidate.
    unsafe {
        msg!((), obj, "invalidate");
        msg!((), obj, "release");
    }
}

/// One tick of a window's clock: the display link (its frame's target time) or the timer.
extern "C" fn frame_tick(this: Id, _sel: Sel, sender: Id) {
    // SAFETY: `sender` is the CADisplayLink or NSTimer that called; only a display link answers
    // targetTimestamp (a CFTimeInterval on the CACurrentMediaTime clock).
    let now = unsafe {
        if msg!(bool, sender, "respondsToSelector:", Sel => sel("targetTimestamp\0")) {
            msg!(f64, sender, "targetTimestamp")
        } else {
            media_time() + TIMER_INTERVAL
        }
    };
    if with_win(this, |w| w.host.advance(now)) == Some(true) {
        redraw(this);
    }
    sync_clock(this);
}

/// The system's Reduce Motion setting (Accessibility > Display).
pub fn reduce_motion() -> bool {
    // SAFETY: NSWorkspace's shared instance answers this BOOL property on every supported
    // macOS.
    unsafe {
        let ws = msg!(Id, class("NSWorkspace\0"), "sharedWorkspace");
        msg!(bool, ws, "accessibilityDisplayShouldReduceMotion")
    }
}

/// The application came to the front again: every window hears it.
extern "C" fn did_become_active(_this: Id, _sel: Sel, _note: Id) {
    let views: Vec<Id> = WINDOWS.with(|w| w.borrow().iter().map(|x| x.view).collect());
    for v in views {
        dispatch(v, Event::Activated);
    }
}

fn display_options() -> exodus_shell::DisplayOptions {
    // SAFETY: Both BOOL properties belong to the shared NSWorkspace on
    // all supported systems (NSAccessibility.h, macOS 10.10 and later).
    unsafe {
        let ws = msg!(Id, class("NSWorkspace\0"), "sharedWorkspace");
        exodus_shell::DisplayOptions {
            contrast: msg!(bool, ws, "accessibilityDisplayShouldIncreaseContrast"),
            opaque: msg!(bool, ws, "accessibilityDisplayShouldReduceTransparency"),
        }
    }
}

/// A change to Accessibility > Display reaches every window.
extern "C" fn display_options_changed(_this: Id, _sel: Sel, _note: Id) {
    let on = reduce_motion();
    let options = display_options();
    let views: Vec<Id> = WINDOWS.with(|w| w.borrow().iter().map(|x| x.view).collect());
    for v in views {
        dispatch(v, Event::ReduceMotionChanged(on));
        dispatch(v, Event::DisplayOptionsChanged(options));
    }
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
    let press = matches!(kind, Kind::Down) && button == MouseButton::Left;
    if press {
        PRESS.with(|p| p.set(ev));
    }
    dispatch(view, event);
    if press {
        PRESS.with(|p| p.set(ptr::null_mut()));
    }
}

/// What the person chose in System Settings for a double click on a title bar.
fn title_double_click() -> crate::app::TitleDoubleClick {
    // SAFETY: NSUserDefaults' standard instance is live for the process; objectForKey: returns
    // an autoreleased object or nil; stringForKey: gives an NSString or nil; boolForKey: a BOOL.
    // The global domain is part of the standard instance's search list.
    let (action, mini) = unsafe {
        let d = msg!(Id, class("NSUserDefaults\0"), "standardUserDefaults");
        let key = |k: &str| {
            let k = std::ffi::CString::new(k).unwrap_or_default();
            msg!(Id, class("NSString\0"), "stringWithUTF8String:", *const c_char => k.as_ptr())
        };
        let a = key("AppleActionOnDoubleClick");
        let m = key("AppleMiniaturizeOnDoubleClick");
        let action = if msg!(Id, d, "objectForKey:", Id => a).is_null() {
            None
        } else {
            Some(ns_string(msg!(Id, d, "stringForKey:", Id => a)))
        };
        let mini = if msg!(Id, d, "objectForKey:", Id => m).is_null() {
            None
        } else {
            Some(msg!(bool, d, "boolForKey:", Id => m))
        };
        (action, mini)
    };
    crate::app::TitleDoubleClick::from_defaults(action.as_deref(), mini)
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
    let (dx, dy, precise, phase, momentum) = unsafe {
        (
            msg!(f64, ev, "scrollingDeltaX"),
            msg!(f64, ev, "scrollingDeltaY"),
            msg!(bool, ev, "hasPreciseScrollingDeltas"),
            msg!(usize, ev, "phase"),
            msg!(usize, ev, "momentumPhase"),
        )
    };
    // NSEventPhaseBegan 1, NSEventPhaseMayBegin 32: fingers down, a new gesture.
    let phase = if phase & (1 | 32) != 0 {
        crate::app::ScrollPhase::Begin
    } else if phase != 0 {
        crate::app::ScrollPhase::Fingers
    } else if momentum != 0 {
        crate::app::ScrollPhase::Momentum
    } else {
        crate::app::ScrollPhase::None
    };
    dispatch(
        this,
        Event::Scroll {
            pos: pos_of(this, ev),
            dx,
            dy,
            precise,
            mods: mods_of(ev),
            phase,
        },
    );
}

extern "C" fn magnify(this: Id, _sel: Sel, ev: Id) {
    // SAFETY: `ev` is a magnify NSEvent.
    let delta = unsafe { msg!(f64, ev, "magnification") };
    dispatch(
        this,
        Event::Magnify {
            pos: pos_of(this, ev),
            delta,
            mods: mods_of(ev),
        },
    );
}

/// A key goes to the input system while a text field has the keyboard (or a composition is
/// open), so dead keys and input methods work; otherwise it is sent as it is. Command and
/// Control keys are shortcuts and always go as they are.
extern "C" fn key_down(this: Id, _sel: Sel, ev: Id) {
    // SAFETY: `ev` is a key-down NSEvent.
    let (text, key, repeat) = unsafe {
        (
            ns_string(msg!(Id, ev, "characters")),
            msg!(u16, ev, "keyCode"),
            msg!(bool, ev, "isARepeat"),
        )
    };
    let mods = mods_of(ev);
    let event = Event::KeyDown {
        text,
        key,
        mods,
        repeat,
    };
    let to_input = !mods.cmd
        && !mods.ctrl
        && with_win(this, |w| {
            w.marked.is_some() || w.host.text_field().is_some()
        })
        .unwrap_or(false);
    if !to_input {
        dispatch(this, event);
        return;
    }
    PENDING_KEY.with(|k| *k.borrow_mut() = Some(event));
    // SAFETY: `this` is our view, which conforms to NSTextInputClient, so AppKit gives it an
    // NSTextInputContext (or nil); handleEvent: takes the NSEvent and answers a BOOL.
    let handled = unsafe {
        let ctx = msg!(Id, this, "inputContext");
        !ctx.is_null() && msg!(bool, ctx, "handleEvent:", Id => ev)
    };
    let left = PENDING_KEY.with(|k| k.borrow_mut().take());
    if let Some(e) = left
        && !handled
    {
        dispatch(this, e);
    }
}

/// The text of an NSString or NSAttributedString.
fn text_of(obj: Id) -> String {
    if obj.is_null() {
        return String::new();
    }
    // SAFETY: input methods pass an NSString or an NSAttributedString; both answer
    // isKindOfClass:, and an attributed string's `string` is an NSString.
    unsafe {
        let attributed = msg!(bool, obj, "isKindOfClass:", Class => class("NSAttributedString\0"));
        ns_string(if attributed {
            msg!(Id, obj, "string")
        } else {
            obj
        })
    }
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The character index at UTF-16 offset `u` of `s` (the end when past it).
fn char_at_utf16(s: &str, u: usize) -> usize {
    let mut seen = 0;
    for (i, c) in s.chars().enumerate() {
        if seen >= u {
            return i;
        }
        seen += c.len_utf16();
    }
    s.chars().count()
}

extern "C" fn insert_text(this: Id, _sel: Sel, s: Id, _replace: NSRange) {
    let text: String = text_of(s).chars().filter(|c| !c.is_control()).collect();
    with_win(this, |w| w.marked = None);
    PENDING_KEY.with(|k| k.borrow_mut().take());
    if !text.is_empty() {
        dispatch(this, Event::Text(text));
    } else {
        dispatch(
            this,
            Event::Compose {
                text: String::new(),
                selected: 0..0,
            },
        );
    }
}

extern "C" fn set_marked_text(this: Id, _sel: Sel, s: Id, sel: NSRange, _replace: NSRange) {
    let text = text_of(s);
    let start = char_at_utf16(&text, sel.location);
    let end = char_at_utf16(&text, sel.location.saturating_add(sel.length));
    let marked = (!text.is_empty()).then(|| Marked {
        text: text.clone(),
        selected: sel,
    });
    with_win(this, |w| w.marked = marked);
    PENDING_KEY.with(|k| k.borrow_mut().take());
    dispatch(
        this,
        Event::Compose {
            text,
            selected: start..end.max(start),
        },
    );
}

/// The input system asks for the composition to be taken as it stands.
extern "C" fn unmark_text(this: Id, _sel: Sel) {
    if let Some(m) = with_win(this, |w| w.marked.take()).flatten() {
        dispatch(this, Event::Text(m.text));
    }
}

extern "C" fn selected_range(this: Id, _sel: Sel) -> NSRange {
    with_win(this, |w| w.marked.as_ref().map(|m| m.selected))
        .flatten()
        .unwrap_or(NSRange {
            location: 0,
            length: 0,
        })
}

extern "C" fn marked_range(this: Id, _sel: Sel) -> NSRange {
    with_win(this, |w| {
        w.marked.as_ref().map(|m| NSRange {
            location: 0,
            length: utf16_len(&m.text),
        })
    })
    .flatten()
    .unwrap_or(NSRange {
        location: NOT_FOUND,
        length: 0,
    })
}

extern "C" fn has_marked_text(this: Id, _sel: Sel) -> bool {
    with_win(this, |w| w.marked.is_some()).unwrap_or(false)
}

extern "C" fn attributed_substring(_this: Id, _sel: Sel, _r: NSRange, _actual: *mut NSRange) -> Id {
    ptr::null_mut()
}

extern "C" fn valid_attributes(_this: Id, _sel: Sel) -> Id {
    // SAFETY: an empty, autoreleased NSArray; the caller retains what it keeps.
    unsafe { msg!(Id, class("NSArray\0"), "array") }
}

extern "C" fn character_index(_this: Id, _sel: Sel, _p: CGPoint) -> usize {
    NOT_FOUND
}

/// Where the composition is on screen, for the candidate window: the box the application
/// names, converted from the view's y-down points to screen coordinates.
extern "C" fn first_rect(this: Id, _sel: Sel, range: NSRange, actual: *mut NSRange) -> CGRect {
    if !actual.is_null() {
        // SAFETY: AppKit passes either null (checked) or a pointer to an NSRange it owns.
        unsafe { *actual = range };
    }
    let Some(r) = with_win(this, |w| w.host.text_field()).flatten() else {
        return CGRect::default();
    };
    let h = view_size(this).height;
    let local = CGRect {
        origin: CGPoint {
            x: r.x,
            y: h - r.y - r.height,
        },
        size: CGSize {
            width: r.width,
            height: r.height,
        },
    };
    // SAFETY: `this` is our view inside a window; a nil view converts to window coordinates,
    // and the window converts those to the screen's.
    unsafe {
        let in_window =
            msg!(CGRect, this, "convertRect:toView:", CGRect => local, Id => ptr::null_mut());
        let window = msg!(Id, this, "window");
        if window.is_null() {
            return in_window;
        }
        msg!(CGRect, window, "convertRectToScreen:", CGRect => in_window)
    }
}

/// AppKit asks the view's tooltip rect for the text under the pointer (`NSToolTipOwner`): the
/// application's answer for that point, or nil for none.
extern "C" fn tool_tip(
    this: Id,
    _sel: Sel,
    _view: Id,
    _tag: isize,
    at: CGPoint,
    _data: *mut c_void,
) -> Id {
    let h = view_size(this).height;
    let text = with_win(this, |w| {
        w.host.tooltip(Point {
            x: at.x,
            y: h - at.y,
        })
    })
    .flatten();
    let Some(t) = text.and_then(|t| std::ffi::CString::new(t.replace('\0', "")).ok()) else {
        return ptr::null_mut();
    };
    // SAFETY: NSString's convenience constructor takes a nul-terminated UTF-8 string and
    // returns an autoreleased string, which is what AppKit expects from this callback.
    unsafe { msg!(Id, class("NSString\0"), "stringWithUTF8String:", *const c_char => t.as_ptr()) }
}

/// A key the input system did not turn into text (Return, Tab, an arrow, Delete, Escape): it
/// goes to the application as the key it was.
extern "C" fn do_command(this: Id, _sel: Sel, _command: Sel) {
    if let Some(e) = PENDING_KEY.with(|k| k.borrow_mut().take()) {
        dispatch(this, e);
    }
}

extern "C" fn yes(_this: Id, _sel: Sel) -> bool {
    true
}

extern "C" fn no_arg(_this: Id, _sel: Sel, _arg: Id) -> bool {
    false
}

extern "C" fn yes_arg(_this: Id, _sel: Sel, _arg: Id) -> bool {
    true
}

extern "C" fn appearance_changed(this: Id, _sel: Sel) {
    dispatch(this, Event::AppearanceChanged(appearance_of(this)));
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
    let value = with_win(this, |w| {
        w.host.draw(&Context::borrowed(cg), size);
        let value = w.host.accessibility_value();
        if value == w.accessibility {
            return None;
        }
        let text = cf_string(&value).ok()?;
        w.accessibility = value;
        Some(text)
    })
    .flatten();
    if let Some(text) = value {
        // SAFETY: this live NSView retains its NSString value. Notify
        // outside the window borrow so an immediate AX query can re-enter.
        unsafe {
            msg!((), this, "setAccessibilityValue:", *const c_void => text.ptr());
            NSAccessibilityPostNotification(this, NSAccessibilityValueChangedNotification);
        }
    }
    sync_clock(this);
}

// -- menus -------------------------------------------------------------------------------------

fn action_of(selector: Sel) -> Option<Action> {
    Action::ALL
        .into_iter()
        .find(|&a| sel(menu::selector(a)) == selector)
}

fn pasteboard() -> Id {
    // SAFETY: the shared general pasteboard; never nil in a GUI session.
    unsafe { msg!(Id, class("NSPasteboard\0"), "generalPasteboard") }
}

const PLAIN_TEXT: &str = "public.utf8-plain-text";

fn pasteboard_text() -> Option<String> {
    let pb = pasteboard();
    let ty = cf_string(PLAIN_TEXT).ok()?;
    if pb.is_null() {
        return None;
    }
    // SAFETY: `pb` is an NSPasteboard and `ty` a live CFString (an NSString); the answer is an
    // autoreleased NSString or nil, copied right away.
    let s = unsafe { msg!(Id, pb, "stringForType:", *const c_void => ty.ptr()) };
    (!s.is_null()).then(|| ns_string(s))
}

fn set_pasteboard_text(text: &str) {
    let pb = pasteboard();
    let (Ok(s), Ok(ty)) = (cf_string(text), cf_string(PLAIN_TEXT)) else {
        return;
    };
    if pb.is_null() {
        return;
    }
    // SAFETY: `pb` is an NSPasteboard; both strings are live CFStrings, which the pasteboard
    // copies.
    unsafe {
        msg!(isize, pb, "clearContents");
        msg!(bool, pb, "setString:forType:", *const c_void => s.ptr(), *const c_void => ty.ptr());
    }
}

/// Replaces the general pasteboard's contents with `items`: a type identifier and its bytes
/// each, for an application that reads the best of them.
fn set_pasteboard_items(items: &[(&str, Vec<u8>)]) {
    let pb = pasteboard();
    if pb.is_null() || items.is_empty() {
        return;
    }
    // SAFETY: `pb` is an NSPasteboard; the strings are live CFStrings (NSStrings) and the
    // NSData is autoreleased from bytes that are copied; the pasteboard retains what it keeps.
    unsafe {
        msg!(isize, pb, "clearContents");
        for (uti, bytes) in items {
            let Ok(ty) = cf_string(uti) else { continue };
            let d = msg!(
                Id,
                class("NSData\0"),
                "dataWithBytes:length:",
                *const c_void => bytes.as_ptr().cast(),
                usize => bytes.len()
            );
            if !d.is_null() {
                msg!(bool, pb, "setData:forType:", Id => d, *const c_void => ty.ptr());
            }
        }
    }
}

/// Every application item of the menu bar sends this to the key window's view.
extern "C" fn menu_action(this: Id, selector: Sel, _sender: Id) {
    let Some(action) = action_of(selector) else {
        return;
    };
    run_action(this, action);
}

/// Carries out `action` on the window of `this`: what a menu bar item does, and what a context
/// menu item asks for through [`Request::Perform`].
fn run_action(this: Id, action: Action) {
    let pasted = if action == Action::Paste {
        pasteboard_text()
    } else {
        None
    };
    let Some(done) = with_win(this, |w| w.host.perform(action, pasted.as_deref())) else {
        return;
    };
    if let Some(t) = &done.copied {
        set_pasteboard_text(t);
    }
    if !done.copied_data.is_empty() {
        set_pasteboard_items(&done.copied_data);
    }
    if done.redraw == Redraw::Yes {
        redraw(this);
    }
    sync_clock(this);
    after_input(this);
    if done.close_window {
        // SAFETY: `this` is our view; its window answers performClose:, which may close it
        // after this callback returns.
        unsafe {
            let window = msg!(Id, this, "window");
            if !window.is_null() {
                msg!((), window, "performClose:", Id => ptr::null_mut());
            }
        }
    }
}

extern "C" fn validate_menu_item(this: Id, _sel: Sel, item: Id) -> bool {
    // SAFETY: `item` is an NSMenuItem; `action` answers its selector.
    let selector = unsafe { msg!(Sel, item, "action") };
    let Some(action) = action_of(selector) else {
        return true;
    };
    let state = with_win(this, |w| w.host.menu_state(action)).unwrap_or_default();
    let fallback = menu::menu_bar("")
        .into_iter()
        .flat_map(|m| m.items)
        .find_map(|i| match i {
            menu::Item::App {
                title, action: a, ..
            } if a == action => Some(title),
            _ => None,
        })
        .unwrap_or_default();
    let title = state.title.unwrap_or_else(|| fallback.to_string());
    if let Ok(t) = cf_string(&title) {
        // SAFETY: `item` is an NSMenuItem; setTitle: copies the string; setState: takes an
        // NSControlStateValue (NSInteger).
        unsafe {
            msg!((), item, "setTitle:", *const c_void => t.ptr());
            msg!((), item, "setState:", isize => isize::from(state.checked));
        }
    }
    state.enabled
}

/// A new NSMenuItem, retained once (the caller releases it after adding it to a menu).
fn new_item(title: &str, action: Sel, key: Option<menu::Key>) -> Result<Id, Error> {
    let t = cf_string(title)?;
    let k = cf_string(key.map_or("", |k| k.key))?;
    let mask = key.map_or(0usize, |k| {
        (usize::from(k.cmd) << 20) | (usize::from(k.alt) << 19) | (usize::from(k.shift) << 17)
    });
    // SAFETY: plain construction; the title and key strings are copied by the item.
    unsafe {
        let item = msg!(
            Id,
            msg!(Id, class("NSMenuItem\0"), "alloc"),
            "initWithTitle:action:keyEquivalent:",
            *const c_void => t.ptr(),
            Sel => action,
            *const c_void => k.ptr()
        );
        msg!((), item, "setKeyEquivalentModifierMask:", usize => mask);
        Ok(item)
    }
}

fn new_menu(title: &str) -> Result<Id, Error> {
    let t = cf_string(title)?;
    // SAFETY: plain construction; the title is copied.
    unsafe {
        Ok(msg!(
            Id,
            msg!(Id, class("NSMenu\0"), "alloc"),
            "initWithTitle:",
            *const c_void => t.ptr()
        ))
    }
}

fn build_menus(app: Id, name: &str, delegate: Id) -> Result<(), Error> {
    let main = new_menu("")?;
    for m in menu::menu_bar(name) {
        let sub = new_menu(&m.title)?;
        for item in &m.items {
            let made = match item {
                menu::Item::Separator => {
                    // SAFETY: separatorItem returns an autoreleased item the menu retains.
                    unsafe {
                        let s = msg!(Id, class("NSMenuItem\0"), "separatorItem");
                        msg!((), sub, "addItem:", Id => s);
                    }
                    continue;
                }
                menu::Item::App { title, action, key } => {
                    new_item(title, sel(menu::selector(*action)), *key)?
                }
                menu::Item::System {
                    title,
                    selector,
                    key,
                } => new_item(title, sel(selector), *key)?,
                menu::Item::Open => {
                    let it = new_item(
                        "Open\u{2026}",
                        sel("exodusOpen:\0"),
                        Some(menu::Key {
                            key: "o",
                            cmd: true,
                            shift: false,
                            alt: false,
                        }),
                    )?;
                    // SAFETY: `it` is an NSMenuItem; the delegate lives for the process.
                    unsafe { msg!((), it, "setTarget:", Id => delegate) };
                    it
                }
                menu::Item::Import => {
                    let it = new_item(
                        "Import\u{2026}",
                        sel("exodusImport:\0"),
                        Some(menu::Key {
                            key: "i",
                            cmd: true,
                            shift: false,
                            alt: false,
                        }),
                    )?;
                    // SAFETY: `it` is an NSMenuItem; the delegate lives for the process.
                    unsafe { msg!((), it, "setTarget:", Id => delegate) };
                    it
                }
                menu::Item::Recent => {
                    let it = new_item("Open Recent", ptr::null_mut(), None)?;
                    let recent = new_menu("Open Recent")?;
                    // SAFETY: both are fresh objects; the menu keeps a weak delegate, which
                    // lives for the process; setSubmenu: retains the submenu.
                    unsafe {
                        msg!((), recent, "setDelegate:", Id => delegate);
                        msg!((), it, "setSubmenu:", Id => recent);
                        msg!((), recent, "release");
                    }
                    it
                }
            };
            // SAFETY: `made` is a fresh item retained once; the menu retains it too.
            unsafe {
                msg!((), sub, "addItem:", Id => made);
                msg!((), made, "release");
            }
        }
        let top = new_item(&m.title, ptr::null_mut(), None)?;
        // SAFETY: plain AppKit calls on fresh objects; the menus retain what is added and we
        // release our own counts.
        unsafe {
            msg!((), top, "setSubmenu:", Id => sub);
            msg!((), main, "addItem:", Id => top);
            match m.role {
                menu::Role::Windows => msg!((), app, "setWindowsMenu:", Id => sub),
                menu::Role::Help => msg!((), app, "setHelpMenu:", Id => sub),
                menu::Role::Plain => {}
            }
            msg!((), top, "release");
            msg!((), sub, "release");
        }
    }
    // SAFETY: `app` is NSApp; it retains the main menu.
    unsafe {
        msg!((), app, "setMainMenu:", Id => main);
        msg!((), main, "release");
    }
    Ok(())
}

fn document_controller() -> Id {
    // SAFETY: NSDocumentController's shared instance; created on first use.
    unsafe {
        msg!(
            Id,
            class("NSDocumentController\0"),
            "sharedDocumentController"
        )
    }
}

/// Elements of an NSArray.
fn array_items(arr: Id) -> Vec<Id> {
    if arr.is_null() {
        return Vec::new();
    }
    // SAFETY: `arr` is an NSArray; indices stay below its count.
    unsafe {
        let n = msg!(usize, arr, "count");
        (0..n)
            .map(|i| msg!(Id, arr, "objectAtIndex:", usize => i))
            .collect()
    }
}

fn url_path(url: Id) -> Option<PathBuf> {
    if url.is_null() {
        return None;
    }
    // SAFETY: `url` is an NSURL; `path` is an NSString or nil.
    let p = ns_string(unsafe { msg!(Id, url, "path") });
    (!p.is_empty()).then(|| PathBuf::from(p))
}

/// The Open Recent submenu is rebuilt from the system's list each time it opens.
extern "C" fn menu_needs_update(this: Id, _sel: Sel, menu: Id) {
    let dc = document_controller();
    // SAFETY: `menu` is the Open Recent NSMenu; `dc` the shared document controller, whose
    // recentDocumentURLs is an NSArray of NSURL.
    let urls = unsafe {
        msg!((), menu, "removeAllItems");
        array_items(msg!(Id, dc, "recentDocumentURLs"))
    };
    for url in &urls {
        // SAFETY: `url` is an NSURL; lastPathComponent is an NSString.
        let name = ns_string(unsafe { msg!(Id, *url, "lastPathComponent") });
        let Ok(item) = new_item(&name, sel("exodusOpenRecent:\0"), None) else {
            continue;
        };
        // SAFETY: `item` is fresh; the item retains its represented object; the menu retains
        // the item, so our count is released.
        unsafe {
            msg!((), item, "setTarget:", Id => this);
            msg!((), item, "setRepresentedObject:", Id => *url);
            msg!((), menu, "addItem:", Id => item);
            msg!((), item, "release");
        }
    }
    // SAFETY: as above; clearRecentDocuments: is the document controller's own action.
    unsafe {
        if !urls.is_empty() {
            msg!((), menu, "addItem:", Id => msg!(Id, class("NSMenuItem\0"), "separatorItem"));
        }
        if let Ok(clear) = new_item("Clear Menu", sel("clearRecentDocuments:\0"), None) {
            msg!((), clear, "setTarget:", Id => dc);
            msg!((), menu, "addItem:", Id => clear);
            msg!((), clear, "release");
        }
    }
}

extern "C" fn open_recent(_this: Id, _sel: Sel, sender: Id) {
    // SAFETY: `sender` is the NSMenuItem whose represented object is the NSURL set above.
    let url = unsafe { msg!(Id, sender, "representedObject") };
    if let Some(p) = url_path(url) {
        open_path(&p);
    }
}

extern "C" fn open_action(_this: Id, _sel: Sel, _sender: Id) {
    run_open_panel();
}

/// File > Import...: the open panel for data files; the key window gets what was chosen.
extern "C" fn import_action(_this: Id, _sel: Sel, _sender: Id) {
    // SAFETY: NSOpenPanel and UTType are used on the main thread as documented; the URLs are
    // copied into paths before the pool drains.
    let paths = unsafe {
        let panel = msg!(Id, class("NSOpenPanel\0"), "openPanel");
        if panel.is_null() {
            return;
        }
        msg!((), panel, "setCanChooseFiles:", bool => true);
        msg!((), panel, "setCanChooseDirectories:", bool => false);
        msg!((), panel, "setAllowsMultipleSelection:", bool => true);
        let types = msg!(Id, class("NSMutableArray\0"), "array");
        let ut = class("UTType\0");
        if !ut.is_null() {
            let exts = LAUNCH.with(|l| {
                l.borrow()
                    .as_ref()
                    .map(|l| l.import_extensions.clone())
                    .unwrap_or_default()
            });
            for ext in exts {
                if let Ok(e) = cf_string(&ext) {
                    let t = msg!(Id, ut, "typeWithFilenameExtension:", *const c_void => e.ptr());
                    if !t.is_null() {
                        msg!((), types, "addObject:", Id => t);
                    }
                }
            }
            if msg!(usize, types, "count") > 0 {
                msg!((), panel, "setAllowedContentTypes:", Id => types);
            }
        }
        // NSModalResponseOK.
        if msg!(isize, panel, "runModal") != 1 {
            return;
        }
        array_items(msg!(Id, panel, "URLs"))
            .into_iter()
            .filter_map(url_path)
            .collect::<Vec<_>>()
    };
    if paths.is_empty() {
        return;
    }
    // SAFETY: the shared application's key window is nil or one of our windows.
    let window = unsafe { msg!(Id, shared_app(), "keyWindow") };
    if let Some(view) = view_of_window(window) {
        dispatch(view, Event::Files(paths));
    }
}

// -- documents ---------------------------------------------------------------------------------

fn extensions() -> Vec<String> {
    LAUNCH.with(|l| {
        l.borrow()
            .as_ref()
            .map(|l| l.extensions.clone())
            .unwrap_or_default()
    })
}

fn imports(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    LAUNCH.with(|l| {
        l.borrow()
            .as_ref()
            .is_some_and(|l| l.import_extensions.contains(&ext))
    })
}

fn takes(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    extensions().contains(&ext)
}

/// The native open panel, showing only the files the application opens.
fn run_open_panel() {
    // SAFETY: NSOpenPanel and UTType are used on the main thread as documented; every object
    // here is autoreleased or owned by AppKit, and the URLs are copied into paths before the
    // pool drains.
    let paths = unsafe {
        let panel = msg!(Id, class("NSOpenPanel\0"), "openPanel");
        if panel.is_null() {
            return;
        }
        msg!((), panel, "setCanChooseFiles:", bool => true);
        msg!((), panel, "setCanChooseDirectories:", bool => false);
        msg!((), panel, "setAllowsMultipleSelection:", bool => true);
        let types = msg!(Id, class("NSMutableArray\0"), "array");
        let ut = class("UTType\0");
        if !ut.is_null() {
            for ext in extensions() {
                if let Ok(e) = cf_string(&ext) {
                    let t = msg!(Id, ut, "typeWithFilenameExtension:", *const c_void => e.ptr());
                    if !t.is_null() {
                        msg!((), types, "addObject:", Id => t);
                    }
                }
            }
            if msg!(usize, types, "count") > 0 {
                msg!((), panel, "setAllowedContentTypes:", Id => types);
            }
        }
        // NSModalResponseOK.
        if msg!(isize, panel, "runModal") != 1 {
            return;
        }
        array_items(msg!(Id, panel, "URLs"))
            .into_iter()
            .filter_map(url_path)
            .collect::<Vec<_>>()
    };
    for p in paths {
        open_path(&p);
    }
}

fn alert(message: &str, detail: &str) {
    let (Ok(m), Ok(d)) = (cf_string(message), cf_string(detail)) else {
        return;
    };
    // SAFETY: a fresh NSAlert on the main thread, run modally and released; the strings are
    // copied.
    unsafe {
        let a = msg!(Id, class("NSAlert\0"), "new");
        msg!((), a, "setMessageText:", *const c_void => m.ptr());
        msg!((), a, "setInformativeText:", *const c_void => d.ptr());
        msg!(isize, a, "runModal");
        msg!((), a, "release");
    }
}

fn note_recent(path: &Path) {
    let Ok(p) = cf_string(&path.to_string_lossy()) else {
        return;
    };
    // SAFETY: fileURLWithPath: returns an autoreleased NSURL; the document controller keeps
    // its own list.
    unsafe {
        let url = msg!(Id, class("NSURL\0"), "fileURLWithPath:", *const c_void => p.ptr());
        if !url.is_null() {
            msg!((), document_controller(), "noteNewRecentDocumentURL:", Id => url);
        }
    }
}

/// Built-in windows have no on-disk identity. Neither enters Open Recent.
fn open_builtin(welcome: bool) {
    use exodus_shell::Open;
    let target = if welcome {
        Open::Welcome
    } else {
        Open::Example
    };
    let made = OPENER.with(|o| o.borrow_mut().as_mut().map(|f| f(target)));
    match made {
        Some(Ok(host)) => {
            let _ = open_window(host, None, welcome);
        }
        Some(Err(e)) => alert("Exodus", &e),
        None => {}
    }
}

/// Opens `path` in a window of its own, or brings its window forward when it is open already.
pub fn open_path(path: &Path) {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let open = WINDOWS.with(|w| {
        w.borrow()
            .iter()
            .find(|x| x.path.as_deref() == Some(path.as_path()))
            .map(|x| x.window)
    });
    if let Some(window) = open {
        // SAFETY: `window` is one of our live windows.
        unsafe { msg!((), window, "makeKeyAndOrderFront:", Id => ptr::null_mut()) };
        return;
    }
    let made = OPENER.with(|o| {
        o.borrow_mut()
            .as_mut()
            .map(|f| f(exodus_shell::Open::File(&path)))
    });
    match made {
        None => {}
        Some(Ok(host)) => {
            if open_window(host, Some(path.clone()), false).is_ok() {
                note_recent(&path);
            }
        }
        Some(Err(e)) => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            );
            alert(&format!("\u{201c}{name}\u{201d} cannot be opened"), &e);
        }
    }
}

extern "C" fn open_urls(_this: Id, _sel: Sel, _app: Id, urls: Id) {
    for p in array_items(urls).into_iter().filter_map(url_path) {
        open_path(&p);
    }
}

extern "C" fn did_finish_launching(_this: Id, _sel: Sel, _note: Id) {
    let empty = WINDOWS.with(|w| w.borrow().is_empty());
    let welcome = LAUNCH.with(|l| l.borrow().as_ref().is_some_and(|l| l.welcome_if_empty));
    if empty && welcome {
        open_builtin(true);
    }
}

// -- dropping files on a window --------------------------------------------------------------

fn dragged_paths(info: Id) -> Vec<PathBuf> {
    // SAFETY: `info` is an NSDraggingInfo; its pasteboard reads NSURL objects with the
    // file-URLs-only option, an NSDictionary of a constant NSString key and an NSNumber.
    let urls = unsafe {
        let pb = msg!(Id, info, "draggingPasteboard");
        if pb.is_null() {
            return Vec::new();
        }
        let classes = msg!(Id, class("NSArray\0"), "arrayWithObject:", Class => class("NSURL\0"));
        let yes = msg!(Id, class("NSNumber\0"), "numberWithBool:", bool => true);
        let opts = msg!(
            Id,
            class("NSDictionary\0"),
            "dictionaryWithObject:forKey:",
            Id => yes,
            Id => NSPasteboardURLReadingFileURLsOnlyKey
        );
        msg!(Id, pb, "readObjectsForClasses:options:", Id => classes, Id => opts)
    };
    array_items(urls)
        .into_iter()
        .filter_map(url_path)
        .filter(|p| takes(p) || imports(p))
        .collect()
}

extern "C" fn dragging_entered(_this: Id, _sel: Sel, info: Id) -> usize {
    // NSDragOperationCopy, or none.
    if dragged_paths(info).is_empty() { 0 } else { 1 }
}

extern "C" fn perform_drag(this: Id, _sel: Sel, info: Id) -> bool {
    let paths = dragged_paths(info);
    let (documents, data): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.iter().cloned().partition(|p| takes(p));
    for p in &documents {
        open_path(p);
    }
    if !data.is_empty() {
        dispatch(this, Event::Files(data));
    }
    !paths.is_empty()
}

// -- window delegate -------------------------------------------------------------------------

fn view_of_window(window: Id) -> Option<Id> {
    WINDOWS.with(|w| {
        w.try_borrow()
            .ok()?
            .iter()
            .find(|x| x.window == window)
            .map(|x| x.view)
    })
}

extern "C" fn window_did_resize(_this: Id, _sel: Sel, note: Id) {
    // SAFETY: `note` is an NSNotification whose object is the window.
    let window = unsafe { msg!(Id, note, "object") };
    if let Some(view) = view_of_window(window) {
        dispatch(view, Event::Resize(view_size(view)));
    }
}

/// The close button, Close Window and Close Tab with no tab ask the application first: a
/// document with unsaved changes stays open while it asks the person.
extern "C" fn window_should_close(_this: Id, _sel: Sel, window: Id) -> bool {
    // A window not ours (no document) closes; one whose state cannot be reached now (a
    // callback inside another) stays open rather than closing without asking.
    let Ok(view) = WINDOWS.with(|w| {
        w.try_borrow()
            .map(|g| g.iter().find(|x| x.window == window).map(|x| x.view))
    }) else {
        return false;
    };
    let Some(view) = view else {
        return true;
    };
    let ok = with_win(view, |w| w.host.should_close()).unwrap_or(false);
    if !ok {
        redraw(view);
        sync_clock(view);
        after_input(view);
    }
    ok
}

/// Quitting with unsaved changes: the first window that holds some comes forward and asks;
/// quitting goes on once it closes (`after_input`), and stops if the person cancels.
extern "C" fn should_terminate(_this: Id, _sel: Sel, _app: Id) -> usize {
    let first = WINDOWS.with(|w| {
        w.try_borrow().ok().map(|g| {
            g.iter()
                .find(|x| x.host.needs_asking())
                .map(|x| (x.window, x.view))
        })
    });
    // The windows cannot be asked now (a callback inside another): do not quit unasked.
    let Some(first) = first else {
        QUITTING.with(|q| q.set(false));
        // NSTerminateCancel.
        return 0;
    };
    let Some((window, view)) = first else {
        QUITTING.with(|q| q.set(false));
        // NSTerminateNow.
        return 1;
    };
    QUITTING.with(|q| q.set(true));
    // SAFETY: `window` is one of our live windows.
    unsafe { msg!((), window, "makeKeyAndOrderFront:", Id => ptr::null_mut()) };
    if with_win(view, |w| w.host.should_close()) == Some(true) {
        // Nothing to ask after all: close it and quit again.
        perform_later(window, "close\0");
        perform_later(shared_app(), "terminate:\0");
    } else {
        redraw(view);
        sync_clock(view);
        after_input(view);
    }
    // NSTerminateCancel.
    0
}

/// A closing window drops its application state and is released once AppKit is done with it.
extern "C" fn window_will_close(_this: Id, _sel: Sel, note: Id) {
    // SAFETY: `note` is an NSNotification whose object is the window.
    let window = unsafe { msg!(Id, note, "object") };
    let gone = WINDOWS.with(|w| {
        let mut g = w.try_borrow_mut().ok()?;
        let i = g.iter().position(|x| x.window == window)?;
        Some(g.remove(i))
    });
    if let Some(win) = gone {
        // SAFETY: the window is ours and still alive during this notification; it no longer
        // needs a delegate, and autorelease gives back the count `alloc` gave us once AppKit
        // has finished closing it.
        unsafe {
            msg!((), win.window, "setDelegate:", Id => ptr::null_mut());
            msg!(Id, win.window, "autorelease");
        }
        end_clock(win.clock);
        drop(win.host);
    }
}

// -- classes ---------------------------------------------------------------------------------

fn make_view_class() -> Class {
    let (cls, fresh) = subclass("NSView\0", "ExodusView\0");
    if fresh {
        add_method!(cls, "exodusFrame:", "v@:@", frame_tick, EvFn);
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
        add_method!(
            cls,
            "view:stringForToolTip:point:userData:",
            "@@:@q{CGPoint=dd}^v",
            tool_tip,
            extern "C" fn(Id, Sel, Id, isize, CGPoint, *mut c_void) -> Id
        );
        add_method!(cls, "scrollWheel:", "v@:@", scroll_wheel, EvFn);
        add_method!(cls, "magnifyWithEvent:", "v@:@", magnify, EvFn);
        add_method!(cls, "keyDown:", "v@:@", key_down, EvFn);
        // NSTextInputClient.
        add_method!(
            cls,
            "insertText:replacementRange:",
            "v@:@{_NSRange=QQ}",
            insert_text,
            extern "C" fn(Id, Sel, Id, NSRange)
        );
        add_method!(
            cls,
            "setMarkedText:selectedRange:replacementRange:",
            "v@:@{_NSRange=QQ}{_NSRange=QQ}",
            set_marked_text,
            extern "C" fn(Id, Sel, Id, NSRange, NSRange)
        );
        add_method!(
            cls,
            "unmarkText",
            "v@:",
            unmark_text,
            extern "C" fn(Id, Sel)
        );
        add_method!(
            cls,
            "selectedRange",
            "{_NSRange=QQ}@:",
            selected_range,
            extern "C" fn(Id, Sel) -> NSRange
        );
        add_method!(
            cls,
            "markedRange",
            "{_NSRange=QQ}@:",
            marked_range,
            extern "C" fn(Id, Sel) -> NSRange
        );
        add_method!(
            cls,
            "hasMarkedText",
            "B@:",
            has_marked_text,
            extern "C" fn(Id, Sel) -> bool
        );
        add_method!(
            cls,
            "attributedSubstringForProposedRange:actualRange:",
            "@@:{_NSRange=QQ}^{_NSRange=QQ}",
            attributed_substring,
            extern "C" fn(Id, Sel, NSRange, *mut NSRange) -> Id
        );
        add_method!(
            cls,
            "validAttributesForMarkedText",
            "@@:",
            valid_attributes,
            extern "C" fn(Id, Sel) -> Id
        );
        add_method!(
            cls,
            "firstRectForCharacterRange:actualRange:",
            "{CGRect={CGPoint=dd}{CGSize=dd}}@:{_NSRange=QQ}^{_NSRange=QQ}",
            first_rect,
            extern "C" fn(Id, Sel, NSRange, *mut NSRange) -> CGRect
        );
        add_method!(
            cls,
            "characterIndexForPoint:",
            "Q@:{CGPoint=dd}",
            character_index,
            extern "C" fn(Id, Sel, CGPoint) -> usize
        );
        add_method!(
            cls,
            "doCommandBySelector:",
            "v@::",
            do_command,
            extern "C" fn(Id, Sel, Sel)
        );
        // The application's menu items.
        for a in Action::ALL {
            add_method(
                cls,
                menu::selector(a),
                // SAFETY: fn pointers of the same size; the runtime calls it as `v@:@`, which
                // matches its type.
                unsafe { std::mem::transmute::<EvFn, Imp>(menu_action) },
                "v@:@\0",
            );
        }
        add_method!(
            cls,
            "validateMenuItem:",
            "B@:@",
            validate_menu_item,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        // Files dropped on the window.
        add_method!(
            cls,
            "draggingEntered:",
            "Q@:@",
            dragging_entered,
            extern "C" fn(Id, Sel, Id) -> usize
        );
        add_method!(
            cls,
            "draggingUpdated:",
            "Q@:@",
            dragging_entered,
            extern "C" fn(Id, Sel, Id) -> usize
        );
        add_method!(
            cls,
            "performDragOperation:",
            "B@:@",
            perform_drag,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        // SAFETY: the protocol is AppKit's, looked up by its nul-terminated name; declaring it
        // is what makes AppKit give the view an input context.
        unsafe {
            let proto = objc_getProtocol(c"NSTextInputClient".as_ptr());
            if !proto.is_null() {
                class_addProtocol(cls, proto);
            }
        }
        // SAFETY: the class is fully set up.
        unsafe { objc_registerClassPair(cls) };
    }
    cls
}

fn make_delegate_class() -> Class {
    let (cls, fresh) = subclass("NSObject\0", "ExodusDelegate\0");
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
            "windowWillClose:",
            "v@:@",
            window_will_close,
            extern "C" fn(Id, Sel, Id)
        );
        add_method!(
            cls,
            "windowShouldClose:",
            "B@:@",
            window_should_close,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        add_method!(
            cls,
            "applicationShouldTerminate:",
            "Q@:@",
            should_terminate,
            extern "C" fn(Id, Sel, Id) -> usize
        );
        add_method!(
            cls,
            "applicationShouldTerminateAfterLastWindowClosed:",
            "B@:@",
            yes_arg,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        add_method!(
            cls,
            "applicationShouldOpenUntitledFile:",
            "B@:@",
            no_arg,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        add_method!(
            cls,
            "applicationSupportsSecureRestorableState:",
            "B@:@",
            yes_arg,
            extern "C" fn(Id, Sel, Id) -> bool
        );
        add_method!(
            cls,
            "application:openURLs:",
            "v@:@@",
            open_urls,
            extern "C" fn(Id, Sel, Id, Id)
        );
        add_method!(
            cls,
            "applicationDidFinishLaunching:",
            "v@:@",
            did_finish_launching,
            extern "C" fn(Id, Sel, Id)
        );
        add_method!(cls, "exodusOpen:", "v@:@", open_action, EvFn);
        add_method!(cls, "exodusImport:", "v@:@", import_action, EvFn);
        add_method!(cls, "exodusOpenRecent:", "v@:@", open_recent, EvFn);
        add_method!(cls, "menuNeedsUpdate:", "v@:@", menu_needs_update, EvFn);
        add_method!(
            cls,
            "applicationDidBecomeActive:",
            "v@:@",
            did_become_active,
            EvFn
        );
        add_method!(
            cls,
            "exodusDisplayOptionsChanged:",
            "v@:@",
            display_options_changed,
            EvFn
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

/// Opens a window for `host`, showing the document at `path` if there is one.
fn open_window(host: Box<dyn Host>, path: Option<PathBuf>, welcome: bool) -> Result<Id, Error> {
    let size = host.initial_size();
    let title_cf = cf_string(&host.title())?;
    let file_type = cf_string("public.file-url")?;
    let view_class = make_view_class();
    let delegate = DELEGATE.with(Cell::get);
    let frame = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: size.width,
            height: size.height,
        },
    };
    // SAFETY: AppKit window setup on the main thread, in the order AppKit documents. The
    // window keeps the count `alloc` gave it until it closes (`window_will_close` gives it
    // back); the view is retained by the window, so our own count is released.
    let (window, view) = unsafe {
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
        // The entire custom view is a keyboard-operated group. The AX value
        // changes with the actual control, selection or dialog.
        msg!((), view, "setAccessibilityElement:", bool => true);
        msg!((), view, "setAccessibilityRole:", Id => NSAccessibilityGroupRole);
        msg!((), view, "setAccessibilityLabel:", *const c_void => title_cf.ptr());
        // One tooltip rect over the whole view; the application answers per point.
        let all = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: 100_000.0,
                height: 100_000.0,
            },
        };
        msg!(
            isize,
            view,
            "addToolTipRect:owner:userData:",
            CGRect => all,
            Id => view,
            *mut c_void => ptr::null_mut()
        );
        msg!((), view, "release");
        msg!((), window, "setDelegate:", Id => delegate);
        msg!((), window, "setAcceptsMouseMovedEvents:", bool => true);
        msg!(bool, window, "makeFirstResponder:", Id => view);
        let types =
            msg!(Id, class("NSArray\0"), "arrayWithObject:", *const c_void => file_type.ptr());
        msg!((), view, "registerForDraggedTypes:", Id => types);
        // The first window is centred, every later one cascades from the one before.
        let from = match CASCADE.with(Cell::get) {
            Some(p) => p,
            None => {
                msg!((), window, "center");
                CGPoint::default()
            }
        };
        let next = msg!(CGPoint, window, "cascadeTopLeftFromPoint:", CGPoint => from);
        CASCADE.with(|c| c.set(Some(next)));
        (window, view)
    };
    WINDOWS.with(|w| {
        w.borrow_mut().push(Win {
            welcome,
            window,
            view,
            path,
            host,
            accessibility: String::new(),
            marked: None,
            clock: Clock::None,
            edited: false,
        })
    });
    dispatch(view, Event::AppearanceChanged(appearance_of(view)));
    dispatch(view, Event::ReduceMotionChanged(reduce_motion()));
    dispatch(view, Event::DisplayOptionsChanged(display_options()));
    dispatch(view, Event::Resize(view_size(view)));
    // SAFETY: `window` is live; a nil sender is allowed.
    unsafe { msg!((), window, "makeKeyAndOrderFront:", Id => ptr::null_mut()) };
    // Retire the welcome window only once a document opens successfully.
    if !welcome {
        WINDOWS.with(|w| {
            if let Some(home) = w.borrow_mut().iter_mut().find(|win| win.welcome) {
                home.welcome = false;
                perform_later(home.window, "close\0");
            }
        });
    }
    Ok(window)
}

/// Sets up the application and its menus, opens a window for each of `initial` (with the path
/// of its document), and runs the event loop. `opener` makes the windows of files opened later
/// (the open panel, Open Recent, the Finder, the Dock, a drop). Returns only if the loop stops;
/// quitting ends the process.
pub fn run(
    launch: Launch,
    opener: Option<Opener>,
    initial: Vec<(Option<PathBuf>, Box<dyn Host>)>,
) -> Result<(), Error> {
    let delegate_class = make_delegate_class();
    make_view_class();
    // SAFETY: AppKit setup on the main thread; the delegate lives for the whole process (NSApp
    // keeps only a weak reference).
    let pool = unsafe {
        let pool = msg!(Id, class("NSAutoreleasePool\0"), "new");
        let app = shared_app();
        msg!(bool, app, "setActivationPolicy:", isize => 0);
        let delegate = msg!(Id, msg!(Id, delegate_class, "alloc"), "init");
        DELEGATE.with(|d| d.set(delegate));
        build_menus(app, &launch.name, delegate)?;
        msg!((), app, "setDelegate:", Id => delegate);
        // Accessibility display changes are announced on the workspace's own notification centre.
        let ws = msg!(Id, class("NSWorkspace\0"), "sharedWorkspace");
        let center = msg!(Id, ws, "notificationCenter");
        msg!(
            (),
            center,
            "addObserver:selector:name:object:",
            Id => delegate,
            Sel => sel("exodusDisplayOptionsChanged:\0"),
            Id => NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            Id => ptr::null_mut()
        );
        pool
    };
    LAUNCH.with(|l| *l.borrow_mut() = Some(launch));
    OPENER.with(|o| *o.borrow_mut() = opener);
    for (path, host) in initial {
        let path = path.map(|p| p.canonicalize().unwrap_or(p));
        if let Some(p) = &path {
            note_recent(p);
        }
        open_window(host, path, false)?;
    }
    // SAFETY: as above; `run` returns only when the application stops.
    unsafe {
        let app = shared_app();
        msg!((), app, "activateIgnoringOtherApps:", bool => true);
        msg!((), app, "run");
        msg!((), pool, "drain");
    }
    Ok(())
}
