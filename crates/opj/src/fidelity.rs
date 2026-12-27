//! Whether Exodus draws a graph window faithfully, and Origin's own picture of it.
//!
//! Every graph window of a project is classified from what the reader says about it: the
//! warnings it raised for that window (their texts are the evidence; each is sorted into a
//! level and a short label by [`classify_warning`]) and what the decoded graph holds. The
//! app shows Origin's stored thumbnail in place of the drawing when the level is
//! [`Fidelity::Unsupported`], and offers it as a comparison for the other levels.
//! `docs/features.md`, "Reading fidelity".

use crate::decode::Warning;
use exodus_model::{Graph, WindowId};

/// How far Exodus's drawing of a graph can be trusted, worst last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fidelity {
    /// Nothing the reader knows of is left out or approximated.
    Faithful,
    /// Everything stored is drawn, some of it with a stand-in (a line style the reader does not
    /// know is drawn solid).
    Approximate,
    /// Part of what is stored is not drawn (an object, error bars, a plot of an unknown kind),
    /// the rest is.
    Incomplete,
    /// The window cannot be drawn: a 3D, pie, ternary or layout window, or every plot was left
    /// out.
    Unsupported,
}

/// One reason a graph is not faithful: how bad it is, a short label for the badge, and every
/// message of the reader behind it (for the tooltip).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub level: Fidelity,
    pub label: &'static str,
    pub details: Vec<String>,
}

/// The verdict on one graph window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessment {
    pub level: Fidelity,
    /// Worst first.
    pub issues: Vec<Issue>,
}

impl Assessment {
    /// The badge text: the labels of the worst level, joined, with the count of the rest.
    pub fn reason(&self) -> String {
        let worst: Vec<&str> = self
            .issues
            .iter()
            .filter(|i| i.level == self.level)
            .map(|i| i.label)
            .collect();
        let more = self.issues.len() - worst.len();
        let mut s = worst.join(", ");
        if more > 0 {
            s.push_str(&format!(" (+{more} more)"));
        }
        s
    }

    /// Every issue with its messages, one per line: what Exodus cannot draw yet.
    pub fn explanation(&self) -> String {
        let mut lines = Vec::new();
        for i in &self.issues {
            lines.push(format!("{}:", i.label));
            for d in i.details.iter().take(3) {
                lines.push(format!("  {d}"));
            }
            if i.details.len() > 3 {
                lines.push(format!("  and {} more", i.details.len() - 3));
            }
        }
        lines.join("\n")
    }
}

/// A graph window with what the file stores of how it looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphPreview {
    pub id: WindowId,
    pub name: String,
    /// Origin's own thumbnail of the window: one PNG, `.opju` only.
    pub png: Option<Vec<u8>>,
    pub assessment: Assessment,
}

/// The level and badge label of one warning of a graph window.
pub fn classify_warning(msg: &str) -> (Fidelity, &'static str) {
    use Fidelity::{Approximate, Incomplete, Unsupported};
    let has = |s: &str| msg.contains(s);
    // The whole window is not drawn.
    if has("ternary graph") {
        return (Unsupported, "ternary graph");
    }
    if has("3D surface graph not decoded") {
        return (Unsupported, "3D surface graph");
    }
    if has("3D scatter graph") {
        return (Unsupported, "3D scatter graph");
    }
    if has("3D bar graph") {
        return (Unsupported, "3D bar graph");
    }
    if has("3D waterfall") {
        return (Incomplete, "waterfall drawn flat");
    }
    if has("3D surface: ") {
        return (Approximate, "3D drawn by Exodus");
    }
    if has("graph with curve type") {
        return (Unsupported, "3D, pie or contour graph");
    }
    if has("graph has no resolution field") {
        return (Unsupported, "page size not stored");
    }
    if has("has no model equivalent; graph not decoded") {
        return (Unsupported, "axis scale not supported");
    }
    // A part of it is left out.
    if has("may not be the one Origin shows") {
        return (Approximate, "placed window uncertain");
    }
    if has("layout object") {
        return (Incomplete, "object on the page not drawn");
    }
    if has("values printed in the cells") {
        return (Incomplete, "cell values not drawn");
    }
    if has("colour-mapped") || has("colour map") || has("colour levels") {
        return (Incomplete, "colour map not drawn");
    }
    if has("plot kind") || has("plot not decoded") || has("plot not drawn") {
        return (Incomplete, "plot not drawn");
    }
    if has("error bar not decoded") {
        return (Incomplete, "error bars not drawn");
    }
    if has("axis break") && (has("not drawn") || has("not decoded")) {
        return (Incomplete, "axis break not drawn");
    }
    if has("tick label") && (has("left out") || has("cannot be computed")) {
        return (Incomplete, "tick labels left out");
    }
    if has("legend names hidden plot") {
        return (Approximate, "legend entry of a hidden plot left out");
    }
    if has("legend") && (has("left out") || has("not drawn")) {
        return (Incomplete, "legend entry left out");
    }
    if has("point style") && has("not drawn") {
        return (Incomplete, "point style not drawn");
    }
    if has("embedded picture") {
        return (Incomplete, "picture not drawn");
    }
    if has("table \"") && has("usual cell styles") {
        return (Approximate, "table styles approximated");
    }
    if has("table \"") {
        return (Incomplete, "table not drawn");
    }
    if has("LaTeX image") {
        return (Incomplete, "LaTeX image not drawn");
    }
    if has("bracket \"") || has("polygon \"") {
        return (Incomplete, "bracket or polygon not drawn");
    }
    if has("not drawn") || has("not decoded") {
        return (Incomplete, "object not drawn");
    }
    if has("kept as text") || has("text may be in a double-byte") {
        return (Approximate, "text approximated");
    }
    (Approximate, "style approximated")
}

