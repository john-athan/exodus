//! Project Report. Reader notes are grouped for browsing, with their original
//! text and file offsets preserved. Drawing issues already carry a window ID.
//! An ambiguous name in a reader note must never pick an arbitrary window.
//! What Exodus falls short of comes first and is what the counts and badges count; how the
//! file itself is (a legend that lists a deleted plot) follows as notes.
use crate::inspector::short;
use crate::layout::contains;
use crate::paint::{Painter, inset, mono, sans, with_alpha, wrap_width};
use crate::studio::{mid, rect};
use crate::symbols::Symbol;
use crate::view::{Hover, Viewer};
use exodus_model::WindowId;
use exodus_scene::{HAlign, Point, Rect, TextMetrics};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Group {
    Pictures,
    Tables,
    Plots,
    Legends,
    Labels,
    Formulas,
    Project,
    Other,
}

impl Group {
    fn for_message(subject: &str, body: &str) -> Self {
        let s = body.to_ascii_lowercase();
        if s.contains("picture") {
            Self::Pictures
        } else if s.contains("table ") && s.contains("not drawn") {
            Self::Tables
        } else if s.contains("legend") {
            Self::Legends
        } else if s.contains("label variable") {
            Self::Labels
        } else if s.contains("formula") || s.contains("link") {
            Self::Formulas
        } else if s.contains("plot") || s.contains("layer ") || s.contains("axis") {
            Self::Plots
        } else if subject.starts_with("project") {
            Self::Project
        } else {
            Self::Other
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Pictures => "Pictures in drawings",
            Self::Tables => "Tables in drawings",
            Self::Plots => "Plots, axes and layers",
            Self::Legends => "Legend entries",
            Self::Labels => "Label variables",
            Self::Formulas => "Formulas and links",
            Self::Project => "Project structure and metadata",
            Self::Other => "Other messages",
        }
    }
}

pub struct Entry {
    pub subject: String,
    pub target: Option<WindowId>,
    pub message: String,
    pub offset: Option<String>,
    /// About the file, not about Exodus.
    pub note: bool,
    group: Group,
    body: Vec<String>,
}

impl Entry {
    fn new(
        subject: String,
        message: String,
        offset: Option<String>,
        target: Option<WindowId>,
    ) -> Self {
        let group = Group::for_message(&subject, &message);
        Self {
            subject,
            message,
            offset,
            target,
            note: false,
            group,
            body: Vec::new(),
        }
    }
    fn noted(mut self) -> Self {
        self.note = true;
        self
    }
    fn height(&self) -> f64 {
        43. + self.body.len() as f64 * 18. + if self.offset.is_some() { 20. } else { 0. }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    /// The first of a pair says whether it is a group of notes: they come last.
    Group((bool, Group)),
    Entry(usize),
    All,
}

#[derive(Default)]
pub struct Report {
    pub graph: Option<WindowId>,
    pub entries: Vec<Entry>,
    groups: BTreeMap<(bool, Group), Vec<usize>>,
    open: BTreeSet<(bool, Group)>,
    width: f64,
    pub scroll: f64,
    focus: Option<Item>,
}

struct Layout {
    head: Rect,
    list: Rect,
    items: Vec<(Item, Rect)>,
    /// The heading over the notes.
    notes: Option<Rect>,
    max: f64,
}

impl Report {
    fn new(graph: Option<WindowId>, entries: Vec<Entry>) -> Self {
        let mut r = Self {
            graph,
            entries,
            ..Default::default()
        };
        for (i, e) in r.entries.iter().enumerate() {
            r.groups.entry((e.note, e.group)).or_default().push(i);
        }
        if graph.is_some() || r.entries.len() <= 5 || r.groups.len() == 1 {
            r.open.extend(r.groups.keys().copied());
        }
        r
    }

    pub fn describe(&self) -> String {
        match self.focus {
            Some(Item::Entry(k)) => self
                .entries
                .get(k)
                .map(|e| format!("{}. {}", e.subject, e.message)),
            Some(Item::Group(g)) => Some(format!(
                "{}{}, {}. {}",
                if g.0 { "Note: " } else { "" },
                g.1.name(),
                self.groups.get(&g).map_or(0, Vec::len),
                if self.open.contains(&g) {
                    "Expanded"
                } else {
                    "Collapsed"
                }
            )),
            Some(Item::All) => Some("Open the full project report".into()),
            None => None,
        }
        .unwrap_or_else(|| {
            format!(
                "Project Report. {} messages. Use the arrow keys to review them.",
                self.entries.len()
            )
        })
    }

