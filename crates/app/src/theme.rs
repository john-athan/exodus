//! The palette of the window chrome, light and dark, as named tokens.
//!
//! Values are the approved mockup's (ARCHITECTURE.md links it). The page a figure sits on is
//! not a token of the palette: it is paper and stays white in both, as it will print.

use ordinate_scene::Color;

/// What the window follows: the system appearance, unless a setting overrides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    System,
    Light,
    Dark,
}

impl Mode {
    /// `ORDINATE_APPEARANCE=light|dark` pins the palette; anything else follows the system.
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

const fn hex(v: u32) -> Color {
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
        win: hex(0xF5F5F3),
        side: hex(0xEEEEEB),
        panel: hex(0xF9F9F7),
        line: hex(0xDCDCD7),
        text: hex(0x1B1B19),
        muted: hex(0x5F5F5A),
        backdrop: hex(0xE4E4E0),
        field: hex(0xFFFFFF),
        accent: hex(0x2458E6),
        on_accent: hex(0xFFFFFF),
        soft: rgba(36, 88, 230, 0.12),
        page_edge: hex(0xD2D2CC),
        shadow: rgba(0, 0, 0, 0.12),
        ok_bg: rgba(30, 140, 60, 0.12),
        ok_fg: hex(0x1B6B34),
        warn: hex(0xA35200),
        masked: hex(0xD32F2F),
        page: Color::WHITE,
    };

    pub const DARK: Theme = Theme {
        win: hex(0x18191B),
        side: hex(0x1D1E21),
        panel: hex(0x1F2023),
        line: hex(0x2E3034),
        text: hex(0xECECEA),
        muted: hex(0xA3A39E),
        backdrop: hex(0x0F1012),
        field: hex(0x26272B),
        accent: hex(0x5B8CFF),
        on_accent: hex(0xFFFFFF),
        soft: rgba(91, 140, 255, 0.18),
        page_edge: hex(0x2E3034),
        shadow: rgba(0, 0, 0, 0.5),
        ok_bg: rgba(52, 199, 89, 0.16),
        ok_fg: hex(0x7BE08F),
        warn: hex(0xF0B43C),
        masked: hex(0xFF6B6B),
        page: Color::WHITE,
    };

    pub fn new(dark: bool) -> Theme {
        if dark { Theme::DARK } else { Theme::LIGHT }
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
    fn tokens_are_the_mockups() {
        assert_eq!(Theme::LIGHT.accent, hex(0x2458E6));
        assert_eq!(Theme::DARK.backdrop, hex(0x0F1012));
        assert_eq!(Theme::LIGHT.soft.a, 31);
        assert_eq!(Theme::DARK.soft.a, 46);
    }

    #[test]
    fn a_setting_overrides_the_system() {
        assert!(Mode::from_setting(None).dark(true));
        assert!(!Mode::from_setting(Some("light")).dark(true));
        assert!(Mode::from_setting(Some("dark")).dark(false));
        assert!(!Mode::from_setting(Some("sepia")).dark(false));
    }
}
