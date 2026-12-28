//! Offscreen renders of the window in fixed states, for checking the drawing by eye:
//! `exodus --ui <file.opj> <outdir>`. Every state is reached through the same event
//! handler the window uses, so the renders also exercise clicks, drags and keys.

use crate::figure::AxisKind;
use crate::platform::{Event, Modifiers, MouseButton, Size, render_frame_png};
use crate::rows::Kind;
use crate::view::Viewer;
use exodus_scene::Point;
use std::path::Path;

const KEY_I: u16 = 34;
const KEY_BACKSLASH: u16 = 42;

fn down(v: &mut Viewer, pos: Point, mods: Modifiers, clicks: u32) {
    v.handle(Event::MouseDown {
        pos,
        button: MouseButton::Left,
        mods,
        clicks,
    });
}

fn up(v: &mut Viewer, pos: Point) {
    v.handle(Event::MouseUp {
        pos,
        button: MouseButton::Left,
        mods: Modifiers::default(),
    });
}

fn drag(v: &mut Viewer, from: Point, to: Point) {
    down(v, from, Modifiers::default(), 1);
    for i in 1..=6 {
        let t = f64::from(i) / 6.0;
        v.handle(Event::MouseDrag {
            pos: Point {
                x: from.x + (to.x - from.x) * t,
                y: from.y + (to.y - from.y) * t,
            },
            button: MouseButton::Left,
            mods: Modifiers::default(),
        });
    }
}

fn key(v: &mut Viewer, key: u16, mods: Modifiers) {
    v.handle(Event::KeyDown {
        text: String::new(),
        key,
        mods,
        repeat: false,
    });
}

fn type_text(v: &mut Viewer, s: &str) {
    for c in s.chars() {
        v.handle(Event::KeyDown {
            text: c.to_string(),
            key: 18,
            mods: Modifiers::default(),
            repeat: false,
        });
    }
}

fn cmd() -> Modifiers {
    Modifiers {
        cmd: true,
        ..Modifiers::default()
    }
}

fn mid(r: exodus_scene::Rect) -> Point {
    Point {
        x: r.x + r.width / 2.0,
        y: r.y + r.height / 2.0,
    }
}

/// The inspector box of field `f` of the selected axis.
fn field_point(v: &Viewer, f: crate::edit::Field) -> Option<Point> {
    let ins = v.detail_inspector()?;
    let id = v.selected_axis()?;
    Some(mid(v.axis_panel_rects(ins, id).field(f)))
}

/// The segmented control cell of `scale` for the selected axis.
fn scale_point(v: &Viewer, scale: exodus_model::Scale) -> Option<Point> {
    let ins = v.detail_inspector()?;
    let id = v.selected_axis()?;
    let axis = v.axis_of(id)?.clone();
    let opts = Viewer::scale_options(&axis);
    let k = opts.iter().position(|s| *s == scale)?;
    let seg = v.axis_panel_rects(ins, id).scale;
    let w = seg.width / opts.len() as f64;
    Some(Point {
        x: seg.x + w * (k as f64 + 0.5),
        y: seg.y + seg.height / 2.0,
    })
}

/// Screen position of the `end` handle of the selected axis in the focused pane, and of the
/// axis's other end.
fn handle_point(v: &mut Viewer, to_end: bool) -> Option<(Point, Point)> {
    let id = v.selected_axis()?;
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let pl = v.placement(pv.id, id.graph, pv.parts.body)?;
    let ax = v
        .graphs
        .get(&id.graph)?
        .geom
        .axes
        .iter()
        .find(|a| a.layer == id.layer && a.kind == id.kind)?;
    let (a, b) = (pl.to_screen(ax.a), pl.to_screen(ax.b));
    Some(if to_end { (b, a) } else { (a, b) })
}

/// The middle of the focused figure's X axis title on screen.
fn title_point(v: &mut Viewer) -> Option<Point> {
    let id = v.selected_axis()?;
    let r = v.title_rect(id)?;
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let pl = v.placement(pv.id, id.graph, pv.parts.body)?;
    Some(pl.to_screen(mid(r)))
}

fn click(v: &mut Viewer, pos: Point) {
    down(v, pos, Modifiers::default(), 1);
    up(v, pos);
}

/// Screen position of the middle of the focused figure's axis `kind`.
fn axis_point(v: &mut Viewer, kind: AxisKind) -> Option<Point> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(pv.id, t, pv.parts.body)?;
    let ax = v
        .graphs
        .get(&t)?
        .geom
        .axes
        .iter()
        .find(|a| a.kind == kind)?;
    Some(pl.to_screen(Point {
        x: (ax.a.x + ax.b.x) / 2.0,
        y: (ax.a.y + ax.b.y) / 2.0,
    }))
}

/// A band around the middle third of the focused figure's points.
fn band(v: &mut Viewer) -> Option<(Point, Point)> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(pv.id, t, pv.parts.body)?;
    let pts = &v.graphs.get(&t)?.geom.points;
    if pts.is_empty() {
        return None;
    }
    let first_plot: Vec<_> = pts
        .iter()
        .filter(|p| p.plot == pts[0].plot && p.layer == pts[0].layer)
        .collect();
    let n = first_plot.len();
    let (a, b) = (
        first_plot[n * 2 / 5].at,
        first_plot[(n * 3 / 5).min(n - 1)].at,
    );
    let pad = 4.0;
    let (sa, sb) = (pl.to_screen(a), pl.to_screen(b));
    Some((
        Point {
            x: sa.x.min(sb.x) - pad,
            y: sa.y.min(sb.y) - pad,
        },
        Point {
            x: sa.x.max(sb.x) + pad,
            y: sa.y.max(sb.y) + pad,
        },
    ))
}

fn tree_point(v: &mut Viewer, row: usize) -> Option<Point> {
    v.expand_parents(row);
    v.reveal_project_row(row);
    let r = v.navigator(v.chrome().tree).get(row)?;
    Some(Point {
        x: r.x + 40.0,
        y: r.y + r.height / 2.0,
    })
}

fn save(v: &mut Viewer, dir: &Path, name: &str) -> Result<(), String> {
    let scene = v.paint();
    let png = render_frame_png(&scene, 2.0).map_err(|e| format!("{name}: {e}"))?;
    let path = dir.join(format!("{name}.png"));
    std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!("wrote {}", path.display());
    Ok(())
}

fn fresh(file: &str, dark: bool) -> Result<Viewer, String> {
    let mut v = Viewer::load(file)?;
    v.preview = true;
    // Offscreen renders show targets: nothing animates unless a moment is asked for.
    v.motion.off = true;
    v.system_dark = dark;
    v.mode = crate::theme::Mode::System;
    v.handle(Event::Resize(Size {
        width: 1440.0,
        height: 900.0,
    }));
    Ok(v)
}

