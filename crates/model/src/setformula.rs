//! A column's formula (Origin's Set Column Values, the F(x)= row), as the file stores it:
//! `formula`, then optionally `;\r\n#` and the Before Formula Script, then optionally
//! `;\r\n#$[first:last]`, the rows it fills (`docs/format/column-formula.md`).

/// What separates the parts of the stored text.
const PART: &str = ";\r\n#";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetFormula {
    /// The formula, in the file's words (`col(B)/1000`).
    pub formula: String,
    /// The Before Formula Script (LabTalk), empty when there is none. Read only.
    pub script: String,
    /// The rows the formula fills, from 1: the first, and the last (0: to the end). `None`:
    /// every row.
    pub rows: Option<(usize, usize)>,
    /// Exodus computes the column: the formula was set here, or evaluated as read it gives
    /// exactly the stored values. Otherwise the values are Origin's and never change. Not
    /// stored in the file.
    pub live: bool,
    /// Set here on a column whose formula the file cannot hold: it lasts as long as the
    /// project is open. Not stored in the file.
    pub unsaved: bool,
}

impl SetFormula {
    pub fn new(formula: impl Into<String>) -> SetFormula {
        SetFormula {
            formula: formula.into(),
            ..SetFormula::default()
        }
    }

    /// The parts of a stored text; `None` when it holds neither formula nor script (Origin
    /// keeps a single space for a cleared formula).
    pub fn parse(stored: &str) -> Option<SetFormula> {
        let mut parts = stored.split(PART);
        let formula = parts.next().unwrap_or_default().to_string();
        let mut rest: Vec<&str> = parts.collect();
        let rows = rest.last().and_then(|last| {
            let (a, b) = last
                .strip_prefix("$[")?
                .strip_suffix(']')?
                .split_once(':')?;
            Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))
        });
        if rows.is_some() {
            rest.pop();
        }
        let script = rest.join(PART);
        (!formula.trim().is_empty() || !script.trim().is_empty()).then_some(SetFormula {
            formula,
            script,
            rows,
            ..SetFormula::default()
        })
    }

    /// The text the file stores; [`SetFormula::parse`] reads it back.
    pub fn stored(&self) -> String {
        let mut out = self.formula.clone();
        if !self.script.is_empty() {
            out.push_str(PART);
            out.push_str(&self.script);
        }
        if let Some((a, b)) = self.rows {
            out.push_str(PART);
            out.push_str(&format!("$[{a}:{b}]"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_texts_of_the_corpus_parse_and_write_back() {
        for (text, formula, script, rows) in [
            ("col(B)/1000", "col(B)/1000", "", None),
            (
                "col(data)+164.09;\r\n#$[479:798]",
                "col(data)+164.09",
                "",
                Some((479, 798)),
            ),
            (
                "1*sum.sd;;\r\n#sum(Book5_B);;\r\n#$[1:0]",
                "1*sum.sd;",
                "sum(Book5_B);",
                Some((1, 0)),
            ),
            (";\r\n#range r = 1;", "", "range r = 1;", None),
        ] {
            let f = SetFormula::parse(text).unwrap();
            assert_eq!(
                (f.formula.as_str(), f.script.as_str(), f.rows),
                (formula, script, rows)
            );
            assert_eq!(f.stored(), text);
        }
        assert_eq!(SetFormula::parse(" "), None);
        assert_eq!(SetFormula::parse(""), None);
    }
}
