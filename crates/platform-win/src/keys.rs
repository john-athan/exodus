//! Keys and modifiers, the pure part: what Windows reports, turned into what the application
//! reads. The application's key codes are the Mac's virtual key codes (`KEY_W = 13`), so the
//! mapping is from a Windows virtual key to the code of the key that types the same character
//! on the Mac. Control is the primary modifier here, so it is reported as `cmd`.

use exodus_shell::Modifiers;

pub const VK_BACK: u16 = 0x08;
pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_PRIOR: u16 = 0x21;
pub const VK_NEXT: u16 = 0x22;
pub const VK_END: u16 = 0x23;
pub const VK_HOME: u16 = 0x24;
pub const VK_LEFT: u16 = 0x25;
pub const VK_UP: u16 = 0x26;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;
pub const VK_INSERT: u16 = 0x2D;
pub const VK_DELETE: u16 = 0x2E;
pub const VK_RMENU: u16 = 0xA5;

/// The Mac virtual key code for Windows virtual key `vk`; `extended` is bit 24 of the key
/// message's lParam (the keypad's Enter and the keys of the navigation block). `None` for a
/// key the application has no code for (modifiers, media keys).
pub fn mac_key_code(vk: u16, extended: bool) -> Option<u16> {
    Some(match vk {
        // Letters: the ANSI positions of the Mac's codes.
        0x41 => 0,  // A
        0x53 => 1,  // S
        0x44 => 2,  // D
        0x46 => 3,  // F
        0x48 => 4,  // H
        0x47 => 5,  // G
        0x5A => 6,  // Z
        0x58 => 7,  // X
        0x43 => 8,  // C
        0x56 => 9,  // V
        0x42 => 11, // B
        0x51 => 12, // Q
        0x57 => 13, // W
        0x45 => 14, // E
        0x52 => 15, // R
        0x59 => 16, // Y
        0x54 => 17, // T
        0x4F => 31, // O
        0x55 => 32, // U
        0x49 => 34, // I
        0x50 => 35, // P
        0x4C => 37, // L
        0x4A => 38, // J
        0x4B => 40, // K
        0x4E => 45, // N
        0x4D => 46, // M
        // Digits.
        0x31 => 18,
        0x32 => 19,
        0x33 => 20,
        0x34 => 21,
        0x36 => 22,
        0x35 => 23,
        0x39 => 25,
        0x37 => 26,
        0x38 => 28,
        0x30 => 29,
        // Punctuation, by the character the key types.
        0xBB => 24, // = +
        0xBD => 27, // - _
        0xDD => 30, // ]
        0xDB => 33, // [
        0xDE => 39, // '
        0xBA => 41, // ;
        0xDC => 42, // backslash
        0xBC => 43, // ,
        0xBF => 44, // /
        0xBE => 47, // .
        0xC0 => 50, // `
        0xE2 => 10, // the key left of Z on ISO boards
        VK_RETURN if extended => 76,
        VK_RETURN => 36,
        VK_TAB => 48,
        VK_SPACE => 49,
        VK_BACK => 51,
        VK_ESCAPE => 53,
        VK_DELETE => 117,
        VK_INSERT => 114,
        VK_HOME => 115,
        VK_END => 119,
        VK_PRIOR => 116,
        VK_NEXT => 121,
        VK_LEFT => 123,
        VK_RIGHT => 124,
        VK_DOWN => 125,
        VK_UP => 126,
        // F1 to F12.
        0x70 => 122,
        0x71 => 120,
        0x72 => 99,
        0x73 => 118,
        0x74 => 96,
        0x75 => 97,
        0x76 => 98,
        0x77 => 100,
        0x78 => 101,
        0x79 => 109,
        0x7A => 103,
        0x7B => 111,
        // The keypad.
        0x60 => 82,
        0x61 => 83,
        0x62 => 84,
        0x63 => 85,
        0x64 => 86,
        0x65 => 87,
        0x66 => 88,
        0x67 => 89,
        0x68 => 91,
        0x69 => 92,
        0x6A => 67,
        0x6B => 69,
        0x6D => 78,
        0x6E => 65,
        0x6F => 75,
        _ => return None,
    })
}

/// The character a virtual key types without shift, as menu key equivalents name it
/// (`"s"`, `"="`, `"0"`).
pub fn key_char(vk: u16) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    match vk {
        0x41..=0x5A => Some(LETTERS[usize::from(vk - 0x41)]),
        0x30..=0x39 => Some(DIGITS[usize::from(vk - 0x30)]),
        0xBB | 0x6B => Some("="),
        0xBD | 0x6D => Some("-"),
        0x60..=0x69 => Some(DIGITS[usize::from(vk - 0x60)]),
        _ => None,
    }
}

/// The modifier keys held, as Windows reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The right Alt key. On a layout with an AltGr key Windows reports it as Control and Alt
    /// together.
    pub right_alt: bool,
}

