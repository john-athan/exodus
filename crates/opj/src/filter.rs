//! Data filters (Origin's column filters), as far as a file shows them
//! (`docs/format/filter.md`).
//!
//! Where a worksheet stores a filter is not known: no file of the corpus holds one. An analysis
//! report does say whether its input was filtered (`<DataFilter Label="Data Filter">No</...>` in
//! its notes, `Nein` in German files, `否` in Chinese ones). Any other answer is warned, so that a plot showing every
//! row is not taken for Origin's.

use crate::decode::Warning;
use crate::report::Node;
use exodus_model::Severity;

/// The answers that mean the input was not filtered, as seen in the corpus.
const NOT_FILTERED: [&str; 3] = ["No", "Nein", "否"];

/// One warning per analysis report of the file that says its input was filtered.
pub(crate) fn warnings(bytes: &[u8]) -> Vec<Warning> {
    crate::report::calculations(bytes)
        .iter()
        .filter_map(|(label, tree)| warning(label, tree))
        .collect()
}

fn warning(label: &str, tree: &Node) -> Option<Warning> {
    let answer = filtered(tree)?;
    Some(Warning {
        severity: Severity::Gap,
        offset: 0,
        subject: "data filter".into(),
        message: format!(
            "the report \"{label}\" says its input had a data filter ({answer:?}); data filters \
             are not read, so every row is shown, plotted and fitted"
        ),
    })
}

/// The first `DataFilter` answer under `n` that is not a "no".
fn filtered(n: &Node) -> Option<&str> {
    let text = n.text.trim();
    if n.name == "DataFilter" && !text.is_empty() && !NOT_FILTERED.contains(&text) {
        return Some(text);
    }
    n.children.iter().find_map(filtered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(answer: &str) -> Vec<u8> {
        let xml = format!(
            "<OriginStorage><Calculation Label=\"Linear Fit (1)\"><Notes><DataFilter \
             Label=\"Data Filter\">{answer}</DataFilter></Notes></Calculation></OriginStorage>"
        );
        // A line end, then the record: its length and the XML.
        let mut b = vec![b'\n'];
        b.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        b.extend_from_slice(xml.as_bytes());
        b
    }

    #[test]
    fn only_an_answer_other_than_no_is_warned() {
        assert!(warnings(&file("No")).is_empty());
        assert!(warnings(&file("Nein")).is_empty());
        assert!(warnings(&file("否")).is_empty());
        let w = warnings(&file("Yes"));
        assert_eq!(w.len(), 1);
        assert!(w[0].message.contains("Linear Fit (1)") && w[0].message.contains("Yes"));
    }
}