    fn enabled(&self, item: Item) -> bool {
        match item {
            Item::Entry(i) => self.entries.get(i).is_some_and(|e| e.target.is_some()),
            _ => true,
        }
    }

    fn layout(&mut self, area: Rect, ui: &dyn TextMetrics) -> Layout {
        let narrow = area.width < 550.;
        let pad = if narrow { 12. } else { 32. };
        let w = (area.width - 2. * pad).clamp(0., 748.);
        let x = mid(area).x - w / 2.;
        let head_h = (if area.height < 410. { 58.0_f64 } else { 98. }).min(area.height * 0.34);
        let head = rect(x, area.y, w, head_h);
        let list = rect(x - 3., area.y + head_h, w + 6., area.height - head_h);
        if w != self.width {
            self.width = w;
            for e in &mut self.entries {
                e.body.clear()
            }
        }
        let mut items = Vec::new();
        if self.graph.is_some() {
            let ww = if narrow { 48. } else { 150. };
            items.push((Item::All, rect(x + w - ww, mid(head).y - 20., ww, 40.)));
        }
        let mut y = list.y + 4.;
        let mut notes = None;
        for (&g, ids) in &self.groups {
            if g.0 && notes.is_none() {
                y += 10.;
                notes = Some(rect(x, y, w, 48.));
                y += 54.;
            }
            items.push((Item::Group(g), rect(x, y, w, 50.)));
            y += 50.;
            if self.open.contains(&g) {
                for &i in ids {
                    let e = &mut self.entries[i];
                    if e.body.is_empty() {
                        e.body = wrap_width(&e.message, (w - 54.).max(40.), &|s| {
                            ui.width(&sans(s, 13., false, exodus_scene::Color::BLACK))
                        });
                    }
                    items.push((Item::Entry(i), rect(x, y, w, e.height())));
                    y += e.height();
                }
            }
            y += 8.;
        }
        let max = (y + 12. - list.y - list.height).max(0.);
        self.scroll = self.scroll.clamp(0., max);
        for (i, r) in &mut items {
            if *i != Item::All {
                r.y -= self.scroll;
            }
        }
        if let Some(r) = &mut notes {
            r.y -= self.scroll;
        }
        Layout {
            head,
            list,
            items,
            notes,
            max,
        }
    }
    fn reveal(&mut self, item: Item, layout: &Layout) {
        if let Some((_, r)) = layout
            .items
            .iter()
            .find(|(k, _)| *k == item && item != Item::All)
        {
            let a = layout.list;
            let delta = (r.y + r.height - a.y - a.height + 6.)
                .max(0.)
                .min(r.y - a.y - 4.);
            self.scroll = (self.scroll + delta).clamp(0., layout.max);
        }
    }
}

impl Viewer {
    pub fn warning_count(&self) -> usize {
        let open: BTreeSet<_> = self.ws.panes.values().filter_map(|p| p.current()).collect();
        self.reader_warnings.len()
            + open
                .into_iter()
                .filter_map(|i| self.graphs.get(&i))
                .map(|g| g.warnings.len() + usize::from(g.error.is_some()))
                .sum::<usize>()
    }

