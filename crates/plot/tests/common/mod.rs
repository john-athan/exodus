#![allow(dead_code)]

use exodus_model::*;
use exodus_plot::ProjectData;

pub fn col(name: &str, designation: Designation, data: Vec<f64>) -> Column {
    Column {
        name: name.to_string(),
        designation,
        data: ColumnData::Numeric(data),
        ..Column::default()
    }
}

pub fn book(columns: Vec<Column>) -> Vec<Workbook> {
    vec![Workbook {
        id: Default::default(),
        name: "Book1".into(),
        label: String::new(),
        sheets: vec![Worksheet {
            name: "Sheet1".into(),
            columns,
        }],
    }]
}

pub fn cref(column: &str) -> ColumnRef {
    ColumnRef {
        book_id: Default::default(),
        book: "Book1".into(),
        sheet: "Sheet1".into(),
        column: column.into(),
    }
}

pub fn plot(kind: PlotKind, x: &str, y: &str, rgb: (u8, u8, u8), symbol: Symbol) -> Plot {
    Plot {
        kind,
        x: Some(cref(x)),
        y: cref(y),
        y_error: None,
        x_error: None,
        style: PlotStyle {
            color: Rgba(rgb.0, rgb.1, rgb.2, 255),
            line_width: 1.5,
            symbol,
            symbol_size: 7.0,
            dash: vec![],
            ..PlotStyle::default()
        },
        ..Plot::default()
    }
}

pub fn layer(frame: (f64, f64, f64, f64), x: Axis, y: Axis, plots: Vec<Plot>) -> Layer {
    Layer {
        right_y: None,
        exchanged: false,
        space: None,
        frame: Rect {
            x: frame.0,
            y: frame.1,
            width: frame.2,
            height: frame.3,
        },
        x,
        y,
        plots,
        texts: vec![],
        legend: None,
        shapes: vec![],
        color_scale: None,
        pictures: vec![],
        tables: vec![],
        polar: None,
        link: None,
    }
}

pub fn axis(from: f64, to: f64, title: &str) -> Axis {
    Axis {
        from,
        to,
        title: title.into(),
        ..Axis::default()
    }
}

pub fn data(books: &[Workbook]) -> ProjectData<'_> {
    ProjectData::from_workbooks(books)
}

