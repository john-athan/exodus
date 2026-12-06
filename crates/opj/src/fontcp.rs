//! Text in a font that names its own code page. A Windows-1252 file may hold Cyrillic text
//! written in a font such as `Times New Roman CYR`: the text says so with `\f:Times New Roman
//! CYR(...)`, and the bytes inside are Windows-1251. `23555251__LACOSAMIDE_new_2026.opj`
//! titles its graphs `\f:Times New Roman CYR(\p72(d0 e0 f1 ef f0 e5 ...))`, which Windows-1251
//! reads as "Распределение частиц по размеру в образце Lcs_80 min MA" (48 such escapes in
//! the file); Windows-1252 made "Ðàñïðåäåëåíèå".

use crate::codepage::CodePage;
use crate::decode::decode_text;

/// Windows-1251 from 0x80 to 0xBF; 0xC0 to 0xFF are U+0410 to U+044F.
const CP1251_HIGH: [u16; 64] = [
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039,
    0x040A, 0x040C, 0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0098, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F, 0x00A0, 0x040E, 0x045E, 0x0408,
    0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407,
    0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB,
    0x0458, 0x0405, 0x0455, 0x0457,
];

fn cp1251(b: u8) -> char {
    match b {
        0..=0x7F => b as char,
        0x80..=0xBF => char::from_u32(u32::from(CP1251_HIGH[usize::from(b - 0x80)])).unwrap_or('?'),
        _ => char::from_u32(0x0410 + u32::from(b - 0xC0)).unwrap_or('?'),
    }
}

/// [`decode_text`], except that the contents of each `\f:<name> CYR(...)` group are read as
/// Windows-1251 when the file's code page is Windows-1252.
pub(crate) fn decode_annotation_text(cp: CodePage, bytes: &[u8]) -> String {
    const MARK: &[u8] = b" CYR(";
    if cp != CodePage::Windows1252
        || !bytes.windows(MARK.len()).any(|w| w == MARK)
        || std::str::from_utf8(bytes).is_ok()
    {
        return decode_text(cp, bytes);
    }
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // The next `\f:` whose name ends in ` CYR` right before its parenthesis.
        let next = bytes[i..]
            .windows(3)
            .position(|w| w == b"\\f:")
            .map(|p| i + p);
        let Some(f) = next else {
            out.push_str(&decode_text(cp, &bytes[i..]));
            break;
        };
        let open = bytes[f..].iter().position(|&b| b == b'(').map(|p| f + p);
        let cyr = open.is_some_and(|o| o >= f + 3 + 4 && &bytes[o - 4..o] == b" CYR");
        let (Some(o), true) = (open, cyr) else {
            out.push_str(&decode_text(cp, &bytes[i..f + 3]));
            i = f + 3;
            continue;
        };
        out.push_str(&decode_text(cp, &bytes[i..=o]));
        let mut depth = 1usize;
        let mut j = o + 1;
        while j < bytes.len() {
            match bytes[j] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        out.extend(bytes[o + 1..j].iter().map(|&b| cp1251(b)));
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyrillic_fonts_read_windows_1251() {
        let bytes = b"\\f:Times New Roman CYR(\\p72(\xd0\xe0\xf1\xef Lcs)) \xb5m \\f:Arial(\xe4)";
        assert_eq!(
            decode_annotation_text(CodePage::Windows1252, bytes),
            "\\f:Times New Roman CYR(\\p72(\u{420}\u{430}\u{441}\u{43f} Lcs)) \u{b5}m \\f:Arial(\u{e4})"
        );
        assert_eq!(cp1251(0xA8), '\u{401}');
        assert_eq!(cp1251(0xFF), '\u{44f}');
        // Without the font, or in a UTF-8 file, nothing changes.
        assert_eq!(
            decode_annotation_text(CodePage::Windows1252, b"\xd0"),
            "\u{d0}"
        );
        assert_eq!(
            decode_annotation_text(CodePage::Utf8, "\\f:X CYR(\u{420})".as_bytes()),
            "\\f:X CYR(\u{420})"
        );
        // An unclosed group runs to the end.
        assert_eq!(
            decode_annotation_text(CodePage::Windows1252, b"\\f:A CYR(\xc0"),
            "\\f:A CYR(\u{410}"
        );
    }
}
