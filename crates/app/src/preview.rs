//! Offscreen renders of the window in fixed states, for checking the drawing by eye:
//! `ordinate --ui <file.opj> <outdir>`. Every state is reached through the same event
//! handler the window uses, so the renders also exercise clicks, drags and keys.

use crate::figure::AxisKind;
use crate::rows::Kind;
use crate::view::Viewer;
use ordinate_platform_mac::{Event, Modifiers, MouseButton, Size, render_png};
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

fn click(v: &mut Viewer, pos: Point) {
    down(v, pos, Modifiers::default(), 1);
    up(v, pos);
}

/// Screen position of the middle of the focused figure's axis `kind`.
fn axis_point(v: &mut Viewer, kind: AxisKind) -> Option<Point> {
    let views = v.pane_views();
    let pv = views.iter().find(|p| p.focused)?;
    let t = pv.tab?;
    let pl = v.placement(t, pv.parts.body)?;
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
    let pl = v.placement(t, pv.parts.body)?;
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
    let png = render_png(&scene, 2.0).map_err(|e| format!("{name}: {e}"))?;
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

pub fn run(file: &str, dir: &str) -> i32 {
    match run_all(file, Path::new(dir)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ordinate: {e}");
            1
        }
    }
}