    fn project_entries(&self) -> Vec<Entry> {
        let mut names = BTreeMap::new();
        for (i, r) in self.rows.iter().enumerate() {
            if r.is_window
                && let Some(w) = self.window(i)
            {
                names
                    .entry(w.name())
                    .and_modify(|v| *v = None)
                    .or_insert(Some(self.window_id(i)));
            }
        }
        let mut entries = Vec::with_capacity(self.warning_count());
        let read = self.reader_warnings.iter().map(|l| (l, false));
        for (line, note) in read.chain(self.reader_notes.iter().map(|l| (l, true))) {
            let (subject, message, offset) = crate::view::split_warning(line);
            let name = subject
                .rsplit_once(" (")
                .filter(|(_, end)| end.ends_with(" windows of this name)"))
                .map_or(subject.as_str(), |(s, _)| s);
            let target = names.get(name).copied().flatten();
            let e = Entry::new(subject, message, offset, target);
            entries.push(if note { e.noted() } else { e });
        }
        let open: BTreeSet<_> = self.ws.panes.values().filter_map(|p| p.current()).collect();
        for i in open {
            if let Some(g) = self.graphs.get(&i) {
                let subject = crate::view::tab_label(&self.project, &self.rows[i]);
                let id = self.window_id(i);
                for line in &g.warnings {
                    let (_, msg, offset) = crate::view::split_warning(line);
                    entries.push(Entry::new(subject.clone(), msg, offset, Some(id)));
                }
                for line in &g.notes {
                    let (_, msg, offset) = crate::view::split_warning(line);
                    entries.push(Entry::new(subject.clone(), msg, offset, Some(id)).noted());
                }
                if let Some(s) = &g.error {
                    entries.push(Entry::new(subject, s.clone(), None, Some(id)));
                }
            }
        }
        entries
    }

    pub fn open_project_report(&mut self, row: Option<usize>) {
        let graph = row.map(|i| self.window_id(i));
        let entries = match row.and_then(|i| self.graph_issue(i)) {
            Some(a) => a
                .issues
                .iter()
                .flat_map(|issue| {
                    let details = if issue.details.is_empty() {
                        vec![issue.label.to_owned()]
                    } else {
                        issue.details.clone()
                    };
                    details
                        .into_iter()
                        .map(move |d| Entry::new(issue.label.into(), d, None, graph))
                })
                .collect(),
            None => self.project_entries(),
        };
        self.studio.report = Report::new(graph, entries);
        self.show_warnings = true;
        self.studio.drawer = None;
        self.search.focused = false;
        self.hover = Hover::None;
    }

    pub fn toggle_report(&mut self) {
        if self.show_warnings {
            self.show_warnings = false
        } else {
            self.open_project_report(None)
        }
    }

