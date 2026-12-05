//! Offscreen renders of the window in fixed states, for checking the drawing by eye:
//! `ordinate --ui <file.opj> <outdir>`. Every state is reached through the same event
//! handler the window uses, so the renders also exercise clicks, drags and keys.

use crate::figure::AxisKind;
use crate::rows::Kind;
use crate::view::Viewer;
use ordinate_platform_mac::{Event, Modifiers, MouseButton, Size, render_frame_png};
use ordinate_scene::Point;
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

fn mid(r: ordinate_scene::Rect) -> Point {
    Point {
        x: r.x + r.width / 2.0,
        y: r.y + r.height / 2.0,
    }
}

/// The inspector box of field `f` of the selected axis.
fn field_point(v: &Viewer, f: crate::edit::Field) -> Option<Point> {
    let ins = v.chrome().inspector?;
    let id = v.selected_axis()?;
    Some(mid(v.axis_panel_rects(ins, id).field(f)))
}

/// The segmented control cell of `scale` for the selected axis.
fn scale_point(v: &Viewer, scale: ordinate_model::Scale) -> Option<Point> {
    let ins = v.chrome().inspector?;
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

fn tree_point(v: &Viewer, row: usize) -> Option<Point> {
    let vis = v.visible_rows();
    let k = vis.iter().position(|&i| i == row)?;
    let r = crate::layout::tree_row(v.chrome().tree, k, v.tree_scroll);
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
    for dark in [false, true] {
        let tone = if dark { "dark" } else { "light" };

        // 1. The single view as it opens, with the bottom axis clicked.
        let mut v = fresh(file, dark)?;
        save(&mut v, dir, &format!("1-open-{tone}"))?;
        if let Some(p) = axis_point(&mut v, AxisKind::X) {
            click(&mut v, p);
        }
        save(&mut v, dir, &format!("2-axis-{tone}"))?;

        // 2. Points taken with a rubber band; the linked rows light up.
        let mut v = fresh(file, dark)?;
        if let Some((a, b)) = band(&mut v) {
            drag(&mut v, a, b);
            save(&mut v, dir, &format!("3-band-{tone}"))?;
            up(&mut v, b);
        }
        save(&mut v, dir, &format!("4-points-{tone}"))?;

        // 3. The tiled workspace: Cmd-\ splits, tree items dragged to pane edges.
        let mut v = fresh(file, dark)?;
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
            && let Some(p) = tree_point(&v, g2)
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
            && let Some(p) = tree_point(&v, b)
        {
            drag(&mut v, p, left_bottom);
            up(&mut v, left_bottom);
        }
        if let Some(&g3) = graphs.get(2).or(graphs.first())
            && let Some(p) = tree_point(&v, g3)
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

        // 4. A workbook on its own, inspector on.
        if let Some(&b) = books.first() {
            let mut v = fresh(file, dark)?;
            if let Some(p) = tree_point(&v, b) {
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
    if let Some(s) = scale_point(&v, ordinate_model::Scale::Log10) {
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
    key(&mut v, KEY_BACKSLASH, cmd());
    if let Some(p) = tree_point(&v, g2) {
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
    let path = dir.join(format!("layout-{tone}.ordinate-layout"));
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
    let bad = dir.join(format!("bad-{tone}.ordinate-layout"));
    std::fs::write(&bad, "ordinate-layout 9\npane 0\n").map_err(|e| e.to_string())?;
    let mut ignored = fresh(file, dark)?;
    ignored.read_layout(&bad);
    save(&mut ignored, dir, &format!("23-layout-ignored-{tone}"))?;
    Ok(())
}

pub fn run(file: &str, dir: &str) -> i32 {
    match run_all(file, Path::new(dir)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ordinate: {e}");
            1
        }
    }
}
