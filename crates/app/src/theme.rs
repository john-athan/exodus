//! The palette of the window chrome, light and dark, as named tokens.
//!
//! The paper stays white in both appearances and in higher contrast.
//! Display preferences affect only interface elements.

use exodus_scene::Color;

/// What the window follows: the system appearance, unless a setting overrides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    System,
    Light,
    Dark,
}

thread_local! {
    static DEFAULT: std::cell::Cell<Option<Mode>> = const { std::cell::Cell::new(None) };
}

impl Mode {
    /// New documents inherit a deliberate choice on the welcome screen.
    pub fn initial() -> Self {
        DEFAULT.with(|m| m.get()).unwrap_or_else(|| {
            Self::from_setting(std::env::var("EXODUS_APPEARANCE").ok().as_deref())
        })
    }

    pub fn toggle(&mut self, system_dark: bool) {
        *self = if self.dark(system_dark) {
            Mode::Light
        } else {
            Mode::Dark
        };
        #[cfg(not(target_arch = "wasm32"))]
        DEFAULT.with(|m| m.set(Some(*self)));
        // In the browser the page owns the choice. The next document gets
        // the latest page setting in its initial AppearanceChanged event.
        #[cfg(target_arch = "wasm32")]
        crate::platform::appearance(*self == Mode::Dark);
    }
    /// `EXODUS_APPEARANCE=light|dark` pins the palette; anything else follows the system.
    pub fn from_setting(s: Option<&str>) -> Mode {
        match s {
            Some("light") => Mode::Light,
            Some("dark") => Mode::Dark,
            _ => Mode::System,
        }
    }

    /// Whether the dark palette is in use, given what the system says.
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            Mode::System => system_dark,
            Mode::Light => false,
            Mode::Dark => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub contrast: bool,
    pub opaque: bool,
    pub selected: Color,
    pub selected_text: Color,
    pub link: Color,
    pub focus: Color,
    pub amber: Color,
    pub notice: Color,
    pub inset: Color,
    pub raised: Color,
    pub chrome: Color,
    pub well: Color,
    pub top: Color,
    /// Window ground, behind everything else.
    pub win: Color,
    /// Title strip, project tree, inspector, status bar, tab bars.
    pub side: Color,
    /// Worksheets and reports.
    pub panel: Color,
    /// Hairlines between regions, field borders.
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    /// Around the page of a figure.
    pub backdrop: Color,
    /// Input fields and pills.
    pub field: Color,
    pub accent: Color,
    /// Text and glyphs on an accent fill.
    pub on_accent: Color,
    /// Accent wash: selected rows, drop zones, graph glyphs.
    pub soft: Color,
    pub page_edge: Color,
    /// The drop shadow under the page, darkest layer.
    pub shadow: Color,
    pub ok_bg: Color,
    pub ok_fg: Color,
    pub warn: Color,
    /// Masked points: the cells' text of masked rows (Origin draws them red).
    pub masked: Color,
    /// The page: white in both palettes.
    pub page: Color,
}

