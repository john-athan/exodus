//! Values that graph texts name in analysis reports (`docs/format/graph-objects.md`, "Report
//! values in texts"): `%([Book6]FitPeaks10,@WL,RegStats.C1.N)` and, with a number format,
//! `$(%([Book6]FitPeaks10,@WL,RegStats.C1.SSR), %9.5E)`. A code without a stored value stays in
//! the text as written and is warned; the renderer leaves it out.

use crate::decode::Warning;
use crate::report::{Reports, Resolved, parse_link, read_reports};
use exodus_model::Severity;
use exodus_model::{Project, Window};

/// Replaces the report codes in the texts of every graph. `bytes` gives the file, read only
/// when a text holds such a code.
pub(crate) fn attach(
    project: &mut Project,
    warnings: &mut Vec<Warning>,
    bytes: impl FnOnce() -> Vec<u8>,
) {
    let graphs: Vec<_> = project
        .root
        .all_windows()
        .into_iter()
        .filter_map(|w| match w {
            Window::Graph(g) => g
                .layers
                .iter()
                .flat_map(|l| l.texts.iter().chain(&l.legend))
                .any(|t| t.text.contains("%(["))
                .then_some(g.id),
            _ => None,
        })
        .collect();
    if graphs.is_empty() {
        return;
    }
    let reports = read_reports(&bytes());
    for id in graphs {
        let Some(Window::Graph(g)) = project.root.window_mut(id) else {
            continue;
        };
        let name = g.name.clone();
        let mut lost = Vec::new();
        for l in &mut g.layers {
            for t in l.texts.iter_mut().chain(l.legend.iter_mut()) {
                if t.text.contains("%([") {
                    t.text = substitute(&t.text, &reports, &mut lost);
                }
            }
        }
        // The reader's own pass over `$(...)` saw these codes before the reports were read.
        warnings.retain(|w| !(w.subject == name && w.message.starts_with("label variable $(%([")));
        warnings.extend(lost.into_iter().map(|code| Warning {
            severity: Severity::Gap,
            offset: 0,
            subject: name.clone(),
            message: format!("label variable {code} has no stored value; left out"),
        }));
    }
}

/// The text with every resolvable code replaced by its value; the others are kept and added
/// to `lost`.
fn substitute(text: &str, reports: &Reports, lost: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = [rest.find("$(%(["), rest.find("%([")]
        .into_iter()
        .flatten()
        .min()
    {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = closing(tail) else {
            rest = tail;
            break;
        };
        let code = &tail[..end];
        match value(code, reports) {
            Some(v) => out.push_str(&v),
            None => {
                out.push_str(code);
                lost.push(code.to_string());
            }
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// The length of the code that starts `text`, up to the parenthesis that closes its first.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            '\n' => return None,
            _ => {}
        }
    }
    None
}

fn value(code: &str, reports: &Reports) -> Option<String> {
    let (reference, format) = match code.strip_prefix("$(") {
        Some(body) => {
            let body = body.strip_suffix(')')?;
            let end = closing(body)?;
            (&body[..end], body[end..].trim().strip_prefix(',')?.trim())
        }
        None => (code, ""),
    };
    let inner = reference.strip_prefix("%([")?.strip_suffix(')')?;
    let (book, inner) = inner.split_once(']')?;
    let mut parts = inner.split(',');
    let (sheet, kind, path) = (parts.next()?, parts.next()?, parts.next()?);
    if kind != "@WL" || parts.next().is_some() {
        return None;
    }
    let link = parse_link(&format!("cell://[{book}]{sheet}!{path}"), "", "")?;
    match reports.resolve(&link)? {
        Resolved::Text(t) if format.is_empty() => Some(t),
        Resolved::Number(v) => number(v, format),
        _ => None,
    }
}

/// A number plainly, or in C's `%9.5E` form; other formats are not known.
fn number(v: f64, format: &str) -> Option<String> {
    if format.is_empty() {
        return Some(format!("{v}"));
    }
    let spec = format.strip_prefix('%')?.strip_suffix('E')?;
    let digits: usize = spec.split_once('.')?.1.parse().ok()?;
    let s = format!("{v:.*e}", digits.min(17));
    let (mantissa, exponent) = s.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let sign = if exponent < 0 { '-' } else { '+' };
    Some(format!("{mantissa}E{sign}{:02}", exponent.unsigned_abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_formats() {
        assert_eq!(number(1267.1, "%9.5E").as_deref(), Some("1.26710E+03"));
        assert_eq!(number(-0.5, "%9.2E").as_deref(), Some("-5.00E-01"));
        assert_eq!(number(1262.0, "").as_deref(), Some("1262"));
        assert_eq!(number(1.0, "d"), None);
        let text = "N=%([B]S,@WL,a.b) S=$(%([B]S,@WL,a.b), %9.5E) %(1) $(@D,D0)";
        let mut lost = Vec::new();
        assert_eq!(substitute(text, &Reports::default(), &mut lost), text);
        assert_eq!(lost.len(), 2);
    }
}