fn run_all(file: &str, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "welcome") {
        use crate::platform::{App, Appearance};
        let mut home = crate::welcome::Home::new();
        for (name, width, height, dark) in [
            ("open", 1440., 900., false),
            ("night", 1440., 900., true),
            ("portrait", 390., 844., false),
            ("small", 800., 500., false),
            ("short", 640., 320., false),
            ("compact", 320., 568., true),
        ] {
            home.event(Event::AppearanceChanged(if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            }));
            let png = render_frame_png(&home.frame(Size { width, height }), 2.0)
                .map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{name}.png")), png).map_err(|e| e.to_string())?;
            let toggle = Event::KeyDown {
                key: 44,
                text: "?".into(),
                mods: Modifiers::default(),
                repeat: false,
            };
            home.event(toggle.clone());
            let png = render_frame_png(&home.frame(Size { width, height }), 2.)
                .map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{name}-guide.png")), png)
                .map_err(|e| e.to_string())?;
            home.event(toggle);
        }
        return Ok(());
    }
    // EXODUS_UI_ONLY=fit renders only the fit states.
    let only_fit = std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "fit");
    // EXODUS_UI_ONLY=folders renders only the folder states.
    let only_folders = std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "folders");
    // EXODUS_UI_ONLY=mac renders only the Mac states: menus, zoom rectangle, input methods.
    let only_mac = std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "mac");
    // EXODUS_UI_ONLY=sheet renders only the worksheet states (and measures a long sheet).
    let only_sheet = std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "sheet");
    // EXODUS_UI_ONLY=formula renders only the formula states: Set Column Values and the
    // custom fit model.
    let only_formula = std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "formula");
    // EXODUS_UI_ONLY=arrange renders only the first arrangement of synthetic folders of 2, 4,
    // 7 and 15 overlapping windows.
    let only_arrange = std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "arrange");
    // EXODUS_UI_ONLY=newgraph renders only plotting from the sheet: columns, the plot strip,
    // the new graph beside the sheet, the tree marker, undo, the companion file read back.
    if std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "newgraph") {
        for dark in [false, true] {
            newgraph_states(file, dir, dark, if dark { "dark" } else { "light" })?;
        }
        return Ok(());
    }
    // EXODUS_UI_ONLY=save renders saving: the edited title, the close question, a refused
    // save; on a copy of the file next to `dir` (the file itself is never written).
    if std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "save") {
        for dark in [false, true] {
            crate::saveview::preview_states(file, dir, dark)?;
        }
        return Ok(());
    }
    // EXODUS_UI_ONLY=glide measures what one frame of an axis glide costs for every graph.
    if std::env::var("EXODUS_UI_ONLY").is_ok_and(|v| v == "glide") {
        return glide_costs(file);
    }
    // EXODUS_UI_AT_MS=40,80,160 renders only moments of transitions: that many milliseconds
    // after a split, a zoom, a folder switch and an undo.
    if let Ok(list) = std::env::var("EXODUS_UI_AT_MS") {
        let at: Vec<f64> = list
            .split(',')
            .filter_map(|s| s.trim().parse::<f64>().ok())
            .collect();
        for dark in [false, true] {
            let tone = if dark { "dark" } else { "light" };
            motion_states(file, dir, dark, tone, &at)?;
        }
        return Ok(());
    }
    for dark in [false, true] {
        let tone = if dark { "dark" } else { "light" };
        if only_arrange {
            arrange_states(file, dir, dark, tone)?;
            continue;
        }
        if only_formula {
            formula_states(file, dir, dark, tone)?;
            custom_fit_states(file, dir, dark, tone)?;
            continue;
        }
        // 11. The worksheet as an editor: cells, ranges, columns, paste, structure, statistics.
        if only_sheet || !(only_fit || only_folders || only_mac) {
            sheet_states(file, dir, dark, tone)?;
        }
        if only_sheet {
            continue;
        }
        // 10. The menu bar as text, the zoom rectangle, compositions of input methods.
        mac_states(file, dir, dark, tone)?;
        if only_mac {
            continue;
        }
        if only_folders {
            folder_states(file, dir, dark, tone)?;
            continue;
        }
        // 8. Fitting from the graph: card, curve, residuals, report, refits, undo.
        fit_states(file, dir, dark, tone)?;
        if only_fit {
            continue;
        }

        // 1. The single view as it opens, with the bottom axis clicked.
        let mut v = fresh(file, dark)?;
        save(&mut v, dir, &format!("1-open-{tone}"))?;
        v.focus_page();
        if let Some(p) = axis_point(&mut v, AxisKind::X) {
            click(&mut v, p);
        }
        save(&mut v, dir, &format!("2-axis-{tone}"))?;

        // 2. Points taken with a rubber band; the linked rows light up.
        let mut v = fresh(file, dark)?;
        v.focus_page();
        if let Some((a, b)) = band(&mut v) {
            drag(&mut v, a, b);
            save(&mut v, dir, &format!("3-band-{tone}"))?;
            up(&mut v, b);
        }
        save(&mut v, dir, &format!("4-points-{tone}"))?;

        // 3. The tiled workspace: Cmd-\ splits, tree items dragged to pane edges.
        let mut v = fresh(file, dark)?;
        v.focus_page();
        key(
            &mut v,
            KEY_I,
            Modifiers {
                cmd: true,
                alt: true,
                ..Modifiers::default()
            },
        );
        let graphs: Vec<usize> = (0..v.rows.len())
            .filter(|&i| v.rows[i].kind == Kind::Graph)
            .collect();
        let books: Vec<usize> = (0..v.rows.len())
            .filter(|&i| v.rows[i].kind == Kind::Workbook)
            .collect();
        if let Some((a, b)) = band(&mut v) {
            drag(&mut v, a, b);
            up(&mut v, b);
        }
        key(
            &mut v,
            KEY_BACKSLASH,
            Modifiers {
                cmd: true,
                ..Modifiers::default()
            },
        );
        // Show another graph in the new right pane.
        if let Some(&g2) = graphs.get(1)
            && let Some(p) = tree_point(&mut v, g2)
        {
            click(&mut v, p);
        }
        // A workbook dragged to the bottom edge of the left pane.
        let center = v.chrome().center;
        let left_bottom = Point {
            x: center.x + center.width * 0.25,
            y: center.y + center.height - 30.0,
        };
        let right_bottom = Point {
            x: center.x + center.width * 0.75,
            y: center.y + center.height - 30.0,
        };
        let book = v
            .graphs
            .values()
            .find_map(|g| g.linked.map(|l| l.0))
            .or(books.first().copied());
        if let Some(b) = book
            && let Some(p) = tree_point(&mut v, b)
        {
            drag(&mut v, p, left_bottom);
            up(&mut v, left_bottom);
        }
        if let Some(&g3) = graphs.get(2).or(graphs.first())
            && let Some(p) = tree_point(&mut v, g3)
        {
            drag(&mut v, p, right_bottom);
            up(&mut v, right_bottom);
        }
        save(&mut v, dir, &format!("5-split-{tone}"))?;
        // Mid-drag: a tab of the top left pane held over the right half of the bottom right.
        let views = v.pane_views();
        let tl = views.first().and_then(|p| p.tabs.first().map(|t| t.1));
        let br = views.last().map(|p| p.rect);
        if let (Some(tab), Some(target)) = (tl, br) {
            let from = Point {
                x: tab.x + 20.0,
                y: tab.y + tab.height / 2.0,
            };
            let to = Point {
                x: target.x + target.width * 0.88,
                y: target.y + target.height * 0.55,
            };
            drag(&mut v, from, to);
            save(&mut v, dir, &format!("6-drop-{tone}"))?;
            up(&mut v, to);
            save(&mut v, dir, &format!("7-dropped-{tone}"))?;
        }
        // Double-click a tab: that view alone.
        let views = v.pane_views();
        if let Some(t) = views.first().and_then(|p| p.tabs.first().map(|t| t.1)) {
            let at = Point {
                x: t.x + 20.0,
                y: t.y + t.height / 2.0,
            };
            down(&mut v, at, Modifiers::default(), 2);
            up(&mut v, at);
            save(&mut v, dir, &format!("8-maximized-{tone}"))?;
        }

        // 5. Editing in the inspector, refusals, undo, handles, titles on the page.
        edit_states(file, dir, dark, tone)?;
        // 6. Two graphs side by side with their X axes linked, then one zoomed and panned.
        linked_states(file, dir, dark, tone, &graphs)?;
        // 7. A saved layout read back, and a broken one ignored.
        layout_states(file, dir, dark, tone)?;

        // 9. Folders as workspaces: switch, switch back, a window of another folder.
        folder_states(file, dir, dark, tone)?;

        // 4. A workbook on its own, inspector on.
        if let Some(&b) = books.first() {
            let mut v = fresh(file, dark)?;
            if let Some(p) = tree_point(&mut v, b) {
                click(&mut v, p);
            }
            save(&mut v, dir, &format!("9-book-{tone}"))?;
        }
    }
    Ok(())
}

fn edit_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::edit::Field;
    let mut v = fresh(file, dark)?;
    let Some(p) = axis_point(&mut v, AxisKind::X) else {
        return Ok(());
    };
    click(&mut v, p);
    // Typing a new To: the field open with the caret, then applied.
    if let Some(f) = field_point(&v, Field::To) {
        click(&mut v, f);
        type_text(&mut v, "450");
        save(&mut v, dir, &format!("10-typing-{tone}"))?;
        key(&mut v, crate::textedit::KEY_RETURN, Modifiers::default());
        save(&mut v, dir, &format!("11-applied-{tone}"))?;
    }
    // From equal to To: refused under the row, the field stays open.
    if let Some(f) = field_point(&v, Field::From) {
        click(&mut v, f);
        type_text(&mut v, "450");
        key(&mut v, crate::textedit::KEY_RETURN, Modifiers::default());
        save(&mut v, dir, &format!("12-refused-equal-{tone}"))?;
        key(&mut v, crate::textedit::KEY_ESC, Modifiers::default());
    }
    // A log scale over a range that reaches 0 or below: refused, nothing clamped.
    if let Some(s) = scale_point(&v, exodus_model::Scale::Log10) {
        click(&mut v, s);
        save(&mut v, dir, &format!("13-refused-log-{tone}"))?;
    }
    // Cmd-Z: back to the range the file had.
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("14-undone-{tone}"))?;
    // Dragging the To handle inwards: the range grows live.
    if let Some((h, other)) = handle_point(&mut v, true) {
        let to = Point {
            x: other.x + (h.x - other.x) * 0.6,
            y: other.y + (h.y - other.y) * 0.6,
        };
        drag(&mut v, h, to);
        save(&mut v, dir, &format!("15-handle-drag-{tone}"))?;
        up(&mut v, to);
    }
    // A double-clicked title is typed into where it is drawn.
    if let Some(t) = title_point(&mut v) {
        down(&mut v, t, Modifiers::default(), 1);
        up(&mut v, t);
        down(&mut v, t, Modifiers::default(), 2);
        up(&mut v, t);
        type_text(&mut v, "Wavenumber (cm\\+(-1))");
        save(&mut v, dir, &format!("16-title-edit-{tone}"))?;
        key(&mut v, crate::textedit::KEY_RETURN, Modifiers::default());
        save(&mut v, dir, &format!("17-title-applied-{tone}"))?;
    }
    Ok(())
}

fn linked_states(
    file: &str,
    dir: &Path,
    dark: bool,
    tone: &str,
    graphs: &[usize],
) -> Result<(), String> {
    let (Some(&g1), Some(&g2)) = (graphs.first(), graphs.get(1)) else {
        return Ok(());
    };
    let mut v = fresh(file, dark)?;
    v.ws.open(g1);
    v.focus_page();
    key(&mut v, KEY_BACKSLASH, cmd());
    if let Some(p) = tree_point(&mut v, g2) {
        click(&mut v, p);
    }
    // Link both through their badges.
    for pv in v.pane_views() {
        if let Some(b) = pv.badge {
            click(&mut v, mid(b));
        }
    }
    // Change the right graph's X range with its handle: the left one follows.
    if let Some(p) = axis_point(&mut v, AxisKind::X) {
        click(&mut v, p);
    }
    if let Some((h, other)) = handle_point(&mut v, true) {
        let to = Point {
            x: other.x + (h.x - other.x) * 1.6,
            y: h.y,
        };
        drag(&mut v, h, to);
        up(&mut v, to);
    }
    save(&mut v, dir, &format!("18-linked-{tone}"))?;
    // Undo takes both back in one step.
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("19-linked-undone-{tone}"))?;
    // Zoom around a point of the left figure with Cmd-scroll and a pinch, then pan.
    let views = v.pane_views();
    if let Some(left) = views.first() {
        let at = Point {
            x: left.parts.body.x + left.parts.body.width * 0.4,
            y: left.parts.body.y + left.parts.body.height * 0.45,
        };
        click(&mut v, at);
        v.handle(Event::Scroll {
            pos: at,
            dx: 0.0,
            dy: 60.0,
            precise: true,
            mods: cmd(),
            phase: crate::platform::ScrollPhase::None,
        });
        v.handle(Event::Magnify {
            pos: at,
            delta: 0.25,
            mods: Modifiers::default(),
        });
        v.handle(Event::Scroll {
            pos: at,
            dx: -40.0,
            dy: -30.0,
            precise: true,
            mods: Modifiers::default(),
            phase: crate::platform::ScrollPhase::None,
        });
        save(&mut v, dir, &format!("20-zoomed-{tone}"))?;
        // What the pointer shows over the divider and a tab, for the log.
        let center = v.chrome().center;
        let div = Point {
            x: left.rect.x + left.rect.width,
            y: center.y + center.height / 2.0,
        };
        let c1 = v.cursor_at(div);
        let c2 = left.tabs.first().map(|t| v.cursor_at(mid(t.1)));
        eprintln!("cursor over divider: {c1:?}, over a tab: {c2:?}");
        key(&mut v, 29, Modifiers::default());
        save(&mut v, dir, &format!("21-fit-again-{tone}"))?;
    }
    Ok(())
}

