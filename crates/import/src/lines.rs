//! Text files as lines, whatever their encoding, one bounded block at a time: UTF-8 (a BOM is
//! dropped), UTF-16 with a BOM or recognised without one, and Latin-1 (read as Windows-1252,
//! whose 0x80 to 0x9F hold the printable characters Latin-1 leaves as controls).

use crate::Encoding;
use std::io::Read;

/// The longest line read: a table row of this size is not a table row.
pub const MAX_LINE: usize = 4 << 20;
const BLOCK: usize = 64 << 10;

/// Windows-1252 for 0x80 to 0x9F; the five unused codes stay controls.
const CP1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

/// The encoding a file's first bytes say it has: a BOM, else UTF-16 by the pattern of zero
/// bytes, else UTF-8 when the bytes are valid UTF-8 (a character cut off at the end of `head`
/// is no fault), else Latin-1.
pub fn detect_encoding(head: &[u8]) -> Encoding {
    if head.starts_with(&[0xFF, 0xFE]) {
        return Encoding::Utf16Le;
    }
    if head.starts_with(&[0xFE, 0xFF]) {
        return Encoding::Utf16Be;
    }
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Encoding::Utf8;
    }
    let n = head.len().min(512) & !1;
    if n >= 8 {
        let even = head[..n].iter().step_by(2).filter(|&&b| b == 0).count();
        let odd = head[1..n].iter().step_by(2).filter(|&&b| b == 0).count();
        // Text in a Latin script is mostly one zero byte in two.
        if odd * 3 >= n && even == 0 {
            return Encoding::Utf16Le;
        }
        if even * 3 >= n && odd == 0 {
            return Encoding::Utf16Be;
        }
    }
    match std::str::from_utf8(head) {
        Ok(_) => Encoding::Utf8,
        Err(e) if e.error_len().is_none() => Encoding::Utf8,
        Err(_) => Encoding::Latin1,
    }
}

/// A reader of lines. Memory is one block plus the longest line so far, never the file.
pub struct Lines<R> {
    src: R,
    enc: Encoding,
    buf: Vec<u8>,
    start: usize,
    eof: bool,
    started: bool,
    /// Bytes handed out as lines so far, line ends included.
    pub consumed: u64,
    /// Characters that were no valid text in the encoding and became U+FFFD.
    pub bad: usize,
}

impl<R: Read> Lines<R> {
    pub fn new(src: R, enc: Encoding) -> Lines<R> {
        Lines {
            src,
            enc,
            buf: Vec::new(),
            start: 0,
            eof: false,
            started: false,
            consumed: 0,
            bad: 0,
        }
    }

