mod common;
use common::*;
use exodus_model::*;
use exodus_plot::layout_with_warnings;
use exodus_scene::{ApproxMetrics, Item};

fn texts(layers: Vec<Layer>, books: &[Workbook]) -> Vec<String> {
    let g = Graph {
        id: Default::default(),
        name: "G".into(),
        label: String::new(),
        width: 300.0,
        height: 260.0,
        layers,
        layout: None,
    };
    let out = layout_with_warnings(&g, &data(books), &ApproxMetrics).unwrap();
    out.scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text { runs, .. } => Some(runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect()
}

#[test]
fn level_names_that_would_touch_are_wrapped_and_none_is_left_out() {
    let names = ["Grid with infill", "Stepped Gradient", "Grid Gradient"];
    let mut a = col("A", Designation::X, Vec::new());
    a.data = ColumnData::Text(names.map(String::from).to_vec());
    let books = book(vec![a, col("B", Designation::Y, vec![1.0, 2.0, 3.0])]);
    let mut x = axis(0.5, 3.5, "");
    x.categories = Some(Categories::Column(cref("A")));
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Column, "A", "B", (0, 0, 255), Symbol::None)],
    );
    let drawn = texts(vec![l], &books);
    for word in ["Grid with", "infill", "Stepped", "Grid"] {
        assert!(drawn.iter().any(|t| t == word), "{word}: {drawn:?}");
    }
    assert_eq!(drawn.iter().filter(|t| *t == "Gradient").count(), 2);
}

#[test]
fn boxes_in_a_second_layer_name_the_positions_the_first_has_none_for() {
    let named = |name: &str| {
        let mut c = col(name, Designation::Y, vec![1.0, 2.0, 3.0]);
        c.long_name = format!("{name} cycles");
        c
    };
    let books = book(vec![
        col("X", Designation::X, vec![1.0, 2.0, 3.0]),
        named("20"),
        named("40"),
    ]);
    let boxes = |ys: &[&str]| {
        let plots = ys
            .iter()
            .map(|y| plot(PlotKind::Box, "X", y, (0, 0, 255), Symbol::None))
            .collect();
        layer(
            (40.0, 20.0, 200.0, 150.0),
            axis(0.5, 2.5, ""),
            axis(0.0, 4.0, ""),
            plots,
        )
    };
    let mut second = boxes(&["20", "40"]);
    second.x.tick_labels_hidden = true;
    let drawn = texts(vec![boxes(&["20"]), second], &books);
    assert!(drawn.iter().any(|t| t == "40 cycles"), "{drawn:?}");
}

#[test]
fn a_table_writes_each_outer_name_once_under_its_inner_names() {
    let text = |name: &str, cells: [&str; 3]| {
        let mut c = col(name, Designation::X, Vec::new());
        c.data = ColumnData::Text(cells.map(String::from).to_vec());
        c
    };
    let books = book(vec![
        text("A", ["S1", "S1", "S2"]),
        text("B", ["a", "b", "c"]),
        col("C", Designation::Y, vec![1.0, 2.0, 3.0]),
    ]);
    let mut x = axis(0.5, 3.5, "");
    x.categories = Some(Categories::Table {
        inner: cref("B"),
        outer: cref("A"),
    });
    let l = layer(
        (40.0, 20.0, 200.0, 150.0),
        x,
        axis(0.0, 4.0, ""),
        vec![plot(PlotKind::Column, "B", "C", (0, 0, 255), Symbol::None)],
    );
    let drawn = texts(vec![l], &books);
    for (name, times) in [("a", 1), ("b", 1), ("c", 1), ("S1", 1), ("S2", 1)] {
        assert_eq!(
            drawn.iter().filter(|t| *t == name).count(),
            times,
            "{name}: {drawn:?}"
        );
    }
}