/// What the application reads for the keys held while key `vk` goes down (or while a mouse
/// button or the wheel is used, `vk` 0).
///
/// Control is the primary modifier and is reported as `cmd`, as Command is on the Mac. The
/// tab-cycling keys (Tab, Page Up, Page Down) keep it as `ctrl`, the way the Mac cycles tabs
/// with Control. AltGr is a way to type a character, not a shortcut: Control and right Alt
/// together are reported as no modifier at all. The Windows key is never reported.
pub fn modifiers(held: Held, vk: u16) -> Modifiers {
    let alt_gr = held.ctrl && held.right_alt;
    let (ctrl, alt) = if alt_gr {
        (false, false)
    } else {
        (held.ctrl, held.alt)
    };
    let cycles_tabs = matches!(vk, VK_TAB | VK_PRIOR | VK_NEXT);
    Modifiers {
        shift: held.shift,
        ctrl: ctrl && cycles_tabs,
        alt,
        cmd: ctrl && !cycles_tabs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_land_on_the_codes_the_application_names() {
        // KEY_W 13, KEY_Z 6, KEY_I 34, KEY_P 35, KEY_F 3 in the application.
        assert_eq!(mac_key_code(0x57, false), Some(13));
        assert_eq!(mac_key_code(0x5A, false), Some(6));
        assert_eq!(mac_key_code(0x49, false), Some(34));
        assert_eq!(mac_key_code(0x50, false), Some(35));
        assert_eq!(mac_key_code(0x46, false), Some(3));
        assert_eq!(mac_key_code(0x30, false), Some(29));
    }

    #[test]
    fn editing_keys_match_the_mac_codes() {
        assert_eq!(mac_key_code(VK_ESCAPE, false), Some(53));
        assert_eq!(mac_key_code(VK_TAB, false), Some(48));
        assert_eq!(mac_key_code(VK_RETURN, false), Some(36));
        assert_eq!(mac_key_code(VK_RETURN, true), Some(76));
        assert_eq!(mac_key_code(VK_BACK, false), Some(51));
        assert_eq!(mac_key_code(VK_DELETE, false), Some(117));
        assert_eq!(mac_key_code(VK_LEFT, true), Some(123));
        assert_eq!(mac_key_code(VK_RIGHT, true), Some(124));
        assert_eq!(mac_key_code(VK_DOWN, true), Some(125));
        assert_eq!(mac_key_code(VK_UP, true), Some(126));
        assert_eq!(mac_key_code(VK_HOME, true), Some(115));
        assert_eq!(mac_key_code(VK_PRIOR, true), Some(116));
    }

    #[test]
    fn no_two_keys_share_a_code() {
        let mut seen = std::collections::HashMap::new();
        for vk in 0..=255u16 {
            if let Some(code) = mac_key_code(vk, false)
                && let Some(prev) = seen.insert(code, vk)
            {
                panic!("virtual keys {prev:#x} and {vk:#x} both give code {code}");
            }
        }
        assert!(seen.len() >= 90);
    }

    #[test]
    fn modifier_keys_have_no_code() {
        for vk in [VK_SHIFT, VK_CONTROL, VK_MENU, 0x5B, 0x14] {
            assert_eq!(mac_key_code(vk, false), None);
        }
    }

    #[test]
    fn control_is_the_primary_modifier() {
        let held = Held {
            ctrl: true,
            ..Held::default()
        };
        let m = modifiers(held, 0x53);
        assert!(m.cmd && !m.ctrl && !m.shift && !m.alt);
        let both = Held {
            ctrl: true,
            shift: true,
            alt: true,
            ..Held::default()
        };
        let m = modifiers(both, 0x53);
        assert!(m.cmd && m.shift && m.alt && !m.ctrl);
    }

    #[test]
    fn tab_cycling_keeps_control() {
        let held = Held {
            ctrl: true,
            ..Held::default()
        };
        for vk in [VK_TAB, VK_PRIOR, VK_NEXT] {
            let m = modifiers(held, vk);
            assert!(m.ctrl && !m.cmd, "{vk:#x}");
        }
    }

    #[test]
    fn alt_gr_is_no_modifier() {
        let held = Held {
            ctrl: true,
            alt: true,
            right_alt: true,
            ..Held::default()
        };
        assert_eq!(modifiers(held, 0x51), Modifiers::default());
        // Left Alt with Control is a shortcut.
        let held = Held {
            ctrl: true,
            alt: true,
            ..Held::default()
        };
        let m = modifiers(held, 0x51);
        assert!(m.cmd && m.alt);
    }

    #[test]
    fn menu_characters() {
        assert_eq!(key_char(0x53), Some("s"));
        assert_eq!(key_char(0x30), Some("0"));
        assert_eq!(key_char(0xBB), Some("="));
        assert_eq!(key_char(0xBD), Some("-"));
        assert_eq!(key_char(VK_RETURN), None);
    }
}
