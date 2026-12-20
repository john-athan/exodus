//! Text for the scene's keyboard focus. AppKit exposes one group and the
//! web host a live region. Neither depends on window geometry or hover.
use crate::inspector::Control;
use crate::navigation::Focus;
use crate::sourcedock::Target;
use crate::studio::Page;
use crate::view::Viewer;

impl Viewer {
    fn describe_focus(&self, focus: Focus) -> Option<String> {
        Some(match focus {
            Focus::Tool(tool) => self.tool_tip(tool),
            Focus::Search => "Search this project".into(),
            Focus::Filter => "Filter the project sidebar".into(),
            Focus::Tree(i) => {
                self.rows.get(i)?;
                let (name, sub) = self.row_labels(i);
                format!("Project. {name}. {sub}")
            }
            Focus::Panel(id, c) => {
                let row = self.row_of(id)?;
                let label = self.panel_description(c)?;
                if let Some(t) = self.active_trace(row)
                    && let Some(p) = self.plot_at(row, t.key)
                {
                    match c {
                        Control::Width => format!(
                            "Line width, {} points. Use the arrow keys.",
                            p.style.line_width
                        ),
                        Control::Color => {
                            format!("Plot color, {}", crate::plotstyle::hex(p.style.color))
                        }
                        Control::Connect => format!(
                            "Connection, {}",
                            crate::inspector::connection(p.style.connect)
                        ),
                        Control::Trace(_) => format!("{label}. Use up or down for other plots."),
                        _ => label,
                    }
                } else {
                    label
                }
            }
            Focus::Dock(_, Target::Book) => "Open Workbook at the selected row".into(),
            Focus::Dock(_, Target::Close) => "Close Source".into(),
            Focus::Dock(_, Target::Column(i)) => {
                let col = self.dock(self.dock_area()?)?.cells.get(i)?.1?;
                format!("Open column {} in its workbook", self.column_at(col)?.name)
            }
            Focus::Dock(_, Target::Row(_)) | Focus::Rows(_) => return None,
        })
    }

    fn describe_graph(&self, row: usize) -> String {
        let title = self.row_labels(row).0;
        let mode = self.page_mode();
        let notice = self.assessment(row);
        if self.shows_origin_picture(row) {
            return format!("{title}. Stored Origin preview. {}", notice.title());
        }
        let issue = if self.graph_issue(row).is_some() {
            notice.summary(false)
        } else {
            String::new()
        };
        if mode == Page::Compare {
            let comparison = if self.studio.compare.slider {
                format!(
                    "Slider. Drawing on the left, {:.0} percent. Saved Origin preview on the right.",
                    self.studio.compare.split * 100.
                )
            } else {
                "Exodus drawing and saved Origin preview.".into()
            };
            return format!("{title}. Compare. {comparison} {}. {issue}", notice.title());
        }
        let Some(t) = self.active_trace(row) else {
            return format!("{title}. {issue}");
        };
        if mode != Page::Source {
            return format!("{title}. Figure. {}. {issue}", t.label);
        }
        let pair = match t.pair {
            Ok(p) => p,
            Err(e) => return format!("{title}. {}. {e}", t.label),
        };
        let Some(n) = self.studio.traces.sample else {
            return format!("Source. {}. No selected sample.", t.label);
        };
        let x = pair
            .x
            .and_then(|at| self.column_at(at))
            .map_or("Row", |c| c.name.as_str());
        let y = self.column_at(pair.y).map_or("Y", |c| c.name.as_str());
        let offset = self
            .plot_at(row, t.key)
            .filter(|p| p.y_offset != 0.)
            .map_or_else(String::new, |p| {
                format!(" Y display offset {:+.4}.", p.y_offset)
            });
        format!(
            "{title}. Source. {}. Row {}. {x}, X {}. {y}, Y {}.{offset}",
            t.label,
            n + 1,
            self.source_value(pair.x, n),
            self.source_value(Some(pair.y), n)
        )
    }

    pub fn describe_workspace(&self) -> String {
        if self.newgraph.strip.is_some() {
            return self.describe_strip();
        }
        if self.studio.guide {
            return self.describe_guide();
        }
        if self.import_open() {
            return self.describe_import();
        }
        if self.export_open() {
            return self.describe_export();
        }
        if self.save.sheet.is_some()
            && let Some(s) = self.sheet_geom()
        {
            let button = self.save.focus.unwrap_or(s.default).title();
            let message = s
                .lines
                .into_iter()
                .map(|(line, ..)| line)
                .take(7)
                .collect::<Vec<_>>()
                .join(" ");
            return format!("{button}, button. {message} {}", s.hint);
        }
        if let Some(menu) = &self.context_menu {
            let sub = menu.sub_open.and_then(|i| menu.items.get(i)?.as_ref());
            let item = if let Some(sub) = sub {
                menu.sub_focus
                    .and_then(|i| sub.sub.get(i)?.as_ref())
                    .or(Some(sub))
            } else {
                menu.focus.and_then(|i| menu.items.get(i)?.as_ref())
            };
            return item.map_or_else(
                || "Menu. Use up and down to select.".into(),
                |m| {
                    format!(
                        "Menu. {}{}",
                        m.title,
                        if m.checked { ", selected" } else { "" }
                    )
                },
            );
        }
        if self.search.focused {
            return self.search.results.as_ref().map_or_else(
                || "Search this project".into(),
                |r| {
                    let i = self.search.selected;
                    if let Some(hit) = r.hits.get(i) {
                        format!(
                            "Search. {} of {}. {}. {}. {}",
                            i + 1,
                            r.total,
                            self.row_labels(hit.row).0,
                            hit.what,
                            hit.snippet
                        )
                    } else {
                        "No results".into()
                    }
                },
            );
        }
        if let Some(e) = self.field() {
            return format!("Editing. {}", e.text);
        }
        if self.show_warnings {
            return self.studio.report.describe();
        }
        if let Some(focus) = self.studio.keyboard
            && let Some(label) = self.describe_focus(focus)
        {
            return label;
        }
        if let Some((row, sheet, sel)) = self.cells_sel()
            && let Some(w) = self.window(row)
        {
            let pos = sel.cursor;
            let name = self
                .worksheet(row, sheet)
                .and_then(|s| s.columns.get(pos.col))
                .map_or_else(|| exodus_import::column_name(pos.col), |c| c.name.clone());
            let text = crate::table::cell(w, sheet, pos.col, pos.row);
            return format!(
                "{}. Column {name}, row {}. {}",
                w.name(),
                pos.row + 1,
                if text.is_empty() { "Blank" } else { &text }
            );
        }
        if let Some(row) = self.focused_graph()
            && self.single()
        {
            return self.describe_graph(row);
        }
        let (name, sub) = self.heading_text();
        format!("{name}. {sub}. Press F6 to move between controls.")
    }
}