/// The verdict on `graph` given the reader's messages for its window.
///
/// The rule: the worst level any message names; a graph that draws no plot at all although
/// plots were left out is [`Fidelity::Unsupported`] too, and so is a window the reader did not
/// decode (a placeholder without layers).
pub fn classify(graph: &Graph, messages: &[&str]) -> Assessment {
    let mut issues: Vec<Issue> = Vec::new();
    for m in messages {
        let (level, label) = classify_warning(m);
        match issues.iter_mut().find(|i| i.label == label) {
            Some(i) => i.details.push((*m).to_string()),
            None => issues.push(Issue {
                level,
                label,
                details: vec![(*m).to_string()],
            }),
        }
    }
    let draws = graph
        .layers
        .iter()
        .any(|l| !l.plots.is_empty() || !l.pictures.is_empty() || l.space.is_some());
    let plots_lost = issues
        .iter()
        .any(|i| matches!(i.label, "plot not drawn" | "colour map not drawn"));
    if graph.layers.is_empty() && !issues.iter().any(|i| i.level == Fidelity::Unsupported) {
        issues.push(Issue {
            level: Fidelity::Unsupported,
            label: "window not decoded",
            details: vec!["the reader did not decode this window".into()],
        });
    } else if !draws && plots_lost {
        for i in &mut issues {
            if matches!(i.label, "plot not drawn" | "colour map not drawn") {
                i.level = Fidelity::Unsupported;
            }
        }
    }
    issues.sort_by_key(|i| std::cmp::Reverse(i.level));
    Assessment {
        level: issues.first().map_or(Fidelity::Faithful, |i| i.level),
        issues,
    }
}

/// Every graph window of the project with its verdict and thumbnail.
///
/// `starts[i]` is the file offset of the header record of window `i` (ids count from 1 in file
/// order), `thumbs[i]` its PNG. A warning belongs to a window by the window's name; when
/// several windows share a name, by the offset range between its header and the next one's.
pub(crate) fn previews(
    project: &exodus_model::Project,
    warnings: &[Warning],
    starts: &[usize],
    thumbs: &[Option<Vec<u8>>],
) -> Vec<GraphPreview> {
    let mut by_start: Vec<usize> = starts.to_vec();
    by_start.sort_unstable();
    let mut names: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for w in project.root.all_windows() {
        *names.entry(w.name()).or_default() += 1;
    }
    let mut out = Vec::new();
    for w in project.root.all_windows() {
        let exodus_model::Window::Graph(g) = w else {
            continue;
        };
        let index = (g.id.0 as usize).checked_sub(1);
        let range = index.and_then(|i| starts.get(i)).map(|&s| {
            let end = by_start
                .iter()
                .copied()
                .find(|&o| o > s)
                .unwrap_or(usize::MAX);
            (s, end)
        });
        let shared = names.get(g.name.as_str()).copied().unwrap_or(0) > 1;
        let msgs: Vec<&str> = warnings
            .iter()
            .filter(|x| x.subject == g.name)
            .filter(|x| !shared || range.is_none_or(|(s, e)| x.offset >= s && x.offset < e))
            .map(|x| x.message.as_str())
            .collect();
        out.push(GraphPreview {
            id: g.id,
            name: g.name.clone(),
            png: index.and_then(|i| thumbs.get(i)).cloned().flatten(),
            assessment: classify(g, &msgs),
        });
    }
    out
}

/// The pixels of a stored preview: width, height and 8-bit RGBA, at most
/// [`crate::png::KEEP_PIXELS`] of them. `None` when the PNG is one the bounded decoder refuses.
pub fn decode_preview(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let img = crate::png::decode_png(png).ok()?;
    let img = crate::png::reduce(img, crate::png::KEEP_PIXELS);
    Some((img.width, img.height, img.rgba))
}

