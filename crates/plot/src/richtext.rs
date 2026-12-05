//! Origin's label escapes to [`TextRun`]s.
//!
//! `\+(x)` superscript, `\-(x)` subscript, `\g(x)` Greek, `\b(x)` bold, `\i(x)` italic,
//! `\u(x)` underline, `\p<N>(x)` size N percent, `\f:Name(x)` font and `\c<N>(x)` colour (text kept), `\(<N>)` the character with decimal code N
//! (the closing parenthesis is optional), `\(a<N>)` the character with code N in the current font
//! (the Symbol font's are mapped, those of other fonts are kept as typed); groups nest. `\\` is a literal backslash. Any other escape stays in the
//! text as typed and is reported in [`RichText::warnings`].

use ordinate_scene::{Color, FontFamily, Shift, TextRun};

/// The style text starts in; escapes change a copy of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub size: f64,
    pub family: FontFamily,
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub shift: Shift,
    greek: bool,
    /// Name of the font a `\f:Name(...)` group set, for messages.
    font: String,
}

impl Style {
    pub fn new(size: f64, family: FontFamily, color: Color) -> Self {
        Style {
            size,
            family,
            color,
            bold: false,
            italic: false,
            underline: false,
            shift: Shift::None,
            greek: false,
            font: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RichText {
    pub runs: Vec<TextRun>,
    /// One message per escape that was kept as literal text or a group that was not closed.
    pub warnings: Vec<String>,
}

/// Maps a Latin letter to the Greek letter on the same key of the Symbol font (`m` is the mu).
pub fn greek(c: char) -> char {
    match c {
        'a' => 'α',
        'b' => 'β',
        'c' => 'χ',
        'd' => 'δ',
        'e' => 'ε',
        'f' => 'φ',
        'g' => 'γ',
        'h' => 'η',
        'i' => 'ι',
        'j' => 'ϕ',
        'k' => 'κ',
        'l' => 'λ',
        'm' => 'μ',
        'n' => 'ν',
        'o' => 'ο',
        'p' => 'π',
        'q' => 'θ',
        'r' => 'ρ',
        's' => 'σ',
        't' => 'τ',
        'u' => 'υ',
        'v' => 'ϖ',
        'w' => 'ω',
        'x' => 'ξ',
        'y' => 'ψ',
        'z' => 'ζ',
        'A' => 'Α',
        'B' => 'Β',
        'C' => 'Χ',
        'D' => 'Δ',
        'E' => 'Ε',
        'F' => 'Φ',
        'G' => 'Γ',
        'H' => 'Η',
        'I' => 'Ι',
        'J' => 'ϑ',
        'K' => 'Κ',
        'L' => 'Λ',
        'M' => 'Μ',
        'N' => 'Ν',
        'O' => 'Ο',
        'P' => 'Π',
        'Q' => 'Θ',
        'R' => 'Ρ',
        'S' => 'Σ',
        'T' => 'Τ',
        'U' => 'ϒ',
        'V' => 'ς',
        'W' => 'Ω',
        'X' => 'Ξ',
        'Y' => 'Ψ',
        'Z' => 'Ζ',
        other => other,
    }
}

/// The Unicode character of the Symbol font's code `n` (0xA1..=0xF2) as Adobe's Symbol encoding
/// and the Unicode consortium's SYMBOL.TXT give it. `None` for the codes left out.
pub fn symbol_code(n: u32) -> Option<char> {
    let c = match n {
        0xA1 => '\u{03D2}',
        0xA2 => '\u{2032}',
        0xA3 => '\u{2264}',
        0xA4 => '\u{2044}',
        0xA5 => '\u{221E}',
        0xA6 => '\u{0192}',
        0xA7 => '\u{2663}',
        0xA8 => '\u{2666}',
        0xA9 => '\u{2665}',
        0xAA => '\u{2660}',
        0xAB => '\u{2194}',
        0xAC => '\u{2190}',
        0xAD => '\u{2191}',
        0xAE => '\u{2192}',
        0xAF => '\u{2193}',
        0xB0 => '\u{00B0}',
        0xB1 => '\u{00B1}',
        0xB2 => '\u{2033}',
        0xB3 => '\u{2265}',
        0xB4 => '\u{00D7}',
        0xB5 => '\u{221D}',
        0xB6 => '\u{2202}',
        0xB7 => '\u{2022}',
        0xB8 => '\u{00F7}',
        0xB9 => '\u{2260}',
        0xBA => '\u{2261}',
        0xBB => '\u{2248}',
        0xBC => '\u{2026}',
        0xC0 => '\u{2135}',
        0xC5 => '\u{2295}',
        0xC4 => '\u{2297}',
        0xC6 => '\u{2205}',
        0xC7 => '\u{2229}',
        0xC8 => '\u{222A}',
        0xCE => '\u{2208}',
        0xCF => '\u{2209}',
        0xD0 => '\u{2220}',
        0xD1 => '\u{2207}',
        0xD5 => '\u{220F}',
        0xD6 => '\u{221A}',
        0xD7 => '\u{22C5}',
        0xD8 => '\u{00AC}',
        0xD9 => '\u{2227}',
        0xDA => '\u{2228}',
        0xDB => '\u{21D4}',
        0xDC => '\u{21D0}',
        0xDE => '\u{21D2}',
        0xE5 => '\u{2211}',
        0xF2 => '\u{222B}',
        _ => return None,
    };
    Some(c)
}

/// The Unicode character of the Wingdings code `n`, for the four codes the corpus proves:
/// 18745859 (.opj) labels the four steps of each panel with `\f:Wingdings(\x8c)` and
/// `\f:Wingdings(\(a141))`, `(a142)`, `(a143)`: consecutive codes for 1 to 4, the circled digits
/// that Wingdings keeps at 0x8C onwards (white-on-black, U+2776 to U+2779).
pub fn wingdings_code(n: u32) -> Option<char> {
    (0x8C..=0x8F)
        .contains(&n)
        .then(|| char::from_u32(0x2776 + n - 0x8C))
        .flatten()
}

/// Parses `text` in `base` style.
pub fn parse(text: &str, base: &Style) -> RichText {
    let mut p = Parser {
        chars: text.chars().collect(),
        pos: 0,
        runs: Vec::new(),
        warnings: Vec::new(),
    };
    p.sequence(base, false);
    RichText {
        runs: p.runs,
        warnings: p.warnings,
    }
}

/// One run in `base` style with no escape processing.
pub fn plain(text: &str, base: &Style) -> Vec<TextRun> {
    if text.is_empty() {
        return Vec::new();
    }
    vec![make_run(text.to_string(), base)]
}

fn make_run(text: String, s: &Style) -> TextRun {
    TextRun {
        text,
        family: s.family,
        size: s.size,
        bold: s.bold,
        italic: s.italic,
        underline: s.underline,
        shift: s.shift,
        color: s.color,
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    runs: Vec<TextRun>,
    warnings: Vec<String>,
}

impl Parser {
    fn flush(&mut self, buf: &mut String, style: &Style) {
        if buf.is_empty() {
            return;
        }
        let text: String = if style.greek {
            buf.chars().map(greek).collect()
        } else if style.font.eq_ignore_ascii_case("wingdings") {
            // The file's byte 0x8C..0x8F read as Windows-1252 text.
            buf.chars()
                .map(|c| match c {
                    '\u{152}' => '\u{2776}',
                    '\u{8d}' => '\u{2777}',
                    '\u{17d}' => '\u{2778}',
                    '\u{8f}' => '\u{2779}',
                    other => other,
                })
                .collect()
        } else {
            std::mem::take(buf)
        };
        buf.clear();
        let run = make_run(text, style);
        if let Some(last) = self.runs.last_mut() {
            let same = last.family == run.family
                && last.size == run.size
                && last.bold == run.bold
                && last.italic == run.italic
                && last.underline == run.underline
                && last.shift == run.shift
                && last.color == run.color;
            if same {
                last.text.push_str(&run.text);
                return;
            }
        }
        self.runs.push(run);
    }

    /// `\(40)` or `\(40`: the character with that decimal code. `\(a176)`: the character with
    /// that code in the current font (Origin's "ANSI" form), which is mapped for the Symbol font
    /// (`\g(\(a176))` is the degree sign in the `2\g(q) (\g(\(a176)))` of 11234499 Figure_2_all)
    /// and kept as typed, with a warning, for any other font: Wingdings, in 18745859, has no
    /// proof here of which symbol a code stands for. False if no digits follow.
    fn code_escape(&mut self, buf: &mut String, style: &Style) -> bool {
        let mut start = self.pos + 2;
        let ansi = self.chars.get(start) == Some(&'a')
            && self.chars.get(start + 1).is_some_and(char::is_ascii_digit);
        if ansi {
            start += 1;
        }
        let mut end = start;
        while end < self.chars.len() && end - start < 7 && self.chars[end].is_ascii_digit() {
            end += 1;
        }
        let digits: String = self.chars[start..end].iter().collect();
        let Some(code) = digits.parse::<u32>().ok() else {
            return false;
        };
        let Some(mut ch) = char::from_u32(code) else {
            return false;
        };
        let mut close = end;
        if self.chars.get(close) == Some(&')') {
            close += 1;
        }
        if ansi && code >= 0x80 {
            let mapped = if style.greek {
                symbol_code(code)
            } else if style.font.eq_ignore_ascii_case("wingdings") {
                wingdings_code(code)
            } else {
                None
            };
            match mapped {
                Some(c) => ch = c,
                None => {
                    let font = if style.greek {
                        "Symbol"
                    } else if style.font.is_empty() {
                        "the current font"
                    } else {
                        style.font.as_str()
                    };
                    self.warnings.push(format!(
                        "character code {code} of {font} (\\(a{code})) has no known symbol; kept as text"
                    ));
                    let typed: String = self.chars[self.pos..close].iter().collect();
                    buf.push_str(&typed);
                    self.pos = close;
                    return true;
                }
            }
        }
        buf.push(ch);
        self.pos = close;
        true
    }

    /// `\p118(text)`: the group at 118 percent of the current size. False if it is not that form.
    fn size_group(&mut self, buf: &mut String, style: &Style) -> bool {
        let start = self.pos + 2;
        let mut end = start;
        while end < self.chars.len() && self.chars[end].is_ascii_digit() {
            end += 1;
        }
        if end == start || end - start > 4 || self.chars.get(end) != Some(&'(') {
            return false;
        }
        let digits: String = self.chars[start..end].iter().collect();
        let Ok(percent) = digits.parse::<f64>() else {
            return false;
        };
        self.flush(buf, style);
        self.pos = end + 1;
        let mut inner = style.clone();
        inner.size = style.size * percent / 100.0;
        self.sequence(&inner, true);
        true
    }

    /// `\f:Name(text)` (font) and `\c24(text)` (colour index): the text is kept in the current
    /// style; only the font `Symbol` is honoured, as Greek. False if it is not that form.
    fn ignored_group(&mut self, buf: &mut String, style: &Style) -> bool {
        let font = self.chars[self.pos + 1] == 'f';
        let start = self.pos + 2;
        let mut end = start;
        while end < self.chars.len() && self.chars[end] != '(' && end - start < 40 {
            end += 1;
        }
        let head: String = self.chars[start..end].iter().collect();
        let valid = self.chars.get(end) == Some(&'(')
            && if font {
                head.starts_with(':') && head.len() > 1
            } else {
                !head.is_empty() && head.chars().all(|c| c.is_ascii_digit())
            };
        if !valid {
            return false;
        }
        self.flush(buf, style);
        self.pos = end + 1;
        let mut inner = style.clone();
        if font {
            inner.font = head[1..].to_string();
            if head.eq_ignore_ascii_case(":symbol") {
                inner.greek = true;
            }
        }
        self.sequence(&inner, true);
        true
    }

    /// Reads until the end, or in a group until its closing parenthesis (which it consumes).
    fn sequence(&mut self, style: &Style, in_group: bool) {
        let mut buf = String::new();
        let mut depth = 0usize;
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            match c {
                '\\' => match self.chars.get(self.pos + 1).copied() {
                    Some('\\') => {
                        buf.push('\\');
                        self.pos += 2;
                    }
                    Some('(') if self.code_escape(&mut buf, style) => {}
                    Some('p') if self.size_group(&mut buf, style) => {}
                    Some('f' | 'c') if self.ignored_group(&mut buf, style) => {}
                    Some(k @ ('+' | '-' | 'g' | 'b' | 'i' | 'u'))
                        if self.chars.get(self.pos + 2) == Some(&'(') =>
                    {
                        self.flush(&mut buf, style);
                        self.pos += 3;
                        let mut inner = style.clone();
                        match k {
                            '+' => inner.shift = Shift::Super,
                            '-' => inner.shift = Shift::Sub,
                            'g' => inner.greek = true,
                            'b' => inner.bold = true,
                            'i' => inner.italic = true,
                            _ => inner.underline = true,
                        }
                        self.sequence(&inner, true);
                    }
                    Some(k) => {
                        self.warnings
                            .push(format!("unknown escape \\{k} kept as text"));
                        buf.push('\\');
                        buf.push(k);
                        self.pos += 2;
                    }
                    None => {
                        self.warnings
                            .push("trailing backslash kept as text".to_string());
                        buf.push('\\');
                        self.pos += 1;
                    }
                },
                '(' => {
                    if in_group {
                        depth += 1;
                    }
                    buf.push('(');
                    self.pos += 1;
                }
                ')' => {
                    if in_group && depth == 0 {
                        self.flush(&mut buf, style);
                        self.pos += 1;
                        return;
                    }
                    depth = depth.saturating_sub(1);
                    buf.push(')');
                    self.pos += 1;
                }
                _ => {
                    buf.push(c);
                    self.pos += 1;
                }
            }
        }
        self.flush(&mut buf, style);
        if in_group {
            self.warnings
                .push("group opened with \\x( is never closed".to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Style {
        Style::new(12.0, FontFamily::Sans, Color::BLACK)
    }

    fn texts(r: &RichText) -> Vec<(&str, Shift)> {
        r.runs.iter().map(|x| (x.text.as_str(), x.shift)).collect()
    }

    #[test]
    fn plain_text_is_one_run() {
        let r = parse("Time (s)", &base());
        assert_eq!(texts(&r), vec![("Time (s)", Shift::None)]);
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn sub_and_superscript() {
        let r = parse("H\\-(2)O m\\+(2)", &base());
        assert_eq!(
            texts(&r),
            vec![
                ("H", Shift::None),
                ("2", Shift::Sub),
                ("O m", Shift::None),
                ("2", Shift::Super)
            ]
        );
    }

    #[test]
    fn greek_keeps_the_font_family() {
        let r = parse("\\g(m)m", &base());
        assert_eq!(r.runs.len(), 1);
        assert_eq!(r.runs[0].text, "μm");
        assert_eq!(r.runs[0].family, FontFamily::Sans);
        assert_eq!(parse("\\g(Dl)", &base()).runs[0].text, "Δλ");
    }

    #[test]
    fn nesting_combines_styles() {
        let r = parse("\\b(a\\i(b)c)", &base());
        assert_eq!(r.runs.len(), 3);
        assert!(r.runs.iter().all(|x| x.bold));
        assert!(!r.runs[0].italic && r.runs[1].italic && !r.runs[2].italic);
        let r = parse("x\\+(\\g(a)\\-(1))", &base());
        assert_eq!(r.runs[1].text, "α");
        assert_eq!(r.runs[1].shift, Shift::Super);
        assert_eq!(r.runs[2].shift, Shift::Sub);
    }

    #[test]
    fn underline_and_plain_parentheses_inside_groups() {
        let r = parse("\\u(f(x))", &base());
        assert_eq!(r.runs.len(), 1);
        assert_eq!(r.runs[0].text, "f(x)");
        assert!(r.runs[0].underline);
    }

    #[test]
    fn literal_backslash() {
        let r = parse("a\\\\b", &base());
        assert_eq!(r.runs[0].text, "a\\b");
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn unknown_escape_stays_and_warns() {
        let r = parse("a\\q(1)b", &base());
        assert_eq!(r.runs[0].text, "a\\q(1)b");
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("\\q"));
        let r = parse("end\\", &base());
        assert_eq!(r.runs[0].text, "end\\");
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn unterminated_group_warns_and_keeps_text() {
        let r = parse("x\\+(2", &base());
        assert_eq!(texts(&r), vec![("x", Shift::None), ("2", Shift::Super)]);
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn size_percent_group_with_nested_parentheses() {
        let r = parse("a\\p118(Voltage (V))b", &base());
        assert_eq!(r.runs.len(), 3);
        assert_eq!(r.runs[1].text, "Voltage (V)");
        assert!((r.runs[1].size - 14.16).abs() < 1e-9);
        assert_eq!(r.runs[2].size, 12.0);
        assert!(r.warnings.is_empty());
        let r = parse("\\p(x)", &base());
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn character_code_escape() {
        // As the BBICS results file writes it: the bold group holds `LET (MeVcm`.
        let r = parse("\\b(LET \\(40)MeVcm)\\+(2)\\b(\\(41))", &base());
        let all: String = r.runs.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(all, "LET (MeVcm2)");
        assert!(r.warnings.is_empty());
        // Without the closing parenthesis.
        assert_eq!(parse("\\(40MeV\\(41", &base()).runs[0].text, "(MeV)");
        // No digits: unknown.
        assert_eq!(parse("\\(x", &base()).warnings.len(), 1);
    }

    #[test]
    fn font_and_colour_groups_keep_their_text() {
        let r = parse(
            "1 \\f:Symbol(m)m \\c24(\\b(PRE)) \\f:Times New Roman(x)",
            &base(),
        );
        let all: String = r.runs.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(all, "1 μm PRE x");
        assert!(r.warnings.is_empty());
        assert_eq!(parse("\\f(x)", &base()).warnings.len(), 1);
    }

    #[test]
    fn escape_without_parenthesis_is_unknown() {
        let r = parse("\\+2", &base());
        assert_eq!(r.runs[0].text, "\\+2");
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn ansi_codes_map_for_symbol_and_wingdings_and_stay_text_elsewhere() {
        // 11234499 Figure_2_all: 2theta (degrees); 18745859: circled digits 2 to 4.
        let r = parse("\\g(q )\\(40)\\g(\\(a176))\\(41)", &base());
        let t: String = r.runs.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(t, "\u{3b8} (\u{b0})");
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let r = parse("\\f:Wingdings(\\(a141))\\f:Wingdings(\u{152})", &base());
        let t: String = r.runs.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(t, "\u{2777}\u{2776}");
        let r = parse("\\f:Wingdings(\\(a200))", &base());
        let t: String = r.runs.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(t, "\\(a200)");
        assert_eq!(r.warnings.len(), 1);
    }
}
