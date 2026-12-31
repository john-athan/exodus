//! Names under a categorical axis: labels wrapped to their slot, and the names of a box chart
//! whose later boxes stand in another layer.

use super::{TextMetrics, TextRun, m, runs_width};

/// The label `runs` broken at spaces into lines no wider than `room`, `None` when a single word
/// is wider than that.
pub(super) fn wrap(
    metrics: &dyn TextMetrics,
    runs: &[TextRun],
    room: f64,
) -> Option<Vec<Vec<TextRun>>> {
    // The words, each as the pieces of the runs it is made of.
    let mut words: Vec<Vec<TextRun>> = vec![Vec::new()];
    for run in runs {
        for (i, piece) in run.text.split([' ', '\n']).enumerate() {
            if i > 0 {
                words.push(Vec::new());
            }
            if !piece.is_empty()
                && let Some(word) = words.last_mut()
            {
                word.push(TextRun {
                    text: piece.to_string(),
                    ..run.clone()
                });
            }
        }
    }
    let mut lines: Vec<Vec<TextRun>> = Vec::new();
    for word in words.into_iter().filter(|w| !w.is_empty()) {
        if runs_width(metrics, &word) > room {
            return None;
        }
        if let Some(line) = lines.last_mut() {
            let mut joined = line.clone();
            if let Some(last) = joined.last_mut() {
                last.text.push(' ');
            }
            joined.extend(word.iter().cloned());
            if runs_width(metrics, &joined) <= room {
                *line = joined;
                continue;
            }
        }
        lines.push(word);
    }
    Some(lines)
}

/// The names of the boxes of `layer`, continued with those of further boxes in other layers of
/// the graph over the same x range: `17948755__ALD_Growth_rate.opju` Graph1 has four boxes on
/// its labelled layer and five on the one over it, and Origin names all five positions.
pub(super) fn box_names(
    data: &dyn Fn(&m::ColumnRef) -> String,
    layer: &m::Layer,
    layers: &[m::Layer],
) -> Vec<String> {
    let names = |l: &m::Layer| -> Vec<String> {
        l.plots
            .iter()
            .filter(|p| p.kind == m::PlotKind::Box)
            .flat_map(m::Plot::box_columns)
            .map(data)
            .collect()
    };
    let mut own = names(layer);
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    for other in layers {
        if other.x.categories.is_none()
            && same(other.x.from, layer.x.from)
            && same(other.x.to, layer.x.to)
        {
            let more = names(other);
            let have = own.len();
            own.extend(more.into_iter().skip(have));
        }
    }
    own
}