pub const fn hex(v: u32) -> Color {
    Color {
        r: (v >> 16) as u8,
        g: (v >> 8) as u8,
        b: v as u8,
        a: 255,
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: f64) -> Color {
    Color {
        r,
        g,
        b,
        a: (a * 255.0 + 0.5) as u8,
    }
}

impl Theme {
    pub const LIGHT: Theme = Theme {
        contrast: false,
        opaque: false,
        dark: false,
        selected: hex(0xCDE2FF),
        selected_text: hex(0x064EAE),
        link: hex(0x075BCC),
        focus: hex(0x116AD9),
        amber: hex(0xFFF1D7),
        notice: hex(0xAF6510),
        inset: hex(0xF1F2F5),
        raised: hex(0xFFFFFF),
        chrome: hex(0xFCFCFE),
        well: hex(0xE8EBF1),
        top: hex(0xFBFBFD),
        win: hex(0xF4F5F8),
        side: hex(0xEBEFF5),
        panel: hex(0xFFFFFF),
        line: hex(0xDCDFE6),
        text: hex(0x1D1D20),
        muted: hex(0x60616A),
        backdrop: hex(0xEFF1F5),
        field: hex(0xFFFFFF),
        accent: hex(0x0064D6),
        on_accent: hex(0xFFFFFF),
        soft: hex(0xDCECFF),
        page_edge: hex(0xD7DAE3),
        shadow: rgba(0, 0, 0, 0.12),
        ok_bg: rgba(30, 140, 60, 0.12),
        ok_fg: hex(0x157449),
        warn: hex(0x885007),
        masked: hex(0xD32F2F),
        page: Color::WHITE,
    };

    pub const DARK: Theme = Theme {
        contrast: false,
        opaque: false,
        dark: true,
        selected: hex(0x214779),
        selected_text: hex(0xC1DEFF),
        link: hex(0x74B7FF),
        focus: hex(0x84BFFF),
        amber: hex(0x49321C),
        notice: hex(0xFFBF6A),
        inset: hex(0x2C2D31),
        raised: hex(0x54555B),
        chrome: hex(0x36373B),
        well: hex(0x38393F),
        top: hex(0x212225),
        win: hex(0x18191C),
        side: hex(0x23252A),
        panel: hex(0x25262A),
        line: hex(0x3A3C43),
        text: hex(0xF2F3F6),
        muted: hex(0xB1B2BB),
        backdrop: hex(0x131417),
        field: hex(0x303136),
        accent: hex(0x0965CE),
        on_accent: hex(0xFFFFFF),
        soft: hex(0x233F63),
        page_edge: hex(0x34353B),
        shadow: rgba(0, 0, 0, 0.5),
        ok_bg: rgba(52, 199, 89, 0.16),
        ok_fg: hex(0x79DBAA),
        warn: hex(0xFFC880),
        masked: hex(0xFF6B6B),
        page: Color::WHITE,
    };

    pub fn new(dark: bool, options: exodus_shell::DisplayOptions) -> Theme {
        let mut t = if dark { Theme::DARK } else { Theme::LIGHT };
        t.opaque = options.opaque || options.contrast;
        if !options.contrast {
            return t;
        }
        let tone = |light, night| hex(if dark { night } else { light });
        t.contrast = true;
        t.win = tone(0xFFFFFF, 0x000000);
        t.text = tone(0x000000, 0xFFFFFF);
        t.muted = tone(0x24262A, 0xEAEDF7);
        t.backdrop = tone(0xF5F6F8, 0x080808);
        t.line = tone(0x757982, 0x999CA5);
        t.page_edge = t.line;
        t.link = tone(0x003F94, 0xA8D9FF);
        t.focus = tone(0x003F94, 0xB9E6FF);
        t.selected = tone(0xACD5FF, 0x143761);
        t.selected_text = tone(0x001B48, 0xFFFFFF);
        t.accent = hex(0x00478F);
        t.notice = tone(0x774000, 0xFFD59B);
        t.warn = tone(0x633100, 0xFFE0A7);
        t.masked = tone(0xA00000, 0xFFB8BA);
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_white_in_both() {
        assert_eq!(Theme::LIGHT.page, Color::WHITE);
        assert_eq!(Theme::DARK.page, Color::WHITE);
    }

    #[test]
    fn text_keeps_its_contrast_as_the_appearance_changes() {
        let lightness = |color: Color| {
            let channel = |x: u8| {
                let v = f64::from(x) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
        };
        for dark in [false, true] {
            for contrast in [false, true] {
                let t = Theme::new(
                    dark,
                    exodus_shell::DisplayOptions {
                        contrast,
                        opaque: false,
                    },
                );
                assert_eq!(t.page, Color::WHITE);
                assert_eq!(t.opaque, contrast);
                for (foreground, ground) in [
                    (t.text, t.win),
                    (t.muted, t.win),
                    (t.muted, t.side),
                    (t.selected_text, t.selected),
                    (t.link, t.win),
                    (t.on_accent, t.accent),
                    (t.warn, t.amber),
                ] {
                    let a = lightness(foreground);
                    let b = lightness(ground);
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    let minimum = if contrast { 7. } else { 4.5 };
                    assert!(ratio >= minimum, "{foreground:?} on {ground:?}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn workspace_and_selection_tokens_follow_the_study() {
        assert_eq!(Theme::LIGHT.selected, hex(0xcde2ff));
        assert_eq!(Theme::DARK.backdrop, hex(0x131417));
        assert_eq!(Theme::LIGHT.focus, hex(0x116ad9));
        assert_eq!(Theme::DARK.selected_text, hex(0xc1deff));
    }

    #[test]
    fn a_setting_overrides_the_system() {
        assert!(Mode::from_setting(None).dark(true));
        assert!(!Mode::from_setting(Some("light")).dark(true));
        assert!(Mode::from_setting(Some("dark")).dark(false));
        assert!(!Mode::from_setting(Some("sepia")).dark(false));
    }
}
