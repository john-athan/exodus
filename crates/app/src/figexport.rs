//! Exporting a graph at a journal width: what a file holds for a format, a width in millimetres
//! and a resolution. The page is the laid out scene on white, as on screen in the light theme,
//! never the window around it. Vector formats keep text as text; the size is the page's width
//! in millimetres, its height follows the page's aspect.

use crate::platform::{Raster, render_pdf, render_png, render_raster};
use exodus_scene::{Color, Item, SHIFT_SCALE, Scene, Shift};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FigFormat {
    Pdf,
    Svg,
    Png,
    Tiff,
}

impl FigFormat {
    pub const ALL: [FigFormat; 4] = [
        FigFormat::Pdf,
        FigFormat::Svg,
        FigFormat::Png,
        FigFormat::Tiff,
    ];

    pub fn ext(self) -> &'static str {
        match self {
            FigFormat::Pdf => "pdf",
            FigFormat::Svg => "svg",
            FigFormat::Png => "png",
            FigFormat::Tiff => "tiff",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FigFormat::Pdf => "PDF",
            FigFormat::Svg => "SVG",
            FigFormat::Png => "PNG",
            FigFormat::Tiff => "TIFF",
        }
    }

    pub fn raster(self) -> bool {
        matches!(self, FigFormat::Png | FigFormat::Tiff)
    }

    pub fn parse(s: &str) -> Option<FigFormat> {
        FigFormat::ALL.into_iter().find(|f| {
            f.ext() == s.to_lowercase() || (s.eq_ignore_ascii_case("tif") && *f == FigFormat::Tiff)
        })
    }
}

/// Journal column widths in millimetres.
pub const PRESETS: [(&str, f64); 3] = [
    ("Single column", 85.0),
    ("1.5 column", 114.0),
    ("Double column", 174.0),
];

/// The resolutions offered for raster formats.
pub const DPIS: [u32; 3] = [300, 600, 1200];

/// Smaller widths are refused: a page under 20 mm is a mistake, over 1000 mm a runaway.
pub const WIDTH_RANGE: (f64, f64) = (20.0, 1000.0);

/// Text at or below this size in print is called hard to read.
pub const SMALL_PT: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub format: FigFormat,
    pub width_mm: f64,
    pub dpi: u32,
    /// No page behind the graph: not white, and not the page colour the graph names.
    pub transparent: bool,
}

impl Default for Spec {
    fn default() -> Spec {
        Spec {
            format: FigFormat::Pdf,
            width_mm: PRESETS[0].1,
            dpi: DPIS[0],
            transparent: false,
        }
    }
}

pub fn mm_to_pt(mm: f64) -> f64 {
    mm / 25.4 * 72.0
}

/// The page as exported: the scene on white unless the graph names its own page colour.
pub fn page(scene: &Scene) -> Scene {
    let mut s = scene.clone();
    s.background.get_or_insert(Color::WHITE);
    s
}

fn valid(scene: &Scene, spec: &Spec) -> Result<(), String> {
    if !(scene.width > 0.0
        && scene.height > 0.0
        && scene.width.is_finite()
        && scene.height.is_finite())
    {
        return Err("the page has no size".into());
    }
    if !(WIDTH_RANGE.0..=WIDTH_RANGE.1).contains(&spec.width_mm) {
        return Err(format!(
            "a width of {} mm is outside {} to {} mm",
            spec.width_mm, WIDTH_RANGE.0, WIDTH_RANGE.1
        ));
    }
    if spec.format.raster() && !(72..=2400).contains(&spec.dpi) {
        return Err(format!("{} dpi is outside 72 to 2400", spec.dpi));
    }
    Ok(())
}

/// Page height in millimetres for `width_mm`.
pub fn height_mm(scene: &Scene, width_mm: f64) -> f64 {
    width_mm * scene.height / scene.width
}

/// The size of a raster file in pixels.
pub fn pixels(scene: &Scene, spec: &Spec) -> (usize, usize) {
    let w = (spec.width_mm / 25.4 * f64::from(spec.dpi))
        .round()
        .max(1.0);
    let h = (height_mm(scene, spec.width_mm) / 25.4 * f64::from(spec.dpi))
        .round()
        .max(1.0);
    (w as usize, h as usize)
}

/// The size in points of the smallest text on the page when the page is `width_mm` wide, or
/// `None` without text. Sub- and superscripts count at their reduced size.
pub fn smallest_text_pt(scene: &Scene, width_mm: f64) -> Option<f64> {
    let k = mm_to_pt(width_mm) / scene.width;
    scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text { runs, .. } => Some(runs),
            _ => None,
        })
        .flatten()
        .filter(|r| !r.text.trim().is_empty())
        .map(|r| {
            r.size
                * match r.shift {
                    Shift::None => 1.0,
                    Shift::Super | Shift::Sub => SHIFT_SCALE,
                }
                * k
        })
        .reduce(f64::min)
}

