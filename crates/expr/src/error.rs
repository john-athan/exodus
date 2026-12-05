//! The one error type: a plain reason, the byte span it refers to, and an
//! optional hint.

use crate::ast::Span;
use std::fmt;

/// What went wrong and where. Displays as
/// `unknown function sinn at 4..8; did you mean sin?`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub span: Span,
    pub reason: String,
    pub hint: Option<String>,
}

impl Error {
    pub(crate) fn new(span: Span, reason: impl Into<String>) -> Error {
        Error {
            span,
            reason: reason.into(),
            hint: None,
        }
    }

    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at {}..{}",
            self.reason, self.span.start, self.span.end
        )?;
        if let Some(h) = &self.hint {
            write!(f, "; {h}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

/// Levenshtein distance, for "did you mean" hints.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(!a[i - 1].eq_ignore_ascii_case(&b[j - 1]));
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// The closest candidate within distance 2, if any. Ties go to a candidate
/// the name starts with (`sinn` is `sin` typed long, not `sign`).
pub(crate) fn closest<'a>(
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let lower = name.to_ascii_lowercase();
    candidates
        .map(|c| {
            (
                edit_distance(name, c),
                !lower.starts_with(&c.to_ascii_lowercase()),
                c,
            )
        })
        .filter(|(d, _, _)| *d <= 2 && *d < name.len())
        .min()
        .map(|(_, _, c)| c)
}