fn layout_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    let path = dir.join(format!("layout-{tone}.exodus-layout"));
    let _ = std::fs::remove_file(&path);
    let mut v = fresh(file, dark)?;
    v.layout_path = Some(path.clone());
    key(&mut v, KEY_BACKSLASH, cmd());
    key(
        &mut v,
        KEY_BACKSLASH,
        Modifiers {
            cmd: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    let divs = v.ws.layout(v.chrome().center).1;
    if let Some(d) = divs.into_iter().find(|d| d.dir == crate::split::Dir::Row) {
        let at = Point {
            x: d.line.x,
            y: d.line.y + d.line.height * 0.3,
        };
        let to = Point {
            x: d.line.x - 180.0,
            ..at
        };
        drag(&mut v, at, to);
        up(&mut v, to);
    }
    // A fresh window on the same file reads it back.
    let mut back = fresh(file, dark)?;
    back.read_layout(&path);
    save(&mut back, dir, &format!("22-layout-restored-{tone}"))?;
    // A file of an unknown version is ignored and named in the status bar.
    let bad = dir.join(format!("bad-{tone}.exodus-layout"));
    std::fs::write(&bad, "exodus-layout 9\npane 0\n").map_err(|e| e.to_string())?;
    let mut ignored = fresh(file, dark)?;
    ignored.read_layout(&bad);
    save(&mut ignored, dir, &format!("23-layout-ignored-{tone}"))?;
    Ok(())
}

/// A point on the tree row of folder `f` away from its disclosure triangle (the heading for
/// the root).
fn folder_point(v: &mut Viewer, f: &[usize]) -> Option<Point> {
    let tree = v.chrome().tree;
    if f.is_empty() {
        return v
            .sidebar_tools(&v.chrome())
            .into_iter()
            .find(|(t, _)| *t == crate::studio::Tool::Root)
            .map(|(_, b)| mid(b));
    }
    let row = v.folder_row(f)?;
    v.expand_parents(row);
    v.reveal_project_row(row);
    let r = v.navigator(tree).get(row)?;
    Some(Point {
        x: r.x + r.width - 30.0,
        y: r.y + r.height / 2.0,
    })
}

fn folder_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    let mut v = fresh(file, dark)?;
    let start = v.folder.clone();
    let windows_of = |v: &Viewer, f: &[usize]| -> Vec<usize> {
        (0..v.rows.len())
            .filter(|&r| v.rows[r].is_window && v.folder_of(r).as_deref() == Some(f))
            .collect()
    };
    let others: Vec<Vec<usize>> = (0..v.rows.len())
        .filter(|&r| v.rows[r].kind == Kind::Folder)
        .filter_map(|r| v.folder_of(r))
        .filter(|f| *f != start && !windows_of(&v, f).is_empty())
        .collect();
    let Some(other) = others
        .iter()
        .find(|f| {
            windows_of(&v, f)
                .iter()
                .any(|&r| v.rows[r].kind == Kind::Graph)
        })
        .or(others.first())
        .cloned()
    else {
        eprintln!("{file} has no second folder with windows: no folder states");
        return Ok(());
    };
    // The opening folder as Origin left it (`folders::arrange`).
    save(&mut v, dir, &format!("49-folder-placed-{tone}"))?;
    // The opening folder rearranged: split, a second window beside, the left figure zoomed.
    v.focus_page();
    key(&mut v, KEY_BACKSLASH, cmd());
    let shown = v.ws.focused().current();
    if let Some(&w) = windows_of(&v, &start).iter().find(|&&r| Some(r) != shown)
        && let Some(p) = tree_point(&mut v, w)
    {
        click(&mut v, p);
    }
    let views = v.pane_views();
    if let Some(left) = views.first() {
        let at = mid(left.parts.body);
        click(&mut v, at);
        v.handle(Event::Scroll {
            pos: at,
            dx: 0.0,
            dy: 50.0,
            precise: true,
            mods: cmd(),
            phase: crate::platform::ScrollPhase::None,
        });
    }
    save(&mut v, dir, &format!("50-folder-arranged-{tone}"))?;
    let before = (v.ws.clone(), v.zooms.clone());
    // Another folder: its own arrangement, the first one's windows gone from view.
    if let Some(p) = folder_point(&mut v, &other) {
        click(&mut v, p);
    }
    eprintln!("switched to folder {:?}: {}", other, v.folder == other);
    save(&mut v, dir, &format!("51-folder-switched-{tone}"))?;
    // Back: exactly as left.
    if let Some(p) = folder_point(&mut v, &start) {
        click(&mut v, p);
    }
    eprintln!(
        "back in folder {:?}, restored exactly: {}",
        start,
        v.folder == start && (v.ws.clone(), v.zooms.clone()) == before
    );
    save(&mut v, dir, &format!("52-folder-back-{tone}"))?;
    // A window of the other folder, Cmd-clicked: a tab here, the folder stays.
    if let Some(&w) = windows_of(&v, &other).first()
        && let Some(p) = tree_point(&mut v, w)
    {
        down(&mut v, p, cmd(), 1);
        up(&mut v, p);
    }
    eprintln!(
        "foreign window as a tab, folder kept: {}",
        v.folder == start
    );
    save(&mut v, dir, &format!("53-folder-foreign-tab-{tone}"))?;
    // The triangle still only folds.
    if let Some(row) = v.folder_row(&other)
        && let Some(r) = v.navigator(v.chrome().tree).get(row)
    {
        let g = crate::layout::tree_glyph(r, v.rows[row].depth.saturating_sub(1));
        click(&mut v, mid(g));
        eprintln!(
            "triangle folded: {}, folder kept: {}",
            v.collapsed.contains(&row),
            v.folder == start
        );
        click(&mut v, mid(g));
    }
    // Saved and read back by a new window: both folders as they were left.
    let path = dir.join(format!("folders-{tone}.exodus-layout"));
    v.layout_path = Some(path.clone());
    v.saved_layout.clear();
    v.persist_layout();
    let mut back = fresh(file, dark)?;
    back.read_layout(&path);
    // Pane IDs are local to each session. The layout assigns them afresh
    // in tree order. Check every split, window ID, active tab and focus.
    let same = back.folder == start && back.layout_text() == v.layout_text();
    eprintln!("reopened from the layout file: same workspace {same}");
    if !same {
        return Err("reopened folder layout differs from the saved arrangement".into());
    }
    save(&mut back, dir, &format!("54-folder-reopened-{tone}"))?;
    Ok(())
}

/// Where Origin users leave windows: a cascade of `n` windows of 1376 x 562 pixels, each 32
/// down and right of the one before, starting at (`x`, `y`).
fn cascade_rects(n: usize, x: f64, y: f64) -> Vec<(f64, f64, f64, f64)> {
    (0..n)
        .map(|k| (x + 32.0 * k as f64, y + 32.0 * k as f64, 1376.0, 562.0))
        .collect()
}

/// `n` windows of 600 to 1500 pixels scattered over a canvas of 2400 x 1600, overlapping as
/// they fall; the same every run.
fn scattered_rects(n: usize, seed: u64) -> Vec<(f64, f64, f64, f64)> {
    let mut x = seed;
    let mut next = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as f64 / (1u64 << 31) as f64
    };
    (0..n)
        .map(|_| {
            let w = 600.0 + 900.0 * next();
            let h = 600.0 + 900.0 * next() * 0.6;
            (next() * (2400.0 - w), next() * (1600.0 - h), w, h)
        })
        .collect()
}