/// The SVG with its width and height in millimetres (the view box stays in points).
fn svg(scene: &Scene, spec: &Spec) -> Vec<u8> {
    let text = exodus_plot::to_svg(scene);
    let (w, h) = (
        exodus_plot::svg_number(scene.width),
        exodus_plot::svg_number(scene.height),
    );
    let from = format!("width=\"{w}\" height=\"{h}\" viewBox");
    let to = format!(
        "width=\"{}mm\" height=\"{}mm\" viewBox",
        exodus_plot::svg_number(spec.width_mm),
        exodus_plot::svg_number(height_mm(scene, spec.width_mm))
    );
    text.replacen(&from, &to, 1).into_bytes()
}

/// The file for `spec`.
pub fn export(scene: &Scene, spec: &Spec) -> Result<Vec<u8>, String> {
    valid(scene, spec)?;
    let mut scene = page(scene);
    if spec.transparent {
        scene.background = None;
    }
    let w_pt = mm_to_pt(spec.width_mm);
    let h_pt = w_pt * scene.height / scene.width;
    match spec.format {
        FigFormat::Svg => Ok(svg(&scene, spec)),
        FigFormat::Pdf => render_pdf(&scene, w_pt, h_pt).map_err(|e| e.to_string()),
        FigFormat::Png | FigFormat::Tiff => {
            let (w, h) = pixels(&scene, spec);
            let kind = if spec.format == FigFormat::Png {
                Raster::Png
            } else {
                Raster::Tiff
            };
            render_raster(&scene, w, h, f64::from(spec.dpi), kind).map_err(|e| e.to_string())
        }
    }
}

/// What Copy Graph puts on the pasteboard: the PDF at the page's own size, and a PNG at three
/// pixels per point, which Keynote, Word and the like take as they like.
pub fn pasteboard_items(scene: &Scene) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    if !(scene.width > 0.0 && scene.height > 0.0) {
        return Err("the page has no size".into());
    }
    let scene = page(scene);
    let png = render_png(&scene, 3.0).map_err(|e| e.to_string())?;
    // A page cannot make a PDF (it cannot read the fonts' outlines): the PNG goes alone.
    if crate::platform::WEB {
        return Ok(vec![("public.png", png)]);
    }
    let pdf = render_pdf(&scene, scene.width, scene.height).map_err(|e| e.to_string())?;
    Ok(vec![("com.adobe.pdf", pdf), ("public.png", png)])
}

/// A file name for a graph: its long name, else its short name, with the characters a file
/// name cannot hold replaced.
pub fn file_stem(label: &str, name: &str) -> String {
    let base = if label.trim().is_empty() { name } else { label };
    let s: String = base
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | ':' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim_matches('.').trim().to_string();
    if s.is_empty() { "graph".into() } else { s }
}

/// `1004 x 732 pixels at 300 dpi`, `85 x 62 mm`.
pub fn size_text(scene: &Scene, spec: &Spec) -> String {
    let h = height_mm(scene, spec.width_mm);
    let mm = format!("{} x {} mm", trim(spec.width_mm), trim(h));
    if spec.format.raster() {
        let (w, hp) = pixels(scene, spec);
        format!("{mm}, {w} x {hp} pixels at {} dpi", spec.dpi)
    } else {
        mm
    }
}

/// A number with at most one decimal and no trailing `.0`.
pub fn trim(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_string)
}

