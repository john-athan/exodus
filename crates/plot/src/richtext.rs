//! Origin's label escapes to [`TextRun`]s.
//!
//! `\+(x)` superscript, `\-(x)` subscript, `\g(x)` Greek, `\b(x)` bold, `\i(x)` italic,
//! `\u(x)` underline, `\p<N>(x)` size N percent, `\f:Name(x)` font (serif and monospace names
//! choose that family), `\c<N>(x)` Origin's indexed colour N (from 1), `\q(x)` a LaTeX formula (Greek
//! letters, `_` and `^`, common symbols), `\sep:N` and `\z(N)` (line spacing of a legend and
//! its buttons: nothing drawn), `\(<N>)` the character with decimal code N
//! (the closing parenthesis is optional), `\(a<N>)` the character with code N in the current font
//! (the Symbol font's are mapped, those of other fonts are kept as typed); groups nest. `\\` is a literal backslash. Any other escape stays in the
//! text as typed and is reported in [`RichText::warnings`].

use exodus_scene::{Color, FontFamily, Shift, TextRun};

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

/// A character typed in the Symbol font: a code past ASCII as its Windows-1252 character (0xD6,
/// `Ö`, the square root) or in the private range U+F000..=U+F0FF where Windows puts symbol fonts
/// (`\g(\u{F02D})`, the minus of "cm⁻¹" in `21128824__Phen_Anth_VIS_repository` Graph21;
/// U+F07E the tilde operator and U+F062 the beta of `19550276__Figures_v19` Graph1), and the
/// Latin letters as Greek.
pub fn symbol_char(c: char) -> char {
    let code = c as u32;
    let c = if (0xF000..=0xF0FF).contains(&code) {
        char::from_u32(code & 0xFF).unwrap_or(c)
    } else {
        c
    };
    match c {
        '-' => '\u{2212}',
        '~' => '\u{223C}',
        _ => symbol_code(c as u32).unwrap_or_else(|| greek(c)),
    }
}

/// The Unicode character of the Symbol font's code `n` (0xA1..=0xF2) as Adobe's Symbol encoding
/// and the Unicode consortium's SYMBOL.TXT give it (the angle brackets 0xE1 and 0xF1 as the
/// mathematical ones, U+27E8 and U+27E9, which fonts carry). `None` for the codes left out.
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
        0xE1 => '\u{27E8}',
        0xE5 => '\u{2211}',
        0xF1 => '\u{27E9}',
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