/// Folders of 2, 4, 7 and 15 graphs (copies of the file's graphs) placed as Origin users leave
/// them, each shown as `folders::arrange` first arranges it; the 15 also scrolled.
fn arrange_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use exodus_model::{Folder, Window};
    let base = Viewer::load(file)?;
    fn graphs_in(f: &Folder, out: &mut Vec<exodus_model::Graph>) {
        for w in &f.windows {
            if let Window::Graph(g) = w {
                out.push(g.clone());
            }
        }
        for sub in &f.folders {
            graphs_in(sub, out);
        }
    }
    let mut graphs = Vec::new();
    graphs_in(&base.project.root, &mut graphs);
    if graphs.is_empty() {
        return Err(format!("{file} has no graph to copy"));
    }
    let both = |a: Vec<(f64, f64, f64, f64)>, b: Vec<(f64, f64, f64, f64)>| {
        let mut a = a;
        a.extend(b);
        a
    };
    let sets = [
        ("Two", scattered_rects(2, 7)),
        ("Four", cascade_rects(4, 0.0, 0.0)),
        (
            "Seven",
            both(cascade_rects(4, 0.0, 0.0), scattered_rects(3, 11)),
        ),
        (
            "Fifteen",
            both(cascade_rects(8, 0.0, 0.0), scattered_rects(7, 3)),
        ),
    ];
    let mut project = base.project.clone();
    let mut placements = base.placements.clone();
    let first_new = project.root.folders.len();
    let mut next_id = project.next_window_id().0;
    let mut k = 0usize;
    for (name, rects) in &sets {
        let mut folder = Folder {
            name: (*name).into(),
            ..Folder::default()
        };
        for (i, &rect) in rects.iter().enumerate() {
            let mut g = graphs[k % graphs.len()].clone();
            k += 1;
            g.name = format!("{name}{}", i + 1);
            g.id = exodus_model::WindowId(next_id);
            next_id += 1;
            placements.insert(
                g.id,
                crate::folders::Placement {
                    rect,
                    state: crate::folders::Shown::Normal,
                    // The last placed is in front.
                    z: (rects.len() - 1 - i) as u32,
                },
            );
            folder.windows.push(Window::Graph(g));
        }
        project.root.folders.push(folder);
    }
    let mut v = Viewer::from_project(project, "arrange.opju");
    v.placements = placements;
    v.preview = true;
    v.system_dark = dark;
    v.mode = crate::theme::Mode::System;
    v.handle(Event::Resize(Size {
        width: 1440.0,
        height: 900.0,
    }));
    for (j, (name, rects)) in sets.iter().enumerate() {
        v.switch_folder(vec![first_new + j]);
        let center = v.chrome().center;
        eprintln!(
            "{name}: {} windows, {} panes, rows {:?}, scrolls {:.0}, at {:.0}",
            rects.len(),
            v.ws.panes.len(),
            crate::folders::grid_rows(rects.len(), center.width, center.height),
            v.ws.max_scroll(center),
            v.ws.scroll
        );
        save(&mut v, dir, &format!("a{}-{tone}", rects.len()))?;
    }
    // The fifteen opens scrolled to its front window; scrolled down with Option over a figure,
    // then to the top over a tab bar.
    let center = v.chrome().center;
    let over = Point {
        x: center.x + center.width / 2.0,
        y: center.y + center.height / 2.0,
    };
    v.handle(Event::Scroll {
        pos: over,
        dx: 0.0,
        dy: -600.0,
        precise: true,
        mods: alt(),
        phase: crate::platform::ScrollPhase::None,
    });
    eprintln!("Option-scrolled to {:.0}", v.ws.scroll);
    save(&mut v, dir, &format!("a15-scrolled-{tone}"))?;
    let bar = v
        .pane_views()
        .iter()
        .find_map(|p| p.parts.bar.filter(|b| b.y >= center.y))
        .map(|b| Point {
            x: b.x + b.width - 20.0,
            y: b.y + b.height / 2.0,
        });
    if let Some(at) = bar {
        v.handle(Event::Scroll {
            pos: at,
            dx: 0.0,
            dy: 5000.0,
            precise: true,
            mods: Modifiers::default(),
            phase: crate::platform::ScrollPhase::None,
        });
    }
    eprintln!("scrolled over a tab bar to {:.0}", v.ws.scroll);
    save(&mut v, dir, &format!("a15-top-{tone}"))?;
    // Other window sizes: a folder still in its first arrangement takes the new shape.
    for (w, h) in [(2560.0, 1440.0), (1100.0, 800.0)] {
        v.handle(Event::Resize(Size {
            width: w,
            height: h,
        }));
        for (j, (_, rects)) in sets.iter().enumerate() {
            if ![7, 15].contains(&rects.len()) {
                continue;
            }
            v.switch_folder(vec![first_new + j]);
            let c = v.chrome().center;
            eprintln!(
                "{w}x{h}: {} windows, rows {:?}, focus {:?}",
                rects.len(),
                crate::folders::grid_rows(rects.len(), c.width, c.height),
                v.ws.focused().current().map(|t| v.rows[t].text.clone())
            );
            save(&mut v, dir, &format!("a{}-{w}x{h}-{tone}", rects.len()))?;
        }
    }
    Ok(())
}

/// Screen centre of the legend entry of plot `plot` of layer 0 in the focused figure.
fn legend_point(v: &mut Viewer, plot: usize) -> Option<Point> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(pv.id, t, pv.parts.body)?;
    let (_, _, r) = v
        .graphs
        .get(&t)?
        .geom
        .legend
        .iter()
        .find(|(l, k, _)| *l == 0 && *k == plot)
        .copied()?;
    Some(pl.to_screen(mid(r)))
}

/// Screen position of the middle visible point of the focused figure's first plot.
fn point_of_first_plot(v: &mut Viewer) -> Option<Point> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(pv.id, t, pv.parts.body)?;
    let pts: Vec<_> = v
        .graphs
        .get(&t)?
        .geom
        .points
        .iter()
        .filter(|p| p.layer == 0 && p.plot == 0)
        .copied()
        .collect();
    pts.get(pts.len() / 2).map(|q| pl.to_screen(q.at))
}

fn card(v: &Viewer) -> Option<crate::layout::FitCard> {
    let ins = v.detail_inspector()?;
    v.fit_card_rects(ins).map(|(_, c)| c)
}

fn chip_point(v: &Viewer, m: crate::fitmodel::ModelKind) -> Option<Point> {
    let k = crate::fitmodel::CATALOGUE
        .iter()
        .position(|c| c.same_chip(&m))?;
    card(v).map(|c| mid(c.chips[k]))
}

fn button_point(v: &Viewer, k: usize) -> Option<Point> {
    card(v).and_then(|c| c.buttons.get(k).map(|b| mid(*b)))
}

fn hover(v: &mut Viewer, pos: Point) {
    v.paint();
    v.handle(Event::MouseMove {
        pos,
        mods: Modifiers::default(),
    });
}

/// A band over the points of the focused figure's first plot between fractions `a` and `b`
/// of its row range.
fn band_between(v: &mut Viewer, a: f64, b: f64) -> Option<(Point, Point)> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(pv.id, t, pv.parts.body)?;
    let pts: Vec<_> = v
        .graphs
        .get(&t)?
        .geom
        .points
        .iter()
        .filter(|p| p.layer == 0 && p.plot == 0)
        .copied()
        .collect();
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len();
    let sel = &pts[((n as f64 * a) as usize).min(n - 1)..((n as f64 * b) as usize).min(n)];
    let xs = sel.iter().map(|q| pl.to_screen(q.at));
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for q in xs {
        x0 = x0.min(q.x);
        y0 = y0.min(q.y);
        x1 = x1.max(q.x);
        y1 = y1.max(q.y);
    }
    Some((
        Point {
            x: x0 - 4.0,
            y: y0 - 4.0,
        },
        Point {
            x: x1 + 4.0,
            y: y1 + 4.0,
        },
    ))
}

fn fit_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::fitmodel::ModelKind;
    let mut v = fresh(file, dark)?;
    // The first plot taken by its legend entry (else by a double click on a point).
    match legend_point(&mut v, 0) {
        Some(p) => click(&mut v, p),
        None => {
            if let Some(q) = point_of_first_plot(&mut v) {
                down(&mut v, q, Modifiers::default(), 2);
                up(&mut v, q);
            }
        }
    }
    save(&mut v, dir, &format!("30-plot-selected-{tone}"))?;
    if card(&v).is_none() {
        eprintln!("no plot to fit in {file}");
        return Ok(());
    }
    // Gaussian is the draft's model: the Fit button fits it.
    if let Some(b) = button_point(&v, 0) {
        click(&mut v, b);
    }
    save(&mut v, dir, &format!("31-fitted-{tone}"))?;
    // Hovering a parameter shows all its digits.
    if let Some(c) = card(&v)
        && let Some(row) = c.params.first()
    {
        hover(&mut v, mid(row.value));
        save(&mut v, dir, &format!("32-more-digits-{tone}"))?;
    }
    // Residuals beside it, X linked; the report under them.
    if let Some(b) = button_point(&v, 0) {
        click(&mut v, b);
    }
    save(&mut v, dir, &format!("33-residuals-{tone}"))?;
    if let Some(b) = button_point(&v, 1) {
        click(&mut v, b);
    }
    save(&mut v, dir, &format!("34-report-{tone}"))?;
    // Another model: one click refits.
    if let Some(c) = chip_point(&v, ModelKind::Lorentz) {
        click(&mut v, c);
    }
    save(&mut v, dir, &format!("35-lorentz-{tone}"))?;
    // Lock the baseline at its value.
    if let Some(c) = card(&v)
        && let Some(row) = c.params.last()
    {
        click(&mut v, mid(row.lock));
    }
    save(&mut v, dir, &format!("36-locked-{tone}"))?;
    // A start value typed over: the width far too small, so the fit cannot get anywhere.
    if let Some(c) = card(&v)
        && let Some(row) = c.params.get(1)
    {
        click(&mut v, mid(row.value));
        type_text(&mut v, "1e-7");
        save(&mut v, dir, &format!("37-typing-start-{tone}"))?;
        key(&mut v, crate::textedit::KEY_RETURN, Modifiers::default());
    }
    save(&mut v, dir, &format!("38-narrow-start-{tone}"))?;
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("39-undone-{tone}"))?;
    // A range of points: the card offers to fit only those, then follows the selection.
    let views = v.pane_views();
    if let Some(left) = views.first() {
        v.ws.focus = left.id;
    }
    if let Some((a, b)) = band_between(&mut v, 0.2, 0.75) {
        drag(&mut v, a, b);
        up(&mut v, b);
    }
    save(&mut v, dir, &format!("40-range-offered-{tone}"))?;
    if let Some(c) = card(&v) {
        click(&mut v, mid(c.range));
    }
    save(&mut v, dir, &format!("41-range-fitted-{tone}"))?;
    if let Some((a, b)) = band_between(&mut v, 0.1, 0.6) {
        drag(&mut v, a, b);
        up(&mut v, b);
    }
    save(&mut v, dir, &format!("42-range-followed-{tone}"))?;
    // The report pane scrolled to its matrices.
    let views = v.pane_views();
    if let Some(rp) = views
        .iter()
        .find(|p| p.tab.is_some_and(|t| v.report_of(t).is_some()))
    {
        let at = mid(rp.parts.body);
        v.handle(Event::Scroll {
            pos: at,
            dx: 0.0,
            dy: -400.0,
            precise: true,
            mods: Modifiers::default(),
            phase: crate::platform::ScrollPhase::None,
        });
        save(&mut v, dir, &format!("43-report-scrolled-{tone}"))?;
    }
    Ok(())
}

