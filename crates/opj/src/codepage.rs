//! Text decoding. Strings in a file are decoded with a code page the file declares, never with
//! the machine's locale. The raw bytes stay in the record tree, so nothing is lost when a
//! character has no mapping.
//!
//! No `.opj` in the corpus declares a code page (neither the version line nor the global header
//! has a field for it), so the default is Windows-1252, which is what Origin's Windows build
//! used for the western files seen. The enum is the seam for other code pages.

/// The encoding of a file's strings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodePage {
    #[default]
    Windows1252,
    /// `.opju` writes its names and labels in UTF-8 (`2\u{3b8}` is `32 ce b8` in the column
    /// labels of `23931668__Scherrer_Analysis_Default_Template.opju`). A byte sequence that is
    /// not UTF-8 decodes to U+FFFD; callers that care check with [`CodePage::is_valid`].
    Utf8,
}

/// Windows-1252 code points for 0x80..=0x9F. The five undefined bytes (0x81, 0x8D, 0x8F, 0x90,
/// 0x9D) map to the C1 control of the same value, as the WHATWG encoding standard does.
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

impl CodePage {
    /// Decodes every byte; never fails and never looks at the locale.
    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            CodePage::Windows1252 => bytes
                .iter()
                .map(|&b| match b {
                    0x80..=0x9F => CP1252_HIGH[(b - 0x80) as usize],
                    _ => b as char,
                })
                .collect(),
            CodePage::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    /// Whether `bytes` decode without a replacement character.
    pub fn is_valid(self, bytes: &[u8]) -> bool {
        match self {
            CodePage::Windows1252 => true,
            CodePage::Utf8 => std::str::from_utf8(bytes).is_ok(),
        }
    }

    /// Decodes up to the first NUL (C string), as fixed-width name fields are stored.
    pub fn decode_cstr(self, bytes: &[u8]) -> String {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        self.decode(&bytes[..end])
    }

    /// Encodes `s` back; `None` when a character has no byte in this code page.
    pub fn encode(self, s: &str) -> Option<Vec<u8>> {
        match self {
            CodePage::Windows1252 => s
                .chars()
                .map(|c| {
                    let u = c as u32;
                    if u < 0x80 || (0xA0..=0xFF).contains(&u) {
                        Some(u as u8)
                    } else {
                        CP1252_HIGH
                            .iter()
                            .position(|&h| h == c)
                            .map(|i| 0x80 + i as u8)
                    }
                })
                .collect(),
            CodePage::Utf8 => Some(s.as_bytes().to_vec()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_latin1_range() {
        assert_eq!(CodePage::Windows1252.decode(b"Abc 12"), "Abc 12");
        assert_eq!(
            CodePage::Windows1252.decode(&[0xE4, 0xF6, 0xFC, 0xDF]),
            "\u{e4}\u{f6}\u{fc}\u{df}"
        );
    }

    #[test]
    fn the_0x80_block_differs_from_latin1() {
        // Euro sign, curly quotes and the micro/degree signs Origin units use.
        assert_eq!(
            CodePage::Windows1252.decode(&[0x80, 0x93, 0x94]),
            "\u{20ac}\u{201c}\u{201d}"
        );
        assert_eq!(CodePage::Windows1252.decode(&[0xB5, 0xB0]), "\u{b5}\u{b0}");
    }

    #[test]
    fn undefined_bytes_keep_their_value() {
        assert_eq!(CodePage::Windows1252.decode(&[0x81, 0x9D]), "\u{81}\u{9d}");
    }

    #[test]
    fn utf8_decodes_and_flags_bad_bytes() {
        assert_eq!(CodePage::Utf8.decode(&[0x32, 0xCE, 0xB8]), "2\u{3b8}");
        assert!(CodePage::Utf8.is_valid(&[0xC2, 0xB0]));
        assert!(!CodePage::Utf8.is_valid(&[0xE4]));
    }

    #[test]
    fn cstr_stops_at_nul() {
        assert_eq!(CodePage::Windows1252.decode_cstr(b"Book1\0\0junk"), "Book1");
        assert_eq!(CodePage::Windows1252.decode_cstr(b"nonul"), "nonul");
    }

    #[test]
    fn encode_round_trips_every_byte_that_decodes_to_a_mapped_char() {
        for b in 0u8..=255 {
            let s = CodePage::Windows1252.decode(&[b]);
            assert_eq!(
                CodePage::Windows1252.encode(&s),
                Some(vec![b]),
                "byte {b:#x}"
            );
        }
        assert_eq!(CodePage::Windows1252.encode("\u{4e2d}"), None);
    }
}