/// A small XML well-formedness checker: one root, balanced and matching tags, quoted unique
/// attributes, only the five predefined entities and numeric references, no `<` in attributes.
pub fn check_xml(s: &str) -> Result<usize, String> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut stack: Vec<String> = Vec::new();
    let mut roots = 0;
    let mut tags = 0;
    let err = |i: usize, m: &str| Err(format!("{m} at char {i}"));
    while i < b.len() {
        if b[i] == '<' {
            if s_at(&b, i, "<?") {
                match find(&b, i, "?>") {
                    Some(e) => i = e + 2,
                    None => return err(i, "unterminated declaration"),
                }
                continue;
            }
            if s_at(&b, i, "<!--") {
                match find(&b, i, "-->") {
                    Some(e) => i = e + 3,
                    None => return err(i, "unterminated comment"),
                }
                continue;
            }
            let closing = b.get(i + 1) == Some(&'/');
            let mut j = i + if closing { 2 } else { 1 };
            let start = j;
            while j < b.len() && !b[j].is_whitespace() && b[j] != '>' && b[j] != '/' {
                j += 1;
            }
            let name: String = b[start..j].iter().collect();
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-_:.".contains(c))
            {
                return err(i, "bad tag name");
            }
            tags += 1;
            if closing {
                while j < b.len() && b[j].is_whitespace() {
                    j += 1;
                }
                if b.get(j) != Some(&'>') {
                    return err(j, "bad closing tag");
                }
                if stack.pop().as_deref() != Some(&name) {
                    return err(i, &format!("mismatched </{name}>"));
                }
                i = j + 1;
                continue;
            }
            let mut attrs: Vec<String> = Vec::new();
            let mut self_close = false;
            loop {
                while j < b.len() && b[j].is_whitespace() {
                    j += 1;
                }
                match b.get(j) {
                    None => return err(j, "unterminated tag"),
                    Some('>') => {
                        j += 1;
                        break;
                    }
                    Some('/') => {
                        if b.get(j + 1) != Some(&'>') {
                            return err(j, "bad empty tag");
                        }
                        self_close = true;
                        j += 2;
                        break;
                    }
                    Some(_) => {
                        let a0 = j;
                        while j < b.len() && b[j] != '=' && !b[j].is_whitespace() && b[j] != '>' {
                            j += 1;
                        }
                        let an: String = b[a0..j].iter().collect();
                        if an.is_empty() || b.get(j) != Some(&'=') {
                            return err(j, "attribute without value");
                        }
                        j += 1;
                        let q = b.get(j).copied();
                        if q != Some('"') && q != Some('\'') {
                            return err(j, "unquoted attribute");
                        }
                        j += 1;
                        let v0 = j;
                        while j < b.len() && Some(b[j]) != q {
                            if b[j] == '<' {
                                return err(j, "< in attribute");
                            }
                            j += 1;
                        }
                        if j >= b.len() {
                            return err(j, "unterminated attribute");
                        }
                        let v: String = b[v0..j].iter().collect();
                        check_entities(&v).map_err(|e| format!("{e} in attribute {an}"))?;
                        if attrs.contains(&an) {
                            return err(j, &format!("duplicate attribute {an}"));
                        }
                        attrs.push(an);
                        j += 1;
                        if !matches!(b.get(j), Some(c) if c.is_whitespace() || *c == '>' || *c == '/')
                        {
                            return err(j, "no space between attributes");
                        }
                    }
                }
            }
            if stack.is_empty() {
                roots += 1;
                if roots > 1 {
                    return err(i, "second root element");
                }
            }
            if !self_close {
                stack.push(name);
            }
            i = j;
        } else {
            let start = i;
            while i < b.len() && b[i] != '<' {
                i += 1;
            }
            let text: String = b[start..i].iter().collect();
            check_entities(&text)?;
            if stack.is_empty() && !text.trim().is_empty() {
                return err(start, "text outside the root");
            }
            if text
                .chars()
                .any(|c| (c as u32) < 0x20 && !matches!(c, '\n' | '\t' | '\r'))
            {
                return err(start, "control character");
            }
        }
    }
    if !stack.is_empty() {
        return Err(format!("unclosed tags {stack:?}"));
    }
    if roots != 1 {
        return Err("no root element".into());
    }
    Ok(tags)
}

fn s_at(b: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(k, c)| b.get(i + k) == Some(&c))
}

fn find(b: &[char], from: usize, pat: &str) -> Option<usize> {
    (from..b.len()).find(|&i| s_at(b, i, pat))
}

fn check_entities(s: &str) -> Result<(), String> {
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        let after = &rest[p + 1..];
        let Some(semi) = after.find(';') else {
            return Err("unterminated entity".into());
        };
        let ent = &after[..semi];
        let ok = matches!(ent, "amp" | "lt" | "gt" | "quot" | "apos")
            || ent
                .strip_prefix("#x")
                .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
            || ent
                .strip_prefix('#')
                .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
        if !ok {
            return Err(format!("bad entity &{ent};"));
        }
        rest = &after[semi + 1..];
    }
    Ok(())
}

#[test]
fn checker_catches_errors() {
    assert!(check_xml("<a><b x=\"1\"/></a>").is_ok());
    assert!(check_xml("<a><b></a>").is_err());
    assert!(check_xml("<a>x & y</a>").is_err());
    assert!(check_xml("<a x=1/>").is_err());
    assert!(check_xml("<a/><b/>").is_err());
    assert!(check_xml("<a x=\"1\" x=\"2\"/>").is_err());
    assert!(check_xml("<a>&lt;&#x2212;</a>").is_ok());
}