    fn fill(&mut self) -> Result<(), String> {
        if self.start >= BLOCK && self.start * 2 >= self.buf.len() {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        let old = self.buf.len();
        self.buf.resize(old + BLOCK, 0);
        let n = loop {
            match self.src.read(&mut self.buf[old..]) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.buf.truncate(old);
                    return Err(format!("cannot read the file: {e}"));
                }
            }
        };
        self.buf.truncate(old + n);
        if n == 0 {
            self.eof = true;
        }
        Ok(())
    }

    /// Where the next line ends: the index of its line break and the width of the break.
    fn find_break(&self) -> Option<(usize, usize)> {
        let b = &self.buf[self.start..];
        match self.enc {
            Encoding::Utf8 | Encoding::Latin1 => b
                .iter()
                .position(|&c| c == b'\n')
                .map(|i| (self.start + i, 1)),
            Encoding::Utf16Le => (0..b.len() / 2)
                .map(|u| u * 2)
                .find(|&i| b[i] == 0x0A && b[i + 1] == 0)
                .map(|i| (self.start + i, 2)),
            Encoding::Utf16Be => (0..b.len() / 2)
                .map(|u| u * 2)
                .find(|&i| b[i] == 0 && b[i + 1] == 0x0A)
                .map(|i| (self.start + i, 2)),
        }
    }

    fn skip_bom(&mut self) {
        let bom: &[u8] = match self.enc {
            Encoding::Utf8 => &[0xEF, 0xBB, 0xBF],
            Encoding::Utf16Le => &[0xFF, 0xFE],
            Encoding::Utf16Be => &[0xFE, 0xFF],
            Encoding::Latin1 => &[],
        };
        if !bom.is_empty() && self.buf[self.start..].starts_with(bom) {
            self.start += bom.len();
        }
    }

    fn decode(&mut self, bytes: &[u8]) -> String {
        let mut s = match self.enc {
            Encoding::Utf8 => {
                let t = String::from_utf8_lossy(bytes);
                self.bad += t.matches('\u{FFFD}').count();
                t.into_owned()
            }
            Encoding::Latin1 => bytes
                .iter()
                .map(|&b| match b {
                    0x80..=0x9F => CP1252[usize::from(b - 0x80)],
                    b => char::from(b),
                })
                .collect(),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let le = self.enc == Encoding::Utf16Le;
                let units = bytes.as_chunks::<2>().0.iter().map(|c| {
                    if le {
                        u16::from_le_bytes(*c)
                    } else {
                        u16::from_be_bytes(*c)
                    }
                });
                let mut bad = 0;
                let t: String = char::decode_utf16(units)
                    .map(|r| {
                        r.unwrap_or_else(|_| {
                            bad += 1;
                            '\u{FFFD}'
                        })
                    })
                    .collect();
                self.bad += bad;
                t
            }
        };
        while s.ends_with('\r') {
            s.pop();
        }
        s
    }

    /// The next line without its line break, `None` at the end. A line longer than
    /// [`MAX_LINE`] is an error: the file is not a table.
    pub fn next_line(&mut self) -> Result<Option<String>, String> {
        if !self.started {
            self.started = true;
            while self.buf.len() < 3 && !self.eof {
                self.fill()?;
            }
            self.skip_bom();
        }
        loop {
            if let Some((at, width)) = self.find_break() {
                let line = self.buf[self.start..at].to_vec();
                self.consumed += (at + width - self.start) as u64;
                self.start = at + width;
                return Ok(Some(self.decode(&line)));
            }
            if self.eof {
                let rest = self.buf.len() - self.start;
                if rest == 0
                    || (self.enc != Encoding::Utf8 && self.enc != Encoding::Latin1 && rest < 2)
                {
                    return Ok(None);
                }
                let line = self.buf[self.start..].to_vec();
                self.consumed += rest as u64;
                self.start = self.buf.len();
                return Ok(Some(self.decode(&line)));
            }
            if self.buf.len() - self.start > MAX_LINE {
                return Err(format!(
                    "a line is longer than {} MiB: this is not a table of text",
                    MAX_LINE >> 20
                ));
            }
            self.fill()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(bytes: &[u8], enc: Encoding) -> Vec<String> {
        let mut l = Lines::new(bytes, enc);
        let mut out = Vec::new();
        while let Some(x) = l.next_line().unwrap() {
            out.push(x);
        }
        out
    }

    #[test]
    fn utf8_with_bom_and_crlf() {
        let b = b"\xEF\xBB\xBFa;b\r\n1,5;2\r\n3";
        assert_eq!(detect_encoding(b), Encoding::Utf8);
        assert_eq!(lines(b, Encoding::Utf8), ["a;b", "1,5;2", "3"]);
    }

    #[test]
    fn latin1_is_read_as_windows_1252() {
        let b = b"M\xFCller;\x80 5\n";
        assert_eq!(detect_encoding(b), Encoding::Latin1);
        assert_eq!(lines(b, Encoding::Latin1), ["M\u{fc}ller;\u{20ac} 5"]);
    }

    #[test]
    fn utf16_both_orders_with_and_without_a_bom() {
        let text = "x\ty\n1\t2\n\u{b5}m\t3\n";
        let mut le = vec![0xFF, 0xFE];
        let mut be = vec![0xFE, 0xFF];
        let mut le_plain = Vec::new();
        for u in text.encode_utf16() {
            le.extend(u.to_le_bytes());
            be.extend(u.to_be_bytes());
            le_plain.extend(u.to_le_bytes());
        }
        assert_eq!(detect_encoding(&le), Encoding::Utf16Le);
        assert_eq!(detect_encoding(&be), Encoding::Utf16Be);
        assert_eq!(detect_encoding(&le_plain), Encoding::Utf16Le);
        let want = ["x\ty", "1\t2", "\u{b5}m\t3"];
        assert_eq!(lines(&le, Encoding::Utf16Le), want);
        assert_eq!(lines(&be, Encoding::Utf16Be), want);
        assert_eq!(lines(&le_plain, Encoding::Utf16Le), want);
    }

    #[test]
    fn a_line_without_end_and_invalid_bytes() {
        let mut l = Lines::new(&b"a\xFFb\nlast"[..], Encoding::Utf8);
        assert_eq!(l.next_line().unwrap().as_deref(), Some("a\u{fffd}b"));
        assert_eq!(l.next_line().unwrap().as_deref(), Some("last"));
        assert_eq!(l.next_line().unwrap(), None);
        assert_eq!(l.bad, 1);
    }

    #[test]
    fn a_line_that_never_ends_is_refused() {
        struct Endless;
        impl Read for Endless {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                b.fill(b'x');
                Ok(b.len())
            }
        }
        let mut l = Lines::new(Endless, Encoding::Utf8);
        assert!(l.next_line().unwrap_err().contains("longer than"));
    }
}