pub fn run(file: &str, dir: &str) -> i32 {
    match run_all(file, Path::new(dir)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("exodus: {e}");
            1
        }
    }
}

fn alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Modifiers::default()
    }
}

/// The page point `(fx, fy)` of the way across layer 0's frame of the focused graph, on screen.
fn frame_point(v: &mut Viewer, fx: f64, fy: f64) -> Option<Point> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(pv.id, t, pv.parts.body)?;
    let Some(exodus_model::Window::Graph(g)) = v.window(t) else {
        return None;
    };
    let f = g.layers.first()?.frame;
    Some(pl.to_screen(Point {
        x: f.x + f.width * fx,
        y: f.y + f.height * fy,
    }))
}

/// The menu bar with each item's state, under a heading.
fn outline(v: &mut Viewer, heading: &str) -> String {
    format!(
        "== {heading}\n{}\n",
        crate::platform::menu_outline("Exodus", Some(v))
    )
}

/// The Mac states: the menu bar printed in several states (it cannot be drawn offscreen),
/// zooming with an Option-drag rectangle and back with a double click, Select All and Copy on
/// a worksheet, and text from input methods (a dead key, a Japanese composition) in a field.
fn mac_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::platform::{Action, App};
    let mut menus = String::new();
    let mut v = fresh(file, dark)?;
    menus.push_str(&outline(&mut v, "as the project opens"));

    // Zoom: link the graph shown with another one, so the X range carries over.
    let shown = v.ws.focused().current();
    let other = (0..v.rows.len()).find(|&i| v.rows[i].kind == Kind::Graph && Some(i) != shown);
    if let (Some(a), Some(b)) = (shown, other) {
        v.toggle_link(a);
        v.toggle_link(b);
    }
    if let (Some(from), Some(to)) = (frame_point(&mut v, 0.3, 0.2), frame_point(&mut v, 0.6, 0.7)) {
        down(&mut v, from, alt(), 1);
        for i in 1..=6 {
            let t = f64::from(i) / 6.0;
            v.handle(Event::MouseDrag {
                pos: Point {
                    x: from.x + (to.x - from.x) * t,
                    y: from.y + (to.y - from.y) * t,
                },
                button: MouseButton::Left,
                mods: alt(),
            });
        }
        save(&mut v, dir, &format!("m1-zoom-band-{tone}"))?;
        up(&mut v, to);
        save(&mut v, dir, &format!("m2-zoomed-{tone}"))?;
        menus.push_str(&outline(&mut v, "after an Option-drag zoom"));
    }
    // A double click on the empty plot area: the file's ranges again, undoable.
    if let Some(p) = frame_point(&mut v, 0.04, 0.04) {
        down(&mut v, p, Modifiers::default(), 1);
        up(&mut v, p);
        down(&mut v, p, Modifiers::default(), 2);
        up(&mut v, p);
        save(&mut v, dir, &format!("m3-reset-{tone}"))?;
        menus.push_str(&outline(&mut v, "after a double click resets the zoom"));
    }

    // Select All in the linked sheet under the graph, then Copy.
    v.perform(Action::SelectAll, None);
    let copied = v.perform(Action::Copy, None).copied;
    save(&mut v, dir, &format!("m4-select-all-{tone}"))?;
    menus.push_str(&outline(&mut v, "rows selected with Select All"));
    if let Some(c) = copied {
        menus.push_str("== copied (first three lines, tabs shown as |)\n");
        for l in c.lines().take(3) {
            menus.push_str(&format!("{}\n", l.replace('\t', "|")));
        }
        menus.push('\n');
    }

    // A field with the keyboard: Option-e waits as an accent, e commits the letter.
    let mut v = fresh(file, dark)?;
    if let Some(p) = axis_point(&mut v, AxisKind::X) {
        click(&mut v, p);
    }
    if let Some(f) = field_point(&v, crate::edit::Field::Title) {
        click(&mut v, f);
        key(&mut v, crate::textedit::KEY_END, Modifiers::default());
        type_text(&mut v, " caf");
        v.handle(Event::Compose {
            text: "\u{b4}".into(),
            selected: 1..1,
        });
        save(&mut v, dir, &format!("m5-dead-key-{tone}"))?;
        v.handle(Event::Text("\u{e9}".into()));
        // A Japanese input method: the reading composed, its first clause being converted.
        v.handle(Event::Text(" ".into()));
        v.handle(Event::Compose {
            text: "\u{65e5}\u{672c}\u{3054}".into(),
            selected: 0..2,
        });
        save(&mut v, dir, &format!("m6-composing-{tone}"))?;
        let caret = v.text_field();
        menus.push_str(&format!(
            "== a field composing; the candidate window goes below {caret:?}\n"
        ));
        v.handle(Event::Text("\u{65e5}\u{672c}\u{8a9e} \u{1f600}".into()));
        save(&mut v, dir, &format!("m7-committed-{tone}"))?;
        menus.push_str(&outline(&mut v, "typing in a field"));
    }
    if !dark {
        let path = dir.join("menus.txt");
        std::fs::write(&path, &menus).map_err(|e| format!("{}: {e}", path.display()))?;
        print!("{menus}");
        eprintln!("wrote {}", path.display());
    }
    Ok(())
}

// -- the worksheet as an editor ---------------------------------------------------------------

/// The workbook row and sheet of the grid in the focused pane.
fn focused_grid(v: &mut Viewer) -> Option<(usize, usize)> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let (key, sheet) = pv.grid.as_ref().map(|g| (g.0, g.1))?;
    Some((key.book, sheet))
}

/// The middle of cell `row`, `col` of the focused grid on screen.
fn cell_point(v: &mut Viewer, row: usize, col: usize) -> Option<Point> {
    let (b, s) = focused_grid(v)?;
    v.cell_box(b, s, crate::gridsel::Pos { row, col }).map(mid)
}

/// The middle of column `col`'s header in the focused grid.
fn header_point(v: &mut Viewer, col: usize) -> Option<Point> {
    let (b, s) = focused_grid(v)?;
    let (key, g, _) = v.grid_of(b, s)?;
    let sx = v.scroll.get(&key).map_or(0.0, |s| s.0);
    let c = g.cell_rect(0, col, sx, 0.0);
    Some(Point {
        x: c.x + c.width / 2.0,
        y: g.head.y + g.head.height / 2.0,
    })
}

/// The middle of the row number of `row` in the focused grid.
fn number_point(v: &mut Viewer, row: usize) -> Option<Point> {
    let (b, s) = focused_grid(v)?;
    let (key, g, _) = v.grid_of(b, s)?;
    let sy = v.scroll.get(&key).map_or(0.0, |s| s.1);
    let c = g.cell_rect(row, 0, 0.0, sy);
    Some(Point {
        x: g.body.x + 20.0,
        y: c.y + c.height / 2.0,
    })
}

fn right_click(v: &mut Viewer, pos: Point) {
    v.handle(Event::MouseDown {
        pos,
        button: MouseButton::Right,
        mods: Modifiers::default(),
        clicks: 1,
    });
    v.handle(Event::MouseUp {
        pos,
        button: MouseButton::Right,
        mods: Modifiers::default(),
    });
}