    pub fn report_hit(&mut self, area: Rect, pos: Point) -> Option<Item> {
        let r = &mut self.studio.report;
        let l = r.layout(area, &self.ui);
        l.items
            .into_iter()
            .find(|(k, b)| {
                r.enabled(*k) && contains(*b, pos) && (*k == Item::All || contains(l.list, pos))
            })
            .map(|(i, _)| i)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn report_target(&mut self, k: usize) -> Option<Point> {
        if !self.show_warnings {
            return None;
        }
        let area = self.chrome().center;
        let r = &mut self.studio.report;
        let e = r.entries.get(k)?;
        let group = (e.note, e.group);
        r.open.insert(group);
        let l = r.layout(area, &self.ui);
        r.reveal(Item::Entry(k), &l);
        r.layout(area, &self.ui)
            .items
            .into_iter()
            .find(|(i, _)| *i == Item::Entry(k))
            .map(|(_, b)| mid(b))
    }

    fn invoke_report(&mut self, item: Item) {
        match item {
            Item::Group(g) => {
                let r = &mut self.studio.report;
                if !r.open.remove(&g) {
                    r.open.insert(g);
                }
            }
            Item::Entry(k) => {
                if let Some(id) = self.studio.report.entries.get(k).and_then(|e| e.target)
                    && let Some(i) = self.row_of(id)
                {
                    self.show_warnings = false;
                    if self.studio.report.graph != Some(id) {
                        self.open_from_project(i, false);
                        self.reveal_shown_folder();
                        self.reveal_project_row(i);
                    }
                }
            }
            Item::All => self.open_project_report(None),
        }
    }

    pub fn press_warning(&mut self, area: Rect, pos: Point) {
        self.studio.report.focus = None;
        if let Some(i) = self.report_hit(area, pos) {
            self.invoke_report(i);
        }
    }

    pub fn report_key(&mut self, text: &str, key: u16, shift: bool) -> bool {
        use crate::textedit::*;
        if !self.show_warnings || self.studio.drawer.is_some() {
            return false;
        }
        if key == KEY_ESC || text.eq_ignore_ascii_case("w") {
            self.show_warnings = false;
            return true;
        }
        if text.eq_ignore_ascii_case("d") {
            self.mode.toggle(self.system_dark);
            return true;
        }
        let area = self.chrome().center;
        let r = &mut self.studio.report;
        let l = r.layout(area, &self.ui);
        let buttons: Vec<_> = l
            .items
            .iter()
            .map(|(k, _)| *k)
            .filter(|k| r.enabled(*k))
            .collect();
        let k = buttons.iter().position(|k| Some(*k) == r.focus);
        match key {
            KEY_TAB | 125 | 126 if !buttons.is_empty() => {
                let n = buttons.len();
                let back = key == 126 || (key == KEY_TAB && shift);
                let next = if back {
                    (k.unwrap_or(0) + n - 1) % n
                } else {
                    k.map_or(0, |i| (i + 1) % n)
                };
                r.focus = Some(buttons[next]);
                r.reveal(buttons[next], &l);
            }
            KEY_RETURN | KEY_ENTER | 49 => {
                if let Some(i) = r.focus {
                    self.invoke_report(i);
                }
            }
            KEY_HOME => r.scroll = 0.,
            KEY_END => r.scroll = l.max,
            116 => r.scroll = (r.scroll - l.list.height * 0.9).max(0.),
            121 => r.scroll = (r.scroll + l.list.height * 0.9).min(l.max),
            _ => {}
        }
        true
    }

    pub fn warnings_panel(&mut self, p: &mut Painter<'_>, area: Rect) {
        let t = p.th;
        p.fill(area, t.win);
        p.clip(area);
        let drawing = self
            .studio
            .report
            .graph
            .and_then(|id| self.row_of(id))
            .map(|row| crate::view::tab_label(&self.project, &self.rows[row]));
        let r = &mut self.studio.report;
        let l = r.layout(area, &self.ui);
        let n = r.entries.iter().filter(|e| !e.note).count();
        let notes = r.entries.len() - n;
        let head = l.head;
        let narrow = head.width < 525.;
        let ww = if drawing.is_none() {
            0.
        } else if narrow {
            55.
        } else {
            161.
        };
        let title = if let Some(label) = &drawing {
            format!("{label} · Drawing report")
        } else if n == 0 {
            "No warnings".into()
        } else {
            crate::draw::plural(n, "project warning", "project warnings")
        };
        let cy = mid(head).y;
        let source_summary;
        let hint = if drawing.is_some() {
            "These issues affect the exported figure."
        } else if n == 0 {
            "Exodus shows everything it found in this project."
        } else if n > self.reader_warnings.len() {
            let reader = self.reader_warnings.len();
            source_summary = format!("{reader} from the file · {} from open drawings", n - reader);
            &source_summary
        } else if narrow {
            "Expand a group to review its messages."
        } else {
            "Expand a group to see the original messages. Select a linked window to open it."
        };
        let sub = head.height >= 56.;
        short(
            p,
            rect(
                head.x,
                cy - if sub { 25. } else { 13. },
                head.width - ww,
                26.,
            ),
            &title,
            if narrow { 18. } else { 21. },
            true,
            t.text,
            HAlign::Left,
        );
        if sub {
            short(
                p,
                rect(head.x, cy + 4., head.width - ww, 19.),
                hint,
                13.,
                false,
                t.muted,
                HAlign::Left,
            );
        }
        let focused = |item: Item| r.focus == Some(item);
        let over = |item: Item| self.hover == Hover::Warning(item);
        for &(item, b) in &l.items {
            if item != Item::All {
                break;
            }
            p.round(
                b,
                14.,
                Some(if over(item) { t.soft } else { t.panel }),
                Some(if focused(item) { t.focus } else { t.line }),
            );
            p.symbol(
                Symbol::Report,
                b.x + if narrow { 24. } else { 21. },
                mid(b).y,
                17.,
                t.link,
            );
            if !narrow {
                p.text(
                    b.x + 38.,
                    mid(b).y,
                    "Project Report",
                    13.,
                    true,
                    t.link,
                    HAlign::Left,
                );
            }
        }
        p.clip(l.list);
        if let Some(b) = l.notes {
            let title = crate::draw::plural(notes, "note about this file", "notes about this file");
            short(
                p,
                rect(b.x, b.y, b.width, 24.),
                &title,
                15.,
                true,
                t.text,
                HAlign::Left,
            );
            short(
                p,
                rect(b.x, b.y + 23., b.width, 19.),
                "The project was saved like this. None of this is a fault in Exodus.",
                13.,
                false,
                t.muted,
                HAlign::Left,
            );
        }

        for &(item, b) in &l.items {
            if let Item::Group(g) = item {
                let group = b.y;
                let mut bottom = b.y + b.height;
                if r.open.contains(&g) {
                    bottom += r.groups[&g]
                        .iter()
                        .map(|&k| r.entries[k].height())
                        .sum::<f64>();
                }
                if bottom > l.list.y && group < l.list.y + l.list.height {
                    p.round(
                        rect(b.x, group, b.width, bottom - group),
                        15.,
                        Some(t.panel),
                        Some(t.line),
                    );
                }
            }
            if item == Item::All || b.y + b.height < l.list.y || b.y > l.list.y + l.list.height {
                continue;
            }
            if over(item) && r.enabled(item) {
                p.round(inset(b, 3.), 11., Some(t.soft), None);
            }
            match item {
                Item::All => {}
                Item::Group(g) => {
                    let cy = mid(b).y;
                    let open = r.open.contains(&g);
                    p.symbol(
                        if open { Symbol::Down } else { Symbol::Right },
                        b.x + 21.,
                        cy,
                        16.,
                        t.muted,
                    );
                    short(
                        p,
                        rect(b.x + 41., b.y, b.width - 115., b.height),
                        g.1.name(),
                        14.,
                        true,
                        t.text,
                        HAlign::Left,
                    );
                    let count = r.groups[&g].len().to_string();
                    let width = (p.text_width(&count, 12., true) + 18.).max(30.);
                    let c = rect(b.x + b.width - width - 15., cy - 12., width, 24.);
                    p.round(c, 12., Some(if open { t.selected } else { t.inset }), None);
                    p.text(
                        mid(c).x,
                        cy,
                        &count,
                        12.,
                        true,
                        if open { t.selected_text } else { t.muted },
                        HAlign::Center,
                    );
                }
                Item::Entry(i) => {
                    let e = &r.entries[i];
                    let left = b.x + 20.;
                    p.hline(left, b.x + b.width - 18., b.y, with_alpha(t.line, 0.68));
                    let subject = if e.subject.is_empty() {
                        "Project".to_owned()
                    } else {
                        e.subject.replace(" windows of this name)", " occurrences)")
                    };
                    short(
                        p,
                        rect(left, b.y + 9., b.width - 64., 20.),
                        &subject,
                        13.,
                        true,
                        if e.target.is_some() { t.link } else { t.text },
                        HAlign::Left,
                    );
                    if e.target.is_some() {
                        p.symbol(
                            if r.graph.is_some() {
                                Symbol::Back
                            } else {
                                Symbol::Open
                            },
                            b.x + b.width - 23.,
                            b.y + 20.,
                            15.,
                            t.link,
                        );
                    }
                    let mut y = b.y + 41.;
                    for s in &e.body {
                        p.text(left, y, s, 13., false, t.text, HAlign::Left);
                        y += 18.;
                    }
                    if let Some(o) = &e.offset {
                        p.runs(
                            left,
                            y + 1.,
                            vec![mono(&format!("Offset {o}"), 11., t.muted)],
                            HAlign::Left,
                        );
                    }
                }
            }
            if focused(item) {
                p.round(inset(b, 2.), 12., None, Some(t.focus));
            }
        }
        p.unclip();
        if l.max > 0. {
            let h = l.list.height;
            let grip = (h * h / (h + l.max)).max(25.).min(h);
            p.round(
                rect(
                    area.x + area.width - 8.,
                    l.list.y + (h - grip) * r.scroll / l.max,
                    4.,
                    grip,
                ),
                2.,
                Some(with_alpha(t.muted, 0.48)),
                None,
            );
        }
        p.unclip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_groups_preserve_the_message_kind() {
        assert_eq!(
            Group::for_message("Graph1", "layer 2: legend names plot 8"),
            Group::Legends
        );
        assert_eq!(
            Group::for_message("Table3", "5 cell formula(s) or link(s)"),
            Group::Formulas
        );
        assert_eq!(
            Group::for_message("Graph3", "embedded picture not drawn"),
            Group::Pictures
        );
        assert_eq!(
            Group::for_message("Graph3", "table \"Table8\" not drawn"),
            Group::Tables
        );
    }
}
