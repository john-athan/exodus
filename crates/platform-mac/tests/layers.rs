//! Kept bitmaps: a part of a frame drawn once and drawn again moved and stretched.
#![cfg(target_os = "macos")]

use ordinate_platform_mac::{Error, Frame, Image, Layer, LayerCache, Mapping, render_layers_rgba};
use ordinate_scene::{Color, Item, PathCommand, Point, Rect, Scene};

const RED: Color = Color {
    r: 220,
    g: 30,
    b: 30,
    a: 255,
};

fn square(x: f64, y: f64, side: f64, color: Color) -> Item {
    let p = |x, y| Point { x, y };
    Item::Path {
        commands: vec![
            PathCommand::MoveTo(p(x, y)),
            PathCommand::LineTo(p(x + side, y)),
            PathCommand::LineTo(p(x + side, y + side)),
            PathCommand::LineTo(p(x, y + side)),
            PathCommand::Close,
        ],
        stroke: None,
        fill: Some(color),
    }
}

fn frame(items: Vec<Item>) -> Frame {
    Frame {
        scene: Scene {
            width: 100.0,
            height: 100.0,
            background: Some(Color::WHITE),
            items,
        },
        document: Vec::new(),
    }
}

const ALL: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 100.0,
    height: 100.0,
};

fn is_red(img: &Image, x: usize, y: usize) -> bool {
    img.pixel(x, y) == [220, 30, 30, 255]
}

fn is_white(img: &Image, x: usize, y: usize) -> bool {
    img.pixel(x, y) == [255, 255, 255, 255]
}

fn keep_square(cache: &mut LayerCache, scale: f64) -> Image {
    let f = frame(vec![square(10.0, 10.0, 20.0, RED)]);
    let keep = [Layer::Keep {
        key: 7,
        items: 0..1,
        clip: ALL,
    }];
    render_layers_rgba(&f, &keep, cache, scale).expect("keep")
}

#[test]
fn a_kept_part_is_drawn_in_place_and_kept() {
    let mut cache = LayerCache::new();
    let img = keep_square(&mut cache, 2.0);
    assert!(is_red(&img, 40, 40));
    assert!(is_white(&img, 80, 80));
    assert!(cache.contains(7));
    assert_eq!(cache.len(), 1);
}

#[test]
fn a_kept_part_matches_drawing_it_directly() {
    let mut cache = LayerCache::new();
    let kept = keep_square(&mut cache, 2.0);
    let direct = render_layers_rgba(
        &frame(vec![square(10.0, 10.0, 20.0, RED)]),
        &[],
        &mut LayerCache::new(),
        2.0,
    )
    .expect("direct");
    let worst = kept
        .rgba
        .iter()
        .zip(&direct.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(worst <= Some(1), "largest channel difference {worst:?}");
}

#[test]
fn a_reused_part_moves_and_stretches_without_its_items() {
    let mut cache = LayerCache::new();
    keep_square(&mut cache, 1.0);
    // Moved 40 points right; the frame itself has no items at all.
    let moved = Layer::Reuse {
        key: 7,
        at: 0,
        clip: ALL,
        map: Mapping {
            dx: 40.0,
            ..Mapping::IDENTITY
        },
    };
    let img = render_layers_rgba(&frame(Vec::new()), &[moved], &mut cache, 1.0).expect("reuse");
    assert!(is_red(&img, 55, 20));
    assert!(is_white(&img, 20, 20));
    // Stretched twice as wide from x = 0: the square now spans x 20..60.
    let wide = Layer::Reuse {
        key: 7,
        at: 0,
        clip: ALL,
        map: Mapping {
            sx: 2.0,
            ..Mapping::IDENTITY
        },
    };
    let img = render_layers_rgba(&frame(Vec::new()), &[wide], &mut cache, 1.0).expect("reuse");
    assert!(is_red(&img, 22, 20) && is_red(&img, 57, 20));
    assert!(is_white(&img, 15, 20) && is_white(&img, 62, 20));
}

#[test]
fn a_reused_part_is_clipped() {
    let mut cache = LayerCache::new();
    keep_square(&mut cache, 1.0);
    let clipped = Layer::Reuse {
        key: 7,
        at: 0,
        clip: Rect {
            x: 0.0,
            y: 0.0,
            width: 20.0,
            height: 100.0,
        },
        map: Mapping::IDENTITY,
    };
    let img = render_layers_rgba(&frame(Vec::new()), &[clipped], &mut cache, 1.0).expect("reuse");
    assert!(is_red(&img, 15, 15));
    assert!(is_white(&img, 25, 15));
}

#[test]
fn a_key_no_frame_names_is_let_go() {
    let mut cache = LayerCache::new();
    keep_square(&mut cache, 1.0);
    render_layers_rgba(&frame(Vec::new()), &[], &mut cache, 1.0).expect("plain");
    assert!(cache.is_empty());
}

#[test]
fn reusing_what_was_never_kept_fails_loudly() {
    let reuse = Layer::Reuse {
        key: 3,
        at: 0,
        clip: ALL,
        map: Mapping::IDENTITY,
    };
    let r = render_layers_rgba(&frame(Vec::new()), &[reuse], &mut LayerCache::new(), 1.0);
    assert!(matches!(r, Err(Error::InvalidLayer(_))));
}

#[test]
fn overlapping_or_outside_ranges_fail_loudly() {
    let f = frame(vec![
        square(0.0, 0.0, 10.0, RED),
        square(20.0, 0.0, 10.0, RED),
    ]);
    let overlap = [
        Layer::Keep {
            key: 1,
            items: 0..2,
            clip: ALL,
        },
        Layer::Keep {
            key: 2,
            items: 1..2,
            clip: ALL,
        },
    ];
    let r = render_layers_rgba(&f, &overlap, &mut LayerCache::new(), 1.0);
    assert!(matches!(r, Err(Error::InvalidLayer(_))));
    let outside = [Layer::Keep {
        key: 1,
        items: 1..3,
        clip: ALL,
    }];
    let r = render_layers_rgba(&f, &outside, &mut LayerCache::new(), 1.0);
    assert!(matches!(r, Err(Error::InvalidLayer(_))));
}

#[test]
fn items_around_a_kept_part_still_draw_in_order() {
    // Blue under, red kept, nothing over: the kept red covers the blue where they overlap.
    let blue = Color {
        r: 20,
        g: 90,
        b: 200,
        a: 255,
    };
    let f = frame(vec![
        square(0.0, 0.0, 30.0, blue),
        square(20.0, 0.0, 30.0, RED),
    ]);
    let keep = [Layer::Keep {
        key: 1,
        items: 1..2,
        clip: ALL,
    }];
    let img = render_layers_rgba(&f, &keep, &mut LayerCache::new(), 1.0).expect("keep");
    assert_eq!(img.pixel(10, 10), [20, 90, 200, 255]);
    assert!(is_red(&img, 25, 10));
}