/// Clicks the context menu item titled `title`.
fn menu_click(v: &mut Viewer, title: &str) -> bool {
    let Some(m) = v.context_menu.clone() else {
        return false;
    };
    let (w, h) = (v.size.width, v.size.height);
    let (_, boxes) = m.rects(w, h);
    let mut found = m
        .items
        .iter()
        .zip(boxes)
        .find_map(|(i, b)| (i.as_ref()?.title == title).then_some(b?));
    if found.is_none() {
        // An item of a submenu: open the first one that holds it, then click it.
        for (k, i) in m.items.iter().enumerate() {
            if i.as_ref()
                .is_some_and(|i| i.sub.iter().flatten().any(|s| s.title == title))
            {
                let (_, boxes) = m.rects(w, h);
                if let Some(Some(b)) = boxes.get(k) {
                    click(v, mid(*b));
                }
                let Some(m2) = v.context_menu.clone() else {
                    return false;
                };
                let Some((items, _, sub)) = m2.sub_rects(w, h) else {
                    return false;
                };
                found = items
                    .iter()
                    .zip(sub)
                    .find_map(|(i, b)| (i.as_ref()?.title == title).then_some(b?));
                break;
            }
        }
    }
    let Some(b) = found else {
        eprintln!("no menu item {title:?}");
        return false;
    };
    click(v, mid(b));
    true
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

/// The first graph whose first plot's Y column is in a workbook: the graph's tree row and the
/// column's index in its sheet.
fn plotted_column(v: &Viewer) -> Option<(usize, usize, usize)> {
    for g in 0..v.rows.len() {
        let Some(exodus_model::Window::Graph(gr)) = v.window(g) else {
            continue;
        };
        let Some(p) = gr.layers.iter().find_map(|l| l.plots.first()) else {
            continue;
        };
        let b = v.ref_row(&p.y)?;
        let Some(exodus_model::Window::Workbook(wb)) = v.window(b) else {
            continue;
        };
        let s = wb.sheets.iter().position(|s| s.name == p.y.sheet)?;
        let c = wb.sheets[s]
            .columns
            .iter()
            .position(|c| c.name == p.y.column)?;
        return Some((g, b, c));
    }
    None
}

/// The name of column `col` of the workbook at tree row `book`, first sheet.
fn column_name(v: &Viewer, book: usize, col: usize) -> Option<String> {
    match v.window(book)? {
        exodus_model::Window::Workbook(b) => Some(b.sheets.first()?.columns.get(col)?.name.clone()),
        _ => None,
    }
}

/// Set Column Values: the form opened from the inspector, a formula typed, a mistake with its
/// span underlined, rows, applied, undone, and the formula back when the column is reselected.
fn formula_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::textedit::{KEY_ESC, KEY_RETURN, KEY_TAB};
    let mut v = fresh(file, dark)?;
    let Some((graph, book, col)) = plotted_column(&v) else {
        eprintln!("{file} has no graph plotted from a workbook: no formula states");
        return Ok(());
    };
    let y = column_name(&v, book, col).ok_or("no column name")?;
    let x = column_name(&v, book, 0).ok_or("no X column")?;
    v.ws.open(graph);
    v.paint();
    if let Some(p) = header_point(&mut v, col) {
        click(&mut v, p);
    }
    save(&mut v, dir, &format!("f01-column-{tone}"))?;
    let ins = v.chrome().inspector.ok_or("no inspector")?;
    click(&mut v, mid(crate::sheetview::column_panel(ins).set_values));
    save(&mut v, dir, &format!("f02-form-empty-{tone}"))?;
    // A formula that reads another column and the row number.
    type_text(&mut v, &format!("col({y}) * 2 + i / 100"));
    save(&mut v, dir, &format!("f03-formula-typed-{tone}"))?;
    // A mistake: the span is underlined in the field and named under it.
    key(&mut v, crate::textedit::KEY_END, Modifiers::default());
    type_text(&mut v, &format!(" + sinn(col({x}))"));
    save(&mut v, dir, &format!("f04-error-span-{tone}"))?;
    // A column that is not there.
    for _ in 0..17 {
        key(&mut v, crate::textedit::KEY_BACKSPACE, Modifiers::default());
    }
    type_text(&mut v, " + col(Q)");
    save(&mut v, dir, &format!("f05-no-column-{tone}"))?;
    for _ in 0..9 {
        key(&mut v, crate::textedit::KEY_BACKSPACE, Modifiers::default());
    }
    // Rows 3 to 8 only.
    key(&mut v, KEY_TAB, Modifiers::default());
    type_text(&mut v, "3");
    key(&mut v, KEY_TAB, Modifiers::default());
    type_text(&mut v, "8");
    save(&mut v, dir, &format!("f06-rows-{tone}"))?;
    key(&mut v, KEY_RETURN, Modifiers::default());
    save(&mut v, dir, &format!("f07-applied-{tone}"))?;
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("f08-undone-{tone}"))?;
    // The form again: the formula that was applied to this column is in the field.
    let ins = v.chrome().inspector.ok_or("no inspector")?;
    click(&mut v, mid(crate::sheetview::column_panel(ins).set_values));
    save(&mut v, dir, &format!("f09-formula-remembered-{tone}"))?;
    key(&mut v, KEY_ESC, Modifiers::default());
    // The context menu item opens it too.
    if let Some(p) = header_point(&mut v, col) {
        right_click(&mut v, p);
        save(&mut v, dir, &format!("f10-menu-{tone}"))?;
        menu_click(&mut v, "Set Column Values...");
    }
    save(&mut v, dir, &format!("f11-from-menu-{tone}"))?;
    Ok(())
}

/// A custom fit model: the chip, a formula typed, a mistake, start values, the result, a model
/// the data cannot determine, undo.
fn custom_fit_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::fitmodel::ModelKind;
    use crate::textedit::{KEY_BACKSPACE, KEY_END, KEY_RETURN};
    let mut v = fresh(file, dark)?;
    match legend_point(&mut v, 0) {
        Some(p) => click(&mut v, p),
        None => {
            if let Some(q) = point_of_first_plot(&mut v) {
                down(&mut v, q, Modifiers::default(), 2);
                up(&mut v, q);
            }
        }
    }
    let Some(t) = v.fit_target() else {
        eprintln!("no plot to fit in {file}");
        return Ok(());
    };
    // Start values read off the data the way the Gaussian's own guess does.
    let starts = v
        .target_plot(&t)
        .and_then(|pl| {
            crate::fitting::points(
                &v.project,
                pl,
                None,
                crate::fitting::Weights::None,
                (None, None),
            )
            .ok()
        })
        .and_then(|pts| ModelKind::Gauss.guess(&pts.x, &pts.y).ok());
    let Some(g) = starts else {
        eprintln!("no start values for {file}");
        return Ok(());
    };
    let (xc, w, area, base) = (g[0], g[1], g[2], g[3]);
    let height = area / (w * (std::f64::consts::PI / 2.0).sqrt());
    let chip = |v: &Viewer| card(v).and_then(|c| c.chips.last().map(|r| mid(*r)));
    if let Some(p) = chip(&v) {
        click(&mut v, p);
    }
    save(&mut v, dir, &format!("f20-custom-chip-{tone}"))?;
    type_text(&mut v, "y = y0 + A*exp(-2*((x-xc)/w)^2)");
    save(&mut v, dir, &format!("f21-custom-typed-{tone}"))?;
    // A typo: unknown function, underlined.
    key(&mut v, KEY_END, Modifiers::default());
    for _ in 0..20 {
        key(&mut v, KEY_BACKSPACE, Modifiers::default());
    }
    type_text(&mut v, "exq(-2*((x-xc)/w)^2)");
    save(&mut v, dir, &format!("f22-custom-error-{tone}"))?;
    for _ in 0..20 {
        key(&mut v, KEY_BACKSPACE, Modifiers::default());
    }
    type_text(&mut v, "exp(-2*((x-xc)/w)^2)");
    key(&mut v, KEY_RETURN, Modifiers::default());
    save(&mut v, dir, &format!("f23-custom-start-rows-{tone}"))?;
    // A start value for each parameter, by name: y0, A, xc, w.
    for (k, val) in [base, height, xc, w].into_iter().enumerate() {
        if let Some(c) = card(&v)
            && let Some(row) = c.params.get(k)
        {
            click(&mut v, mid(row.value));
            type_text(&mut v, &format!("{val}"));
            key(&mut v, KEY_RETURN, Modifiers::default());
        }
    }
    save(&mut v, dir, &format!("f24-custom-starts-{tone}"))?;
    if let Some(b) = button_point(&v, 0) {
        click(&mut v, b);
    }
    save(&mut v, dir, &format!("f25-custom-fitted-{tone}"))?;
    if let Some(c) = card(&v)
        && let Some(row) = c.params.first()
    {
        hover(&mut v, mid(row.value));
        save(&mut v, dir, &format!("f26-custom-digits-{tone}"))?;
    }
    if let Some(b) = button_point(&v, 1) {
        click(&mut v, b);
    }
    save(&mut v, dir, &format!("f27-custom-report-{tone}"))?;
    // A model with two offsets: the data cannot tell them apart.
    if let Some(c) = card(&v)
        && let Some(f) = c.formula
    {
        click(&mut v, mid(f));
        type_text(&mut v, "y = y0 + y1 + A*exp(-2*((x-xc)/w)^2)");
        key(&mut v, KEY_RETURN, Modifiers::default());
    }
    save(&mut v, dir, &format!("f28-custom-two-offsets-{tone}"))?;
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("f29-custom-undone-{tone}"))?;
    Ok(())
}

