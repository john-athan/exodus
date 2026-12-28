//! A heatmap's bands drawn by CoreGraphics show no seam: no pixel well inside a band differs
//! from the band's colour, at several zooms.

use exodus_model::{
    Column, ColumnData, Designation, Folder, Heat, HeatDraw, Levels, Project, WindowId, Workbook,
    Worksheet,
};
use exodus_plot::{ProjectData, from_xyz, layout};
use exodus_scene::{ApproxMetrics, Item, PathCommand};

use crate::heatgraph;
use crate::newgraph::Source;

// Fine enough that a band of rectangles would be filled in parts, which is where seams showed.
const NX: usize = 121;
const NY: usize = 261;

fn columns() -> Vec<Column> {
    let mut data = [Vec::new(), Vec::new(), Vec::new()];
    for r in 0..NY {
        for c in 0..NX {
            let (x, y) = (c as f64, r as f64);
            data[0].push(x);
            data[1].push(y);
            data[2].push((x / 21.0).sin() * 3.0 + (y / 42.0).cos() * 2.0);
        }
    }
    ["A", "B", "C"]
        .into_iter()
        .zip(data)
        .zip([Designation::X, Designation::Y, Designation::Z])
        .map(|((name, v), designation)| Column {
            name: name.into(),
            designation,
            data: ColumnData::Numeric(v),
            ..Column::default()
        })
        .collect()
}

#[test]
fn filled_bands_and_cells_show_no_seam() {
    let columns = columns();
    let numbers = |c: &Column| match &c.data {
        ColumnData::Numeric(v) => v.clone(),
        _ => Vec::new(),
    };
    let z = numbers(&columns[2]);
    let field = from_xyz(&numbers(&columns[0]), &numbers(&columns[1]), &z, None).unwrap();
    let book = Workbook {
        name: "Book1".into(),
        id: WindowId(1),
        sheets: vec![Worksheet {
            name: "Sheet1".into(),
            columns: columns.clone(),
        }],
        ..Workbook::default()
    };
    let project = Project {
        root: Folder {
            windows: vec![exodus_model::Window::Workbook(book)],
            ..Folder::default()
        },
        ..Project::default()
    };
    let data = ProjectData::from_project(&project);
    let from = heatgraph::From::Columns(
        Source {
            book: "Book1",
            book_id: WindowId(1),
            sheet: "Sheet1",
            columns: &columns,
        },
        [0, 1, 2],
    );
    for draw in [HeatDraw::Filled, HeatDraw::Cells] {
        let heat = Heat {
            draw,
            levels: Levels::Count(7),
            ..Heat::default()
        };
        let (graph, _) = heatgraph::build(&data, &from, &heat, "Graph1").unwrap();
        let map = graph.layers[0].plots[0].style.color_map.clone().unwrap();
        let scene = layout(&graph, &data, &ApproxMetrics).unwrap();
        // The layer frame, from the graph itself.
        let f = graph.layers[0].frame;
        let (ax, ay) = (&graph.layers[0].x, &graph.layers[0].y);
        if draw == HeatDraw::Filled {
            // No edge of a band runs inside it: none is met in both directions, and no
            // stroke is needed. So it holds for PDF, SVG and print.
            for item in &scene.items {
                let Item::Path {
                    commands,
                    fill: Some(_),
                    stroke,
                } = item
                else {
                    continue;
                };
                if commands.len() < 6 {
                    continue;
                }
                assert!(stroke.is_none());
                let mut edges = std::collections::HashSet::new();
                let mut first = None;
                let mut last = None;
                let key = |p: exodus_scene::Point| (p.x.to_bits(), p.y.to_bits());
                for c in commands {
                    let to = match *c {
                        PathCommand::MoveTo(p) => {
                            (first, last) = (Some(p), Some(p));
                            continue;
                        }
                        PathCommand::LineTo(p) => p,
                        PathCommand::Close => first.unwrap(),
                        PathCommand::CubicTo(..) => unreachable!(),
                    };
                    edges.insert((key(last.unwrap()), key(to)));
                    last = Some(to);
                }
                assert!(edges.iter().all(|&(a, b)| !edges.contains(&(b, a))));
            }
        }
        for scale in [1.0, 2.0, 1.37] {
            let image = exodus_platform_mac::render_rgba(&scene, scale).unwrap();
            let (mut checked, mut wrong) = (0, 0);
            for py in 0..image.height {
                for px in 0..image.width {
                    // The band at a pixel and round it, from the data alone.
                    let mut band = None;
                    let mut same = true;
                    for (dx, dy) in [
                        (0.0, 0.0),
                        (-1.6, -1.6),
                        (1.6, -1.6),
                        (-1.6, 1.6),
                        (1.6, 1.6),
                    ] {
                        let u = ((px as f64 + 0.5 + dx) / scale - f.x) / f.width;
                        let v = 1.0 - ((py as f64 + 0.5 + dy) / scale - f.y) / f.height;
                        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                            same = false;
                            break;
                        }
                        let x = ax.from + u * (ax.to - ax.from);
                        let y = ay.from + v * (ay.to - ay.from);
                        let nodes: Vec<(usize, usize)> = if draw == HeatDraw::Cells {
                            vec![(x.round() as usize, y.round() as usize)]
                        } else {
                            let c = (x.floor() as usize).min(NX - 2);
                            let r = (y.floor() as usize).min(NY - 2);
                            vec![(c, r), (c + 1, r), (c, r + 1), (c + 1, r + 1)]
                        };
                        for (c, r) in nodes {
                            let value = field.values[r.min(NY - 1) * NX + c.min(NX - 1)];
                            let b = map.levels.partition_point(|&l| l <= value).clamp(1, 7);
                            same &= band.is_none_or(|o| o == b);
                            band = Some(b);
                        }
                    }
                    let (true, Some(b)) = (same, band) else {
                        continue;
                    };
                    let want = map.fills[b - 1].unwrap();
                    checked += 1;
                    let got = image.pixel(px, py);
                    let off = (i32::from(got[0]) - i32::from(want.0)).abs() > 1
                        || (i32::from(got[1]) - i32::from(want.1)).abs() > 1
                        || (i32::from(got[2]) - i32::from(want.2)).abs() > 1;
                    wrong += usize::from(off);
                }
            }
            assert!(checked > 20_000, "{draw:?} at {scale}: {checked}");
            assert_eq!(wrong, 0, "{draw:?} at {scale}: {wrong} of {checked}");
        }
    }
}