/// How the message about a picture linked from a file beside the project starts.
pub(crate) const OUTSIDE_PICTURE: &str = "picture from a file outside the project";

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
            // Characters past ASCII are the Symbol font's codes read as Windows-1252: `\g(Ö)`
            // is the square root (0xD6) in `19550276__Figures_v19` Graph4A "NEP (W/√Hz)".
            buf.chars().map(symbol_char).collect()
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
        if self.hex_code_escape(buf, style) {
            return true;
        }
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
                // Already the font's symbol: drawn outside the Symbol mapping of `flush`, which
                // would map a result in Latin-1 again (0xD8 is U+00AC, itself code 0xAC).
                Some(c) if style.greek => {
                    self.flush(buf, style);
                    buf.push(c);
                    let plain = Style {
                        greek: false,
                        ..style.clone()
                    };
                    self.flush(buf, &plain);
                    self.pos = close;
                    return true;
                }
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

    /// `\(xF0F1)`: the character with that hexadecimal Unicode code point. Fonts with a symbol
    /// table keep it in U+F000..=U+F0FF, so there the low byte is the font's code: in the Symbol
    /// font `\g(t\(xF0F1))` is the closing angle bracket after tau, "⟨τ⟩" in
    /// `18769834__Fig 2(b)` Graph13. False if it is not that form.
    fn hex_code_escape(&mut self, buf: &mut String, style: &Style) -> bool {
        let start = self.pos + 3;
        if self.chars.get(self.pos + 2) != Some(&'x') {
            return false;
        }
        let mut end = start;
        while end < self.chars.len() && end - start < 6 && self.chars[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end == start || self.chars.get(end) != Some(&')') {
            return false;
        }
        let digits: String = self.chars[start..end].iter().collect();
        let Some(code) = u32::from_str_radix(&digits, 16).ok() else {
            return false;
        };
        let ch = if (0xF000..=0xF0FF).contains(&code) {
            let low = code & 0xFF;
            let mapped = if style.greek {
                char::from_u32(low).map(symbol_char)
            } else if style.font.eq_ignore_ascii_case("wingdings") {
                wingdings_code(low)
            } else {
                char::from_u32(low)
            };
            match mapped {
                Some(c) => c,
                None => return false,
            }
        } else {
            match char::from_u32(code) {
                Some(c) => c,
                None => return false,
            }
        };
        // Pushed after the flush so the Symbol mapping does not apply twice.
        self.flush(buf, style);
        let run_style = Style {
            greek: false,
            ..style.clone()
        };
        buf.push(ch);
        self.flush(buf, &run_style);
        self.pos = end + 1;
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
                let digits = head.strip_prefix('-').unwrap_or(&head);
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
            };
        if !valid {
            return false;
        }
        self.flush(buf, style);
        self.pos = end + 1;
        let mut inner = style.clone();
        if font {
            inner.font = head[1..].to_string();
            // Another font ends the Symbol font of an enclosing `\g(...)`: `\g(t\f:Arial(, ns))`
            // reads "τ, ns" in `18769834__Fig 2(b)` Graph13.
            inner.greek = head.eq_ignore_ascii_case(":symbol");
            if !inner.greek
                && let Some(f) = family_of_font(&head[1..])
            {
                inner.family = f;
            }
        } else if let Some(c) = head.parse::<i64>().ok().and_then(escape_color) {
            // The escape counts from 1: `19055200` SizeintPOPC draws `\c2(...)` red and
            // `\c4(...)` blue, Graph3 `\c12(...)` dark green. A negative, zero or unknown index
            // keeps the colour (`\c-8(...)` in 18745859).
            inner.color = Color {
                r: c.0,
                g: c.1,
                b: c.2,
                a: c.3,
            };
        }
        self.sequence(&inner, true);
        true
    }

    /// `\sep:N` (spacing between the lines of a legend, in percent) and `\z(N)` (a button of
    /// Origin's peak tools): nothing to draw. False if it is not that form.
    fn layout_escape(&mut self) -> bool {
        let rest: String = self.chars[self.pos + 1..].iter().take(12).collect();
        let skip = if let Some(r) = rest.strip_prefix("sep:") {
            let r = r.strip_prefix(['-', '+']).unwrap_or(r);
            let n = r.chars().take_while(char::is_ascii_digit).count();
            (n > 0).then(|| 5 + rest.len() - 4 - r.len() + n)
        } else if let Some(r) = rest.strip_prefix("z(") {
            let n = r.chars().take_while(char::is_ascii_digit).count();
            (n > 0 && r[n..].starts_with(')')).then_some(3 + n + 1)
        } else {
            None
        };
        match skip {
            Some(k) => {
                self.pos += k;
                true
            }
            None => false,
        }
    }

    /// `\=(sub, sup)`: a subscript and a superscript stacked on one place; drawn one after
    /// the other. `18565723__Fig. 4d.opju` Graph1 titles its x axis
    /// `C)\-(\b(2))\b(O)\=(\b(4),\b(2)\g(...))`, which the thumbnail shows as C₂O₄²⁻ (sub 4,
    /// super 2-). Only a group with one top-level comma is read so; anything else stays an
    /// unknown escape.
    fn stack_group(&mut self, buf: &mut String, style: &Style) -> bool {
        if self.chars.get(self.pos + 2) != Some(&'(') {
            return false;
        }
        let start = self.pos + 3;
        let (mut depth, mut comma, mut end) = (0usize, None, None);
        for (i, &c) in self.chars.iter().enumerate().skip(start) {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(i);
                    break;
                }
                ')' => depth -= 1,
                ',' if depth == 0 && comma.is_none() => comma = Some(i),
                ',' if depth == 0 => return false,
                _ => {}
            }
        }
        let (Some(comma), Some(end)) = (comma, end) else {
            return false;
        };
        self.flush(buf, style);
        for (from, to, shift) in [(start, comma, Shift::Sub), (comma + 1, end, Shift::Super)] {
            let mut inner = style.clone();
            inner.shift = shift;
            let mut sub = Parser {
                chars: self.chars[from..to].to_vec(),
                pos: 0,
                runs: Vec::new(),
                warnings: Vec::new(),
            };
            sub.sequence(&inner, false);
            self.runs.append(&mut sub.runs);
            self.warnings.append(&mut sub.warnings);
        }
        self.pos = end + 1;
        true
    }

    /// `\q(formula)`: a LaTeX formula, up to the parenthesis that closes the group.
    fn latex_group(&mut self, buf: &mut String, style: &Style) -> bool {
        let start = self.pos + 3;
        let mut depth = 0usize;
        let mut end = None;
        for (i, &c) in self.chars.iter().enumerate().skip(start) {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(i);
                    break;
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        let Some(end) = end else {
            return false;
        };
        self.flush(buf, style);
        let src: Vec<char> = self.chars[start..end].to_vec();
        let mut i = 0;
        self.latex(&src, &mut i, style, false);
        self.pos = end + 1;
        true
    }

    /// `\[formula\]`: LaTeX as in `\q(...)`, up to the first `\]`. `22871430__6` merge_graph
    /// writes `\[\beta\]=1` in its legend and `\[\left(\chi^{(3)}_{c}\right)\]` in titles;
    /// `22219801__fig2` Graph10 titles an axis `\[n\]`. False without the closing `\]`.
    fn latex_brackets(&mut self, buf: &mut String, style: &Style) -> bool {
        let start = self.pos + 2;
        let Some(end) = (start..self.chars.len().saturating_sub(1))
            .find(|&i| self.chars[i] == '\\' && self.chars[i + 1] == ']')
        else {
            return false;
        };
        self.flush(buf, style);
        let src: Vec<char> = self.chars[start..end].to_vec();
        let mut i = 0;
        self.latex(&src, &mut i, style, false);
        self.pos = end + 2;
        true
    }

    /// `\img(file://"path", w=30)`: a picture from a file on the author's machine (the buttons of
    /// Origin's Speedy Fit app in `17598552__Figure S3 + Figure 4` Graph7). The file is not in
    /// the project, so nothing is drawn and a warning says so. False if it is not that form.
    fn image_escape(&mut self, buf: &mut String, style: &Style) -> bool {
        let head: String = self.chars[self.pos + 1..].iter().take(4).collect();
        if head != "img(" {
            return false;
        }
        let start = self.pos + 5;
        let mut quoted = false;
        let mut end = None;
        for (i, &c) in self.chars.iter().enumerate().skip(start) {
            match c {
                '"' => quoted = !quoted,
                ')' if !quoted => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return false;
        };
        self.flush(buf, style);
        let arg: String = self.chars[start..end].iter().collect();
        self.warnings
            .push(format!("{OUTSIDE_PICTURE} (\\img({arg})) not drawn"));
        self.pos = end + 1;
        true
    }

    /// Reads LaTeX from `src[*i..]` until its end, or in a `{...}` group until its brace.
    fn latex(&mut self, src: &[char], i: &mut usize, style: &Style, in_brace: bool) {
        let mut buf = String::new();
        while *i < src.len() {
            let c = src[*i];
            match c {
                '}' if in_brace => {
                    *i += 1;
                    break;
                }
                '{' => {
                    self.flush(&mut buf, style);
                    *i += 1;
                    self.latex(src, i, style, true);
                }
                '_' | '^' => {
                    self.flush(&mut buf, style);
                    *i += 1;
                    let mut inner = style.clone();
                    inner.shift = if c == '_' { Shift::Sub } else { Shift::Super };
                    self.latex_atom(src, i, &inner);
                }
                '\\' => {
                    let cmd = latex_command(src, i);
                    match latex_symbol(&cmd) {
                        Some(sym) => buf.push_str(sym),
                        None if matches!(
                            cmd.as_str(),
                            "mathrm" | "text" | "mathit" | "textit" | "mathbf" | "textbf"
                        ) =>
                        {
                            self.flush(&mut buf, style);
                            let mut inner = style.clone();
                            inner.bold |= cmd.ends_with("bf");
                            inner.italic |= cmd.ends_with("it");
                            self.latex_atom(src, i, &inner);
                        }
                        None => {
                            self.warnings
                                .push(format!("LaTeX command \\{cmd} kept as text"));
                            buf.push('\\');
                            buf.push_str(&cmd);
                        }
                    }
                }
                // Math mode: spaces are not drawn (`\ ` and `\,` are).
                '$' | ' ' | '\t' => *i += 1,
                _ => {
                    buf.push(c);
                    *i += 1;
                }
            }
        }
        self.flush(&mut buf, style);
    }

    /// One LaTeX argument: a `{...}` group, a command or one character.
    fn latex_atom(&mut self, src: &[char], i: &mut usize, style: &Style) {
        match src.get(*i) {
            Some('{') => {
                *i += 1;
                self.latex(src, i, style, true);
            }
            Some('\\') => {
                let one: Vec<char> = {
                    let mut j = *i;
                    let cmd = latex_command(src, &mut j);
                    *i = j;
                    std::iter::once('\\').chain(cmd.chars()).collect()
                };
                let mut k = 0;
                self.latex(&one, &mut k, style, false);
            }
            Some(&c) => {
                *i += 1;
                let mut b = c.to_string();
                self.flush(&mut b, style);
            }
            None => {}
        }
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
                    Some('s' | 'z') if self.layout_escape() => {}
                    Some('=') if self.stack_group(&mut buf, style) => {}
                    Some('q')
                        if self.chars.get(self.pos + 2) == Some(&'(')
                            && self.latex_group(&mut buf, style) => {}
                    Some('[') if self.latex_brackets(&mut buf, style) => {}
                    Some('i') if self.image_escape(&mut buf, style) => {}
                    // Accents over the group's last character: `\ab(x)` a bar (x̄), `\ad(e)` a
                    // dot (the strain rate ε̇ of `20426478__Fig12-16.opju` Graph12 and Graph16),
                    // `\at(P)` a tilde (P̃ in the legend of `19550276__Figures_v19.opju`
                    // Graph1A).
                    Some('a')
                        if matches!(self.chars.get(self.pos + 2), Some('b' | 'd' | 't'))
                            && self.chars.get(self.pos + 3) == Some(&'(') =>
                    {
                        let mark = match self.chars[self.pos + 2] {
                            'b' => '\u{304}',
                            'd' => '\u{307}',
                            _ => '\u{303}',
                        };
                        self.flush(&mut buf, style);
                        self.pos += 4;
                        let count = |p: &Self| p.runs.iter().map(|r| r.text.len()).sum::<usize>();
                        let before = count(self);
                        self.sequence(style, true);
                        if count(self) > before
                            && let Some(last) = self.runs.last_mut()
                        {
                            last.text.push(mark);
                        }
                    }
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
                    // An escape around nothing draws nothing, whatever it means: Origin draws
                    // the 16 384 `\^()` of `19643025__Load Displacement.opju` Graph1's legend
                    // as no text at all.
                    Some(k)
                        if k != '('
                            && self.chars.get(self.pos + 2) == Some(&'(')
                            && self.chars.get(self.pos + 3) == Some(&')') =>
                    {
                        self.pos += 4;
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

/// The family a font name stands for, when it is a common serif or monospace font or a sans
/// one; `None` keeps the family. `22643708__AlGaAs_data.opju` sets its titles in
/// `\f:Times New Roman(...)`, which Origin's thumbnails draw with serifs.
/// The colour of a `\\c<n>(...)` escape: an indexed colour counted from 1, or from 2^24 to
/// 2^25 an RGB colour, `n - 2^24` read as `0xBBGGRR`. Proof: `19055200__SEC_Data_Figure_6_.opju`
/// Graph4 colours its legend lines `\\c20724987` red (251, 60, 60), `\\c16833537` green
/// (1, 220, 0) and `\\c33529857` light blue (1, 160, 255), as the thumbnail shows them;
/// `19055200__All_Other_Data_All_Other_Figures_.opju` Graph4 `\\c32989288` blue (104, 96,
/// 247) and `\\c33514702` violet (206, 100, 255). 799 escapes of the corpus are in this range,
/// none between 25 and 2^24.
fn escape_color(n: i64) -> Option<exodus_model::Rgba> {
    const RGB: i64 = 1 << 24;
    if (RGB..2 * RGB).contains(&n) {
        let v = n - RGB;
        return Some(exodus_model::Rgba(
            (v & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            (v >> 16) as u8,
            255,
        ));
    }
    u8::try_from(n)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(exodus_model::indexed_color)
}

fn family_of_font(name: &str) -> Option<FontFamily> {
    let n = name.trim().to_ascii_lowercase();
    const SERIF: [&str; 12] = [
        "times",
        "georgia",
        "cambria",
        "garamond",
        "palatino",
        "book antiqua",
        "century",
        "serif",
        "minion",
        "computer modern",
        "cmu",
        "baskerville",
    ];
    const MONO: [&str; 6] = [
        "courier",
        "consolas",
        "monaco",
        "menlo",
        "lucida console",
        "mono",
    ];
    const SANS: [&str; 8] = [
        "arial",
        "helvetica",
        "calibri",
        "verdana",
        "tahoma",
        "segoe",
        "sans",
        "frutiger",
    ];
    if MONO.iter().any(|f| n.contains(f)) {
        Some(FontFamily::Mono)
    } else if SANS.iter().any(|f| n.contains(f)) {
        Some(FontFamily::Sans)
    } else if SERIF.iter().any(|f| n.contains(f)) {
        Some(FontFamily::Serif)
    } else {
        None
    }
}

/// The name of the LaTeX command at `src[*i]` (a backslash), and moves past it: letters, or one
/// other character (`\,`).
fn latex_command(src: &[char], i: &mut usize) -> String {
    *i += 1;
    let start = *i;
    while src.get(*i).is_some_and(char::is_ascii_alphabetic) {
        *i += 1;
    }
    if *i == start && *i < src.len() {
        *i += 1;
    }
    src[start..*i].iter().collect()
}

/// What a LaTeX command without arguments stands for: Greek letters, spaces and common symbols.
fn latex_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "alpha" => "\u{3b1}",
        "beta" => "\u{3b2}",
        "gamma" => "\u{3b3}",
        "delta" => "\u{3b4}",
        "epsilon" | "varepsilon" => "\u{3b5}",
        "zeta" => "\u{3b6}",
        "eta" => "\u{3b7}",
        "theta" => "\u{3b8}",
        "iota" => "\u{3b9}",
        "kappa" => "\u{3ba}",
        "lambda" => "\u{3bb}",
        "mu" => "\u{3bc}",
        "nu" => "\u{3bd}",
        "xi" => "\u{3be}",
        "pi" => "\u{3c0}",
        "rho" => "\u{3c1}",
        "sigma" => "\u{3c3}",
        "tau" => "\u{3c4}",
        "phi" | "varphi" => "\u{3c6}",
        "chi" => "\u{3c7}",
        "psi" => "\u{3c8}",
        "omega" => "\u{3c9}",
        "Gamma" => "\u{393}",
        "Delta" => "\u{394}",
        "Theta" => "\u{398}",
        "Lambda" => "\u{39b}",
        "Xi" => "\u{39e}",
        "Pi" => "\u{3a0}",
        "Sigma" => "\u{3a3}",
        "Phi" => "\u{3a6}",
        "Psi" => "\u{3a8}",
        "Omega" => "\u{3a9}",
        "cdot" => "\u{b7}",
        "times" => "\u{d7}",
        "pm" => "\u{b1}",
        "infty" => "\u{221e}",
        "le" | "leq" => "\u{2264}",
        "ge" | "geq" => "\u{2265}",
        "approx" => "\u{2248}",
        "neq" | "ne" => "\u{2260}",
        "partial" => "\u{2202}",
        "circ" | "degree" => "\u{b0}",
        "AA" => "\u{c5}",
        "prime" => "\u{2032}",
        "," | ";" | ":" | " " | "quad" | "!" => " ",
        "%" => "%",
        "{" => "{",
        "}" => "}",
        "_" => "_",
        _ => return None,
    })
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
        // A Symbol font code typed as its Windows-1252 character: 0xD6 is the square root.
        let all = |t: &str| -> String {
            parse(t, &base())
                .runs
                .iter()
                .map(|r| r.text.clone())
                .collect()
        };
        assert_eq!(all("W/\\g(\u{D6})Hz"), "W/√Hz");
        assert_eq!(all("\\f:Symbol(\u{B0}a)"), "°α");
        // `18769834__Fig 2(b)` Graph13: another font inside `\g` is not Greek, and the hex form
        // of a Symbol code in the private range is that code.
        assert_eq!(all("\\g(t\\f:Arial(, ns))"), "τ, ns");
        assert_eq!(all("\\g(\\(225))\\g(t\\(xF0F1))"), "⟨τ⟩");
        assert_eq!(all("a\\(x3B1)"), "aα");
        // `21128824` Graph21 and `19550276` Graph1: Symbol codes in the private range.
        assert_eq!(all("cm\\+(\\g(\u{F02D}))\\+(1)"), "cm−1");
        assert_eq!(all("\\g(\u{F07E}\u{F062})"), "∼β");
        assert_eq!(all("\\g(\\(a216))"), "\u{AC}");
    }

    #[test]
    fn latex_in_brackets_and_pictures_from_files() {
        let all = |t: &str| -> String {
            parse(t, &base())
                .runs
                .iter()
                .map(|r| r.text.clone())
                .collect()
        };
        assert_eq!(all("\\b(\\[\\beta\\]=1)"), "β=1");
        assert_eq!(all("\\[n\\]"), "n");
        let r = parse("a\\img(file://\"C:\\x\\Goto.png\", w=30)b", &base());
        assert_eq!(
            r.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            "ab"
        );
        assert_eq!(r.warnings.len(), 1);
        // Not closed: kept as text.
        assert!(all("\\[n").contains('['));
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
        let r = parse("a\\k(1)b", &base());
        assert_eq!(r.runs[0].text, "a\\k(1)b");
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("\\k"));
        let r = parse("end\\", &base());
        assert_eq!(r.runs[0].text, "end\\");
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn rgb_colour_escapes() {
        assert_eq!(
            escape_color(20724987),
            Some(exodus_model::Rgba(251, 60, 60, 255))
        );
        assert_eq!(
            escape_color(33529857),
            Some(exodus_model::Rgba(1, 160, 255, 255))
        );
        assert_eq!(escape_color(2), exodus_model::indexed_color(1));
        for n in [0, -8, 300, 1 << 25, i64::MAX] {
            assert_eq!(escape_color(n), None, "{n}");
        }
    }

    #[test]
    fn stacked_sub_and_superscript() {
        let r = parse("O\\=(4,2\\+(-))x", &base());
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let got: Vec<(&str, Shift)> = r.runs.iter().map(|x| (x.text.as_str(), x.shift)).collect();
        assert_eq!(
            got,
            [
                ("O", Shift::None),
                ("4", Shift::Sub),
                ("2-", Shift::Super),
                ("x", Shift::None)
            ]
        );
        // No comma, or two: kept as an unknown escape.
        assert_eq!(parse("\\=(4)", &base()).warnings.len(), 1);
        assert_eq!(parse("\\=(4,2,1)", &base()).warnings.len(), 1);
    }

    #[test]
    fn an_escape_around_nothing_draws_nothing() {
        let r = parse("P\\^()\\^()a", &base());
        assert!(r.warnings.is_empty());
        assert_eq!(
            r.runs.iter().map(|x| x.text.as_str()).collect::<String>(),
            "Pa"
        );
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
    fn accents_mark_the_last_character() {
        let all = |t: &str| {
            let r = parse(t, &base());
            assert!(r.warnings.is_empty(), "{:?}", r.warnings);
            r.runs.iter().map(|x| x.text.clone()).collect::<String>()
        };
        assert_eq!(all("\\ad(\\g(e)) = 1"), "\u{3b5}\u{307} = 1");
        assert_eq!(all("(b/M) \\ab(x)"), "(b/M) x\u{304}");
        assert_eq!(all("\\at(\\i(P)) (fW)"), "P\u{303} (fW)");
        // around nothing: no mark on the text before
        assert_eq!(all("a\\ad()b"), "ab");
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

    #[test]
    fn colours_fonts_latex_and_layout_escapes() {
        let r = parse("\\c2(red)\\c-8(same)\\c23833912(x)", &base());
        assert_eq!(
            r.runs[0].color,
            Color {
                r: 255,
                g: 0,
                b: 0,
                a: 255
            }
        );
        assert_eq!(r.runs[1].color, Color::BLACK);
        // An RGB colour: `19055200__SEC_Data_Figure_6_.opju` Graph2's green "630 nm".
        assert_eq!(
            r.runs[2].color,
            Color {
                r: 56,
                g: 173,
                b: 107,
                a: 255
            }
        );
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let r = parse(
            "\\f:Times New Roman(T)\\f:Courier New(c)\\f:Arial(a)",
            &base(),
        );
        let f: Vec<FontFamily> = r.runs.iter().map(|x| x.family).collect();
        assert_eq!(f, [FontFamily::Serif, FontFamily::Mono, FontFamily::Sans]);
        // 21966320 ProteinDenat: long names in LaTeX.
        let r = parse("\\q(\\Delta H=\\beta_{0}+\\beta_1 x^2)", &base());
        let t: Vec<(&str, Shift)> = texts(&r);
        assert_eq!(
            t,
            [
                ("\u{394}H=\u{3b2}", Shift::None),
                ("0", Shift::Sub),
                ("+\u{3b2}", Shift::None),
                ("1", Shift::Sub),
                ("x", Shift::None),
                ("2", Shift::Super),
            ]
        );
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let r = parse("\\q(\\foo a) b", &base());
        assert_eq!(r.warnings.len(), 1);
        let r = parse("x\\sep:-20y\\z(12)z", &base());
        let all: String = r.runs.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(all, "xyz");
        assert!(r.warnings.is_empty());
        // Unterminated forms stay text.
        let r = parse("\\q(a \\sep: \\z(", &base());
        assert!(!r.warnings.is_empty());
    }
}