fn sheet_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::platform::{Action, App};
    use crate::textedit::{KEY_ESC, KEY_RETURN};
    let mut v = fresh(file, dark)?;
    let Some((graph, book, col)) = plotted_column(&v) else {
        eprintln!("{file} has no graph plotted from a workbook: no sheet states");
        return Ok(());
    };
    // The graph with its sheet under it: a cell of the plotted column clicked.
    v.ws.open(graph);
    let _ = book;
    if let Some(p) = cell_point(&mut v, 2, col) {
        click(&mut v, p);
    }
    save(&mut v, dir, &format!("s01-cell-{tone}"))?;
    // Typing replaces the value; Return stores it and moves down; the graph follows.
    v.handle(Event::Text("1".into()));
    type_text(&mut v, "23.5");
    save(&mut v, dir, &format!("s02-typing-{tone}"))?;
    key(&mut v, KEY_RETURN, Modifiers::default());
    save(&mut v, dir, &format!("s03-stored-{tone}"))?;
    // A decimal comma: not a number, the reason under the cell.
    type_text(&mut v, "1,5");
    key(&mut v, KEY_RETURN, Modifiers::default());
    save(&mut v, dir, &format!("s04-comma-{tone}"))?;
    key(&mut v, KEY_ESC, Modifiers::default());
    // Undone: the cell holds its old value again, bit for bit.
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("s07-undone-{tone}"))?;
    // Text in a numeric column (Origin's own columns are mostly Text & Numeric, which take
    // text; this one is numeric): asked first, stored on a second Return.
    {
        let mut n = Viewer::from_project(long_project(40, 3), "numeric.opj");
        n.preview = true;
        n.system_dark = dark;
        n.mode = crate::theme::Mode::System;
        n.handle(Event::Resize(Size {
            width: 1440.0,
            height: 900.0,
        }));
        let b = (0..n.rows.len())
            .find(|&r| n.rows[r].kind == Kind::Workbook)
            .ok_or("no workbook")?;
        n.ws.open(b);
        n.paint();
        if let Some(p) = cell_point(&mut n, 3, 1) {
            click(&mut n, p);
        }
        type_text(&mut n, "peak");
        key(&mut n, KEY_RETURN, Modifiers::default());
        save(&mut n, dir, &format!("s05-text-asked-{tone}"))?;
        key(&mut n, KEY_RETURN, Modifiers::default());
        save(&mut n, dir, &format!("s06-text-stored-{tone}"))?;
    }
    // Double-click: editing shows the value with every digit.
    if let Some(p) = cell_point(&mut v, 1, col) {
        down(&mut v, p, Modifiers::default(), 1);
        up(&mut v, p);
        down(&mut v, p, Modifiers::default(), 2);
        up(&mut v, p);
    }
    save(&mut v, dir, &format!("s08-full-digits-{tone}"))?;
    key(&mut v, KEY_ESC, Modifiers::default());

    // The workbook on its own: a range dragged, its statistics, a value hovered.
    let mut v = fresh(file, dark)?;
    v.ws.open(book);
    if let (Some(a), Some(b)) = (cell_point(&mut v, 1, 0), cell_point(&mut v, 8, col.max(1))) {
        drag(&mut v, a, b);
        up(&mut v, b);
    }
    save(&mut v, dir, &format!("s09-range-{tone}"))?;
    if let Some(&(r, _)) = v.stat_hits.get(2) {
        hover(&mut v, mid(r));
        save(&mut v, dir, &format!("s10-stat-digits-{tone}"))?;
    }
    // Keyboard: Shift-Cmd-Down spans to the last row.
    if let Some(p) = cell_point(&mut v, 3, 0) {
        click(&mut v, p);
    }
    key(
        &mut v,
        125,
        Modifiers {
            shift: true,
            cmd: true,
            ..Modifiers::default()
        },
    );
    save(&mut v, dir, &format!("s11-to-the-end-{tone}"))?;
    // A whole column: its inspector with designation, names, statistics.
    if let Some(p) = header_point(&mut v, col) {
        click(&mut v, p);
    }
    save(&mut v, dir, &format!("s12-column-{tone}"))?;
    if let Some(ins) = v.chrome().inspector {
        let f = crate::sheetview::column_panel(ins).field(crate::sheetview::MetaField::Comments);
        click(&mut v, mid(f));
        type_text(&mut v, "baseline subtracted");
        save(&mut v, dir, &format!("s13-comments-typing-{tone}"))?;
        key(&mut v, KEY_RETURN, Modifiers::default());
    }
    // The header's context menu, then a designation from it.
    if let Some(p) = header_point(&mut v, 0) {
        right_click(&mut v, p);
        if let Some(m) = v.context_menu.clone() {
            let (_, boxes) = m.rects(v.size.width, v.size.height);
            if let Some(Some(b)) = boxes.get(4) {
                hover(&mut v, mid(*b));
            }
        }
        save(&mut v, dir, &format!("s14-header-menu-{tone}"))?;
        menu_click(&mut v, "Label");
        save(&mut v, dir, &format!("s15-designated-{tone}"))?;
    }
    // Rows: two inserted above row 3 from the row numbers' menu.
    if let (Some(a), Some(b)) = (number_point(&mut v, 2), number_point(&mut v, 3)) {
        click(&mut v, a);
        down(&mut v, b, shift(), 1);
        up(&mut v, b);
        right_click(&mut v, b);
        save(&mut v, dir, &format!("s16-row-menu-{tone}"))?;
        menu_click(&mut v, "Insert 2 Rows Above");
        save(&mut v, dir, &format!("s17-rows-inserted-{tone}"))?;
    }
    // Paste past the end: a block at the last row grows the sheet and adds a column.
    let rows = v.worksheet(book, 0).map_or(0, crate::sheetedit::rows);
    let ncols = v.worksheet(book, 0).map_or(0, |w| w.columns.len());
    if ncols > 0 {
        let last = ncols - 1;
        // Scroll down so the end is on screen.
        if let Some(p) = cell_point(&mut v, 0, 0) {
            v.handle(Event::Scroll {
                pos: p,
                dx: 0.0,
                dy: -1.0e6,
                precise: true,
                mods: Modifiers::default(),
                phase: crate::platform::ScrollPhase::None,
            });
            v.paint();
        }
        if let Some(p) = cell_point(&mut v, rows.saturating_sub(1), last) {
            click(&mut v, p);
            v.perform(Action::Paste, Some("1.25\t2.5e-3\n1.5\t\n1.75\t--\n"));
            save(&mut v, dir, &format!("s18-pasted-grown-{tone}"))?;
        }
        // A 2 x 2 range and a 4 x 2 block: refused, nothing changed. Cmd-Up goes back to the
        // first row first.
        key(&mut v, 126, cmd());
        v.paint();
        if let (Some(a), Some(b)) = (cell_point(&mut v, 1, 0), cell_point(&mut v, 2, 1.min(last))) {
            drag(&mut v, a, b);
            up(&mut v, b);
            v.perform(Action::Paste, Some("1\t2\n3\t4\n5\t6\n7\t8\n"));
            save(&mut v, dir, &format!("s19-paste-refused-{tone}"))?;
        }
    }

    // A column a graph plots, deleted: the status bar names what lost its data; undo.
    let mut v = fresh(file, dark)?;
    v.ws.open(graph);
    if let Some(p) = header_point(&mut v, col) {
        right_click(&mut v, p);
        menu_click(&mut v, "Delete Column");
    }
    save(&mut v, dir, &format!("s20-deleted-used-{tone}"))?;
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("s21-delete-undone-{tone}"))?;
    if !dark {
        long_sheet(dir)?;
    }
    Ok(())
}

/// A workbook of `rows` rows and `cols` numeric columns, made in memory.
fn long_project(rows: usize, cols: usize) -> exodus_model::Project {
    use exodus_model::{
        Column, ColumnData, Designation, Folder, Project, Window, Workbook, Worksheet,
    };
    let mut taken = std::collections::BTreeSet::new();
    let columns = (0..cols)
        .map(|c| Column {
            name: {
                let n = crate::sheetedit::next_name(&taken);
                taken.insert(n.clone());
                n
            },
            designation: if c == 0 {
                Designation::X
            } else {
                Designation::Y
            },
            data: ColumnData::Numeric(
                (0..rows)
                    .map(|r| {
                        if c == 0 {
                            r as f64 * 1e-3
                        } else {
                            ((r as f64) * 1e-3 * (c as f64)).sin() + 0.1 * c as f64
                        }
                    })
                    .collect(),
            ),
            ..Column::default()
        })
        .collect();
    Project {
        root: Folder {
            windows: vec![Window::Workbook(Workbook {
                id: Default::default(),
                name: "Long".into(),
                label: String::new(),
                sheets: vec![Worksheet {
                    name: "Sheet1".into(),
                    columns,
                }],
            })],
            ..Folder::default()
        },
        ..Project::default()
    }
}

/// Builds a sheet of a million rows by twenty columns, scrolls through it frame by frame and
/// reports how long each frame takes to build and to draw; renders one frame from the middle.
fn long_sheet(dir: &Path) -> Result<(), String> {
    use exodus_model::host::Instant;
    let (rows, cols) = (1_000_000, 20);
    let t0 = Instant::now();
    let project = long_project(rows, cols);
    let built = t0.elapsed().as_secs_f64() * 1e3;
    let mut v = Viewer::from_project(project, "long.opj");
    v.preview = true;
    v.handle(Event::Resize(Size {
        width: 1440.0,
        height: 900.0,
    }));
    let book = (0..v.rows.len())
        .find(|&r| v.rows[r].kind == Kind::Workbook)
        .ok_or("no workbook")?;
    v.ws.open(book);
    v.paint();
    let at = cell_point(&mut v, 2, 2).ok_or("no grid")?;
    click(&mut v, at);
    // Every frame scrolls by a screenful and a bit, so each one shows new rows.
    let frames = 240;
    let mut build = Vec::with_capacity(frames);
    let mut draw = Vec::new();
    for i in 0..frames {
        v.handle(Event::Scroll {
            pos: at,
            dx: if i % 40 == 39 { -300.0 } else { 0.0 },
            dy: -4100.0 - (i as f64) * 3.0,
            precise: true,
            mods: Modifiers::default(),
            phase: crate::platform::ScrollPhase::None,
        });
        let t = Instant::now();
        let frame = v.paint();
        build.push(t.elapsed().as_secs_f64() * 1e3);
        if i % 20 == 0 {
            let t = Instant::now();
            render_rgba_frame(&frame)?;
            draw.push(t.elapsed().as_secs_f64() * 1e3);
        }
    }
    // Keys over the long sheet: Cmd-Down to the last row, Page Up.
    let t = Instant::now();
    key(&mut v, 125, cmd());
    key(&mut v, 116, Modifiers::default());
    v.paint();
    let keys = t.elapsed().as_secs_f64() * 1e3;
    // A whole column selected: its statistics over a million values, once.
    let hp = header_point(&mut v, 3).ok_or("no header")?;
    let t = Instant::now();
    click(&mut v, hp);
    v.paint();
    let stats_first = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    v.paint();
    let stats_again = t.elapsed().as_secs_f64() * 1e3;
    save(&mut v, dir, "s22-million-rows-light")?;
    let q = |v: &mut Vec<f64>, p: f64| {
        v.sort_by(f64::total_cmp);
        v[((v.len() as f64 - 1.0) * p).round() as usize]
    };
    let report = format!(
        "sheet: {rows} rows x {cols} columns, built in {built:.0} ms\n\
         frame build (scene of one frame, scrolled every frame), {frames} frames: median {:.2} ms, p95 {:.2} ms, max {:.2} ms\n\
         frame draw (CoreGraphics, offscreen at 2x, {} frames): median {:.2} ms, max {:.2} ms\n\
         Cmd-Down + Page Up + a frame: {keys:.2} ms\n\
         column of a million values selected, statistics + frame: {stats_first:.1} ms first, {stats_again:.2} ms after (cached)\n",
        q(&mut build.clone(), 0.5),
        q(&mut build.clone(), 0.95),
        q(&mut build, 1.0),
        draw.len(),
        q(&mut draw.clone(), 0.5),
        q(&mut draw, 1.0),
    );
    print!("{report}");
    std::fs::write(dir.join("sheet-performance.txt"), &report).map_err(|e| e.to_string())?;
    Ok(())
}