/// `smallest text 6.2 pt`, with a warning when it is hard to read in print.
pub fn readability(scene: &Scene, width_mm: f64) -> Option<(String, bool)> {
    let pt = smallest_text_pt(scene, width_mm)?;
    let small = pt < SMALL_PT;
    let mut s = format!("Smallest text {pt:.1} pt at this width");
    if small {
        s.push_str(", hard to read in print");
    }
    Some((s, small))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_scene::{FontFamily, HAlign, Point, TextRun, VAlign};

    fn run(size: f64, shift: Shift) -> TextRun {
        TextRun {
            text: "x".into(),
            family: FontFamily::Sans,
            size,
            bold: false,
            italic: false,
            underline: false,
            shift,
            color: Color::BLACK,
        }
    }

    fn scene() -> Scene {
        Scene {
            width: 540.0,
            height: 405.0,
            background: None,
            items: vec![
                Item::Text {
                    at: Point { x: 10.0, y: 10.0 },
                    runs: vec![run(18.0, Shift::None), run(10.0, Shift::Sub)],
                    h: HAlign::Left,
                    v: VAlign::Baseline,
                    rotation: 0.0,
                },
                Item::Text {
                    at: Point { x: 10.0, y: 30.0 },
                    runs: vec![TextRun {
                        text: "  ".into(),
                        ..run(1.0, Shift::None)
                    }],
                    h: HAlign::Left,
                    v: VAlign::Baseline,
                    rotation: 0.0,
                },
            ],
        }
    }

    #[test]
    fn height_follows_the_aspect_and_pixels_follow_dpi() {
        let s = scene();
        assert!((height_mm(&s, 85.0) - 63.75).abs() < 1e-9);
        let spec = Spec {
            format: FigFormat::Png,
            width_mm: 85.0,
            dpi: 300,
            ..Spec::default()
        };
        assert_eq!(pixels(&s, &spec), (1004, 753));
        assert_eq!(
            size_text(&s, &spec),
            "85 x 63.8 mm, 1004 x 753 pixels at 300 dpi"
        );
    }

    #[test]
    fn smallest_text_counts_scripts_and_skips_blanks() {
        let s = scene();
        // 85 mm is 240.9 pt for a 540 pt page: 0.4462; a 10 pt subscript is 6.2 pt, drawn 2.77.
        let pt = smallest_text_pt(&s, 85.0).unwrap();
        assert!((pt - 10.0 * SHIFT_SCALE * mm_to_pt(85.0) / 540.0).abs() < 1e-9);
        let (text, small) = readability(&s, 85.0).unwrap();
        assert!(small && text.contains("hard to read"), "{text}");
        let (_, small) = readability(&s, 700.0).unwrap();
        assert!(!small);
    }

    #[test]
    fn the_svg_is_sized_in_millimetres_and_names_are_safe() {
        let spec = Spec {
            format: FigFormat::Svg,
            ..Spec::default()
        };
        let text = String::from_utf8(svg(&page(&scene()), &spec)).unwrap();
        assert!(
            text.contains("width=\"85mm\" height=\"63.75mm\" viewBox=\"0 0 540 405\""),
            "{text}"
        );
        assert_eq!(file_stem("", "Graph1"), "Graph1");
        assert_eq!(file_stem("Peak / fit: A", "Graph1"), "Peak _ fit_ A");
        assert_eq!(file_stem("..", ""), "graph");
    }

    fn be32(b: &[u8]) -> usize {
        u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize
    }

    #[test]
    fn the_files_have_the_size_that_was_asked() {
        let s = scene();
        let spec = |format, width_mm, dpi| Spec {
            format,
            width_mm,
            dpi,
            transparent: false,
        };
        // PDF: the media box is the width in points.
        let pdf = export(&s, &spec(FigFormat::Pdf, 85.0, 300)).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&pdf);
        let at = text.find("/MediaBox [0 0 ").expect("media box") + "/MediaBox [0 0 ".len();
        let mut nums = text[at..].split([' ', ']']);
        let w: f64 = nums.next().unwrap().parse().unwrap();
        let h: f64 = nums.next().unwrap().parse().unwrap();
        assert!((w - 85.0 / 25.4 * 72.0).abs() < 0.01, "{w}");
        assert!((h - w * 0.75).abs() < 0.01, "{h}");
        // PNG: IHDR holds the pixels for the width and dpi.
        let png = export(&s, &spec(FigFormat::Png, 114.0, 600)).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let (pw, ph) = (be32(&png[16..]), be32(&png[20..]));
        assert_eq!((pw, ph), pixels(&s, &spec(FigFormat::Png, 114.0, 600)));
        assert_eq!(pw, 2693);
        // TIFF starts with its byte order mark.
        let tiff = export(&s, &spec(FigFormat::Tiff, 85.0, 300)).unwrap();
        assert!(tiff.starts_with(b"II*\0") || tiff.starts_with(b"MM\0*"));
        // SVG: tags open and close.
        let svg = String::from_utf8(export(&s, &spec(FigFormat::Svg, 85.0, 300)).unwrap()).unwrap();
        assert!(svg.contains("width=\"85mm\"") && svg.trim_end().ends_with("</svg>"));
        // Copy Graph: both types.
        let items = pasteboard_items(&s).unwrap();
        assert_eq!(items[0].0, "com.adobe.pdf");
        assert_eq!(items[1].0, "public.png");
    }

    #[test]
    fn a_transparent_export_has_no_page_behind_the_graph() {
        let mut s = scene();
        s.background = Some(Color::WHITE);
        let svg = |transparent| {
            let spec = Spec {
                format: FigFormat::Svg,
                transparent,
                ..Spec::default()
            };
            String::from_utf8(export(&s, &spec).unwrap()).unwrap()
        };
        assert!(svg(false).contains("<rect"));
        assert!(!svg(true).contains("<rect"));
    }

    #[test]
    fn refuses_what_cannot_be_made() {
        let s = scene();
        let bad = Spec {
            width_mm: 5.0,
            ..Spec::default()
        };
        assert!(export(&s, &bad).is_err());
        let bad = Spec {
            format: FigFormat::Png,
            dpi: 10,
            ..Spec::default()
        };
        assert!(export(&s, &bad).is_err());
    }
}
