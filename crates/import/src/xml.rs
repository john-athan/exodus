//! A small pull parser for the XML of an xlsx file: elements, attributes, text, CDATA and the
//! five named entities and numeric character references. A document type declaration is
//! refused (no entity can expand into more text), and elements carry at most 64 attributes.

use std::borrow::Cow;

const MAX_ATTRS: usize = 64;

pub type Attrs<'a> = Vec<(&'a str, Cow<'a, str>)>;

#[derive(Debug)]
pub enum Tok<'a> {
    /// `<name a="b">`; `empty` for `<name/>`. The name has its namespace prefix removed.
    Open {
        name: &'a str,
        attrs: Attrs<'a>,
        empty: bool,
    },
    Close(&'a str),
    Text(Cow<'a, str>),
}

pub struct Reader<'a> {
    s: &'a str,
    pos: usize,
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, n)| n)
}

/// `a &amp; b` with its entities resolved.
pub fn unescape(s: &str) -> Result<Cow<'_, str>, String> {
    if !s.contains('&') {
        return Ok(Cow::Borrowed(s));
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail
            .find(';')
            .filter(|&e| e <= 10)
            .ok_or("an & in the XML starts no entity")?;
        let ent = &tail[..end];
        match ent {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                let code = if let Some(h) = ent.strip_prefix("#x").or(ent.strip_prefix("#X")) {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = ent.strip_prefix('#') {
                    d.parse().ok()
                } else {
                    None
                };
                out.push(
                    code.and_then(char::from_u32)
                        .ok_or_else(|| format!("the XML entity &{ent}; is not known"))?,
                );
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

impl<'a> Reader<'a> {
    pub fn new(s: &'a str) -> Reader<'a> {
        Reader { s, pos: 0 }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<Tok<'a>>, String> {
        loop {
            let rest = &self.s[self.pos..];
            if rest.is_empty() {
                return Ok(None);
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.pos += end;
                return Ok(Some(Tok::Text(unescape(&rest[..end])?)));
            }
            if let Some(r) = rest.strip_prefix("<!--") {
                let end = r.find("-->").ok_or("an XML comment is never closed")?;
                self.pos += 4 + end + 3;
                continue;
            }
            if let Some(r) = rest.strip_prefix("<![CDATA[") {
                let end = r
                    .find("]]>")
                    .ok_or("an XML CDATA section is never closed")?;
                self.pos += 9 + end + 3;
                return Ok(Some(Tok::Text(Cow::Borrowed(&r[..end]))));
            }
            if rest.starts_with("<!") {
                return Err(
                    "the XML has a document type declaration, which ordinate refuses".into(),
                );
            }
            if let Some(r) = rest.strip_prefix("<?") {
                let end = r.find("?>").ok_or("an XML declaration is never closed")?;
                self.pos += 2 + end + 2;
                continue;
            }
            if let Some(r) = rest.strip_prefix("</") {
                let end = r.find('>').ok_or("an XML end tag is never closed")?;
                self.pos += 2 + end + 1;
                return Ok(Some(Tok::Close(local(r[..end].trim()))));
            }
            // An opening tag: the name, attributes, then `>` or `/>` (a quoted `>` is allowed).
            let body = &rest[1..];
            let mut end = None;
            let mut quote = None;
            for (i, c) in body.char_indices() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, '"' | '\'') => quote = Some(c),
                    (None, '>') => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let end = end.ok_or("an XML tag is never closed")?;
            self.pos += 1 + end + 1;
            let mut inner = &body[..end];
            let empty = inner.ends_with('/');
            if empty {
                inner = &inner[..inner.len() - 1];
            }
            let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
            let name = local(&inner[..name_end]);
            let mut attrs = Vec::new();
            let mut a = inner[name_end..].trim_start();
            while !a.is_empty() {
                let eq = a.find('=').ok_or("an XML attribute has no value")?;
                let key = a[..eq].trim();
                let v = a[eq + 1..].trim_start();
                let q = v.chars().next().filter(|c| *c == '"' || *c == '\'');
                let q = q.ok_or("an XML attribute value is not quoted")?;
                let close = v[1..]
                    .find(q)
                    .ok_or("an XML attribute value is never closed")?;
                if attrs.len() >= MAX_ATTRS {
                    return Err("an XML element has too many attributes".into());
                }
                attrs.push((key, unescape(&v[1..1 + close])?));
                a = v[1 + close + 1..].trim_start();
            }
            return Ok(Some(Tok::Open { name, attrs, empty }));
        }
    }
}

/// The value of attribute `key` (with or without its prefix).
pub fn attr<'a>(attrs: &'a [(&str, Cow<'_, str>)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| *k == key || local(k) == key)
        .map(|(_, v)| v.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(s: &str) -> Result<Vec<String>, String> {
        let mut r = Reader::new(s);
        let mut out = Vec::new();
        while let Some(t) = r.next()? {
            out.push(match t {
                Tok::Open { name, attrs, empty } => format!(
                    "<{name}{}{}>",
                    attrs
                        .iter()
                        .map(|(k, v)| format!(" {k}={v}"))
                        .collect::<String>(),
                    if empty { "/" } else { "" }
                ),
                Tok::Close(n) => format!("</{n}>"),
                Tok::Text(t) => format!("'{t}'"),
            });
        }
        Ok(out)
    }

    #[test]
    fn elements_attributes_entities_and_cdata() {
        let x = r#"<?xml version="1.0"?><x:a k="1&amp;2" j='>'><b/><!-- c --><t>a &lt; b &#x41;&#66;</t><![CDATA[<raw>]]></x:a>"#;
        assert_eq!(
            all(x).unwrap(),
            [
                "<a k=1&2 j=>>",
                "<b/>",
                "<t>",
                "'a < b AB'",
                "</t>",
                "'<raw>'",
                "</a>"
            ]
        );
    }

    #[test]
    fn a_doctype_and_broken_input_are_refused() {
        assert!(all("<!DOCTYPE x [<!ENTITY a 'b'>]><x/>").is_err());
        assert!(all("<a").is_err());
        assert!(all("<a b=1/>").is_err());
        assert!(all("<a>&bogus;</a>").is_err());
    }
}