/// Draws a frame offscreen and throws the pixels away: the time it takes is the drawing.
fn render_rgba_frame(frame: &crate::platform::Frame) -> Result<(), String> {
    crate::platform::render_rgba(&frame.scene, 2.0)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A window that animates, on a clock that stands still at 0 until [`moment`] moves it.
fn moving(file: &str, dark: bool) -> Result<Viewer, String> {
    let mut v = fresh(file, dark)?;
    v.motion.off = false;
    v.motion.fixed = Some(0.0);
    v.paint();
    Ok(v)
}

/// The clock at `ms` milliseconds, one display frame there.
fn moment(v: &mut Viewer, ms: f64) {
    use crate::platform::App;
    let t = ms / 1000.0;
    v.motion.fixed = Some(t);
    v.advance(t);
}

/// Option-drag over the middle of the focused graph's first layer: a zoom.
fn zoom_rect(v: &mut Viewer) {
    if let (Some(from), Some(to)) = (frame_point(v, 0.3, 0.2), frame_point(v, 0.6, 0.7)) {
        down(v, from, alt(), 1);
        v.handle(Event::MouseDrag {
            pos: to,
            button: MouseButton::Left,
            mods: alt(),
        });
        v.handle(Event::MouseUp {
            pos: to,
            button: MouseButton::Left,
            mods: alt(),
        });
    }
}

/// Moments of the transitions (`EXODUS_UI_AT_MS`): a split, a zoom gliding with its tick
/// labels, a folder cross-fading, an undo glide and its highlight, a cell edit undone.
fn motion_states(file: &str, dir: &Path, dark: bool, tone: &str, at: &[f64]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for &ms in at {
        let name = |what: &str| format!("motion-{what}-{ms:03}ms-{tone}");
        // Cmd-\: the pane splits, the new one growing from the right edge.
        let mut v = moving(file, dark)?;
        key(&mut v, KEY_BACKSLASH, cmd());
        moment(&mut v, ms);
        save(&mut v, dir, &name("split"))?;
        // Inspector hidden: it slides out, the panes grow into its place.
        let mut v = moving(file, dark)?;
        key(
            &mut v,
            KEY_I,
            Modifiers {
                cmd: true,
                alt: true,
                ..Modifiers::default()
            },
        );
        moment(&mut v, ms);
        save(&mut v, dir, &name("inspector"))?;
        // A zoom rectangle: the ranges glide there, every frame with real tick labels.
        let mut v = moving(file, dark)?;
        zoom_rect(&mut v);
        moment(&mut v, ms);
        save(&mut v, dir, &name("zoom"))?;
        // Undone a second later: the ranges glide back and the axes light up.
        moment(&mut v, 1000.0);
        key(&mut v, crate::view::KEY_Z, cmd());
        moment(&mut v, 1000.0 + ms);
        save(&mut v, dir, &name("undo-zoom"))?;
        // Another folder: the one shown fades out over it.
        let mut v = moving(file, dark)?;
        let start = v.folder.clone();
        let other = (0..v.rows.len())
            .filter(|&r| v.rows[r].kind == Kind::Folder)
            .filter_map(|r| v.folder_of(r))
            .find(|f| {
                *f != start
                    && (0..v.rows.len()).any(|r| {
                        v.rows[r].is_window && v.folder_of(r).as_deref() == Some(f.as_slice())
                    })
            });
        if let Some(f) = other
            && let Some(p) = folder_point(&mut v, &f)
        {
            click(&mut v, p);
            moment(&mut v, ms);
            save(&mut v, dir, &name("folder"))?;
        }
        // A cell typed into, then undone: the cell lights up, holds, fades.
        let mut n = Viewer::from_project(long_project(40, 3), "numeric.opj");
        n.preview = true;
        n.system_dark = dark;
        n.mode = crate::theme::Mode::System;
        n.motion.fixed = Some(0.0);
        n.handle(Event::Resize(Size {
            width: 1440.0,
            height: 900.0,
        }));
        if let Some(b) = (0..n.rows.len()).find(|&r| n.rows[r].kind == Kind::Workbook) {
            n.ws.open(b);
            n.paint();
            if let Some(p) = cell_point(&mut n, 3, 1) {
                click(&mut n, p);
                type_text(&mut n, "42");
                key(&mut n, crate::textedit::KEY_RETURN, Modifiers::default());
                moment(&mut n, 1000.0);
                key(&mut n, crate::view::KEY_Z, cmd());
                moment(&mut n, 1000.0 + ms);
                save(&mut n, dir, &name("undo-cell"))?;
            }
        }
    }
    Ok(())
}

/// What one frame of an axis glide costs on every graph of `file`: the graph laid out at a
/// range half way into a zoom, five times, the median printed with its number of points.
fn glide_costs(file: &str) -> Result<(), String> {
    let mut v = Viewer::load(file)?;
    v.preview = true;
    let graphs: Vec<usize> = (0..v.rows.len())
        .filter(|&i| v.rows[i].kind == Kind::Graph)
        .collect();
    for t in graphs {
        let t0 = exodus_model::host::Instant::now();
        v.ensure_graph(t);
        let first = t0.elapsed().as_secs_f64() * 1000.0;
        let Some(gv) = v.graphs.get(&t) else { continue };
        let points = gv.geom.points.len();
        let Some(exodus_model::Window::Graph(g)) = v.window(t) else {
            continue;
        };
        let mut g = g.clone();
        for l in &mut g.layers {
            for ax in [&mut l.x, &mut l.y] {
                if ax.breaks.is_empty() {
                    let span = ax.to - ax.from;
                    ax.from += span * 0.1;
                    ax.to -= span * 0.1;
                }
            }
        }
        let mut ms: Vec<f64> = (0..5)
            .map(|_| {
                let t0 = exodus_model::host::Instant::now();
                let _ = v.build_graph(&g);
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        println!(
            "glide\t{}\t{}\tpoints={points}\tfirst_ms={first:.2}\tframe_ms={:.2}\t{}",
            file,
            v.graph_name(t),
            ms[2],
            if ms[2] > crate::animate::GLIDE_BUDGET_MS {
                "jumps"
            } else {
                "glides"
            }
        );
    }
    Ok(())
}

/// The first workbook sheet with an X column and a Y column after it: tree row of the book,
/// and the columns from the X to the last numeric column of the sheet.
fn plottable_sheet(v: &Viewer) -> Option<(usize, usize)> {
    use exodus_model::{ColumnData, Designation, Window};
    (0..v.rows.len()).find_map(|r| {
        let Some(Window::Workbook(b)) = v.window(r) else {
            return None;
        };
        let cols = &b.sheets.first()?.columns;
        let x = cols.iter().position(|c| c.designation == Designation::X)?;
        let last = cols
            .iter()
            .rposition(|c| !matches!(c.data, ColumnData::Text(_)))?;
        let has_y = cols[x..=last]
            .iter()
            .any(|c| c.designation == Designation::Y);
        has_y.then_some((r, last + 1))
    })
}

fn newgraph_states(file: &str, dir: &Path, dark: bool, tone: &str) -> Result<(), String> {
    use crate::textedit::KEY_RETURN;
    use exodus_model::Designation;
    const KEY_P: u16 = 35;
    let mut v = fresh(file, dark)?;
    let Some((book, end)) = plottable_sheet(&v) else {
        eprintln!("{file} has no sheet with X and Y columns: no new-graph states");
        return Ok(());
    };
    let companion = dir.join(format!("newgraph-{tone}.exodus-graphs"));
    let _ = std::fs::remove_file(&companion);
    v.newgraph.path = Some(companion.clone());
    // The book alone in the work area, its columns from the X on selected.
    v.ws.open(book);
    let first = match v.window(book) {
        Some(exodus_model::Window::Workbook(b)) => b.sheets[0]
            .columns
            .iter()
            .position(|c| c.designation == Designation::X)
            .unwrap_or(0),
        _ => 0,
    };
    if let Some(p) = header_point(&mut v, first) {
        click(&mut v, p);
    }
    // The last column may be scrolled out of view: the range is set as Shift-click would.
    if let crate::selection::Selection::Cells { grid, .. } = &mut v.sel {
        grid.cursor.col = end - 1;
    }
    save(&mut v, dir, &format!("ng1-columns-{tone}"))?;
    // Cmd-P: the strip with a live preview of each type.
    key(&mut v, KEY_P, cmd());
    save(&mut v, dir, &format!("ng2-strip-line-{tone}"))?;
    type_text(&mut v, "2");
    save(&mut v, dir, &format!("ng3-strip-scatter-{tone}"))?;
    type_text(&mut v, "4");
    save(&mut v, dir, &format!("ng4-strip-column-{tone}"))?;
    type_text(&mut v, "6");
    save(&mut v, dir, &format!("ng5-strip-box-{tone}"))?;
    type_text(&mut v, "3");
    // Return: the graph, beside the sheet, focused and marked in the tree.
    key(&mut v, KEY_RETURN, Modifiers::default());
    save(&mut v, dir, &format!("ng6-created-{tone}"))?;
    let made = v.ws.focused().current();
    if let Some(row) = made
        && let Some(p) = tree_point(&mut v, row)
    {
        hover(&mut v, p);
    }
    save(&mut v, dir, &format!("ng7-marker-{tone}"))?;
    let text = std::fs::read_to_string(&companion)
        .map_err(|e| format!("companion not written: {}: {e}", companion.display()))?;
    eprintln!(
        "companion {}: {} lines, {} bytes",
        companion.display(),
        text.lines().count(),
        text.len()
    );
    // Undo takes the graph and its pane away and deletes the companion file; redo brings both.
    key(&mut v, crate::view::KEY_Z, cmd());
    save(&mut v, dir, &format!("ng8-undone-{tone}"))?;
    if companion.exists() {
        return Err("the companion file outlived the last graph made here".into());
    }
    key(
        &mut v,
        crate::view::KEY_Z,
        Modifiers {
            cmd: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    if !companion.exists() {
        return Err("redo did not write the companion file again".into());
    }
    // The project opened again: the graph comes from the companion file, marked.
    let mut w = fresh(file, dark)?;
    w.load_companion(&companion);
    let last_graph = (0..w.rows.len())
        .rev()
        .find(|&r| w.rows[r].kind == crate::rows::Kind::Graph);
    if let Some(row) = last_graph {
        w.ws.open(row);
        if let Some(p) = tree_point(&mut w, row) {
            hover(&mut w, p);
        }
    }
    save(&mut w, dir, &format!("ng9-reopened-{tone}"))?;
    if std::env::var_os("EXODUS_UI_KEEP").is_none() {
        let _ = std::fs::remove_file(&companion);
    }
    Ok(())
}