/// Width and height of a PNG from its header, without decoding it.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let w = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?);
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Layer, Plot};

    fn graph(plots: usize) -> Graph {
        let l = Layer {
            plots: vec![Plot::default(); plots],
            ..Layer::default()
        };
        Graph {
            layers: vec![l],
            ..Graph::default()
        }
    }

    #[test]
    fn a_graph_without_messages_is_faithful() {
        let a = classify(&graph(1), &[]);
        assert_eq!(a.level, Fidelity::Faithful);
        assert!(a.issues.is_empty());
    }

    #[test]
    fn whole_window_messages_are_unsupported() {
        for (m, label) in [
            ("ternary graph; not decoded", "ternary graph"),
            (
                "graph with curve type 211 (3D, ternary, polar, pie or contour); not decoded",
                "3D, pie or contour graph",
            ),
            (
                "axis scale code 9 has no model equivalent; graph not decoded",
                "axis scale not supported",
            ),
        ] {
            let a = classify(&Graph::default(), &[m]);
            assert_eq!(a.level, Fidelity::Unsupported, "{m}");
            assert_eq!(a.issues[0].label, label);
        }
    }

    #[test]
    fn a_window_with_no_layers_and_no_message_is_still_unsupported() {
        let a = classify(&Graph::default(), &[]);
        assert_eq!(a.level, Fidelity::Unsupported);
        assert_eq!(a.reason(), "window not decoded");
    }

    #[test]
    fn a_dropped_part_beside_drawn_plots_is_incomplete() {
        for m in [
            "plot kind 230 has no model equivalent; plot not decoded",
            "drawn object \"Rect\" not drawn: bad",
            "embedded picture \"x\" not drawn: PNG refused",
            "table \"Table1\" not drawn: its contents are not decoded",
            "error bar not decoded: no y",
            "left axis break not drawn",
            "tick label formula \"x\" (f) cannot be computed; the labels on that side are left out",
        ] {
            let a = classify(&graph(2), &[m]);
            assert_eq!(a.level, Fidelity::Incomplete, "{m}");
        }
    }

    #[test]
    fn every_plot_dropped_makes_the_graph_unsupported() {
        let m =
            "contour from XYZ columns (curve type 243) not drawn: its colour map is not decoded";
        assert_eq!(classify(&graph(0), &[m]).level, Fidelity::Unsupported);
        assert_eq!(classify(&graph(1), &[m]).level, Fidelity::Incomplete);
        // an object dropped from a graph with no plots is not a lost plot
        let o = "drawn object \"A\" not drawn: bad";
        assert_eq!(classify(&graph(0), &[o]).level, Fidelity::Incomplete);
    }

    #[test]
    fn a_stand_in_is_approximate_and_the_worst_level_wins() {
        let s = "line style 9 not known; drawn solid";
        assert_eq!(classify(&graph(1), &[s]).level, Fidelity::Approximate);
        let o = "drawn object \"A\" not drawn: bad";
        let a = classify(&graph(1), &[s, o, o]);
        assert_eq!(a.level, Fidelity::Incomplete);
        assert_eq!(a.issues[0].details.len(), 2);
        assert_eq!(a.reason(), "object not drawn (+1 more)");
        assert!(a.explanation().contains("line style 9"));
    }

    #[test]
    fn warnings_are_assigned_by_name_and_by_range_when_names_repeat() {
        use exodus_model::{Folder, Project, Window};
        let g = |id: u32| {
            Window::Graph(Graph {
                id: WindowId(id),
                name: "G".into(),
                ..graph(1)
            })
        };
        let p = Project {
            root: Folder {
                windows: vec![g(1), g(2)],
                ..Folder::default()
            },
            ..Project::default()
        };
        let w = |offset, message: &str| Warning {
            offset,
            subject: "G".into(),
            message: message.into(),
        };
        let warnings = [w(150, "drawn object \"A\" not drawn: bad")];
        let thumbs = [Some(vec![1u8]), None];
        let out = previews(&p, &warnings, &[100, 200], &thumbs);
        assert_eq!(out[0].assessment.level, Fidelity::Incomplete);
        assert_eq!(out[1].assessment.level, Fidelity::Faithful);
        assert_eq!(out[0].png.as_deref(), Some(&[1u8][..]));
        assert_eq!(out[1].png, None);
    }

    #[test]
    fn png_size_reads_the_header() {
        let mut p = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        p.extend_from_slice(&200u32.to_be_bytes());
        p.extend_from_slice(&150u32.to_be_bytes());
        assert_eq!(png_size(&p), Some((200, 150)));
        assert_eq!(png_size(&p[..20]), None);
    }
}
