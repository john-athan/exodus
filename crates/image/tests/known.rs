//! Every expected value is worked out by hand or by a second, direct computation in the test;
//! the comment at each test says which.

use exodus_image::*;

fn image(width: usize, rows: &[&[f64]]) -> Image {
    let data: Vec<f64> = rows.iter().flat_map(|r| r.iter().copied()).collect();
    Image::new(width, rows.len(), data).unwrap()
}

/// A picture of pseudo-random values (a linear congruential generator) with some missing.
fn noise(width: usize, height: usize, holes: bool) -> Image {
    let mut s = 12345u64;
    let data = (0..width * height)
        .map(|_| {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let v = (s >> 40) as f64 / 1000.0 - 5000.0;
            if holes && (s >> 20).is_multiple_of(11) {
                MISSING
            } else {
                v
            }
        })
        .collect();
    Image::new(width, height, data).unwrap()
}

fn close(a: f64, b: f64, rel: f64) -> bool {
    a == b || (a - b).abs() <= rel * a.abs().max(b.abs()).max(1.0)
}

/// The window of radius `r` around a pixel, cut at the edge, present values only.
fn window(img: &Image, x: usize, y: usize, r: usize) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    for yy in 0..img.height {
        for xx in 0..img.width {
            let v = img.at(xx, yy);
            if xx.abs_diff(x) <= r && yy.abs_diff(y) <= r && present(v) {
                out.push((xx as f64 - x as f64, yy as f64 - y as f64, v));
            }
        }
    }
    out
}

// 1..=4 by hand: mean 2.5, sample variance (2.25+0.25+0.25+2.25)/3 = 5/3. The missing pixel is
// counted apart and not as zero. Area: 4 pixels of 0.5 x 2.
#[test]
fn statistics_of_a_region() {
    let mut img = image(
        3,
        &[&[1.0, 2.0, 99.0], &[3.0, 4.0, 99.0], &[MISSING, 99.0, 99.0]],
    );
    img.x = (0.0, 1.0);
    img.y = (10.0, 14.0);
    let region = Region {
        left: 0,
        top: 0,
        right: 2,
        bottom: 3,
    };
    let s = statistics(
        &img,
        Region {
            bottom: 2,
            ..region
        },
    )
    .unwrap();
    assert_eq!(
        (s.count, s.missing, s.sum, s.mean, s.min, s.max),
        (4, 0, 10.0, 2.5, 1.0, 4.0)
    );
    assert!(close(s.sd, (5.0f64 / 3.0).sqrt(), 1e-15));
    assert_eq!(s.area, 4.0);
    let s = statistics(&img, region).unwrap();
    assert_eq!((s.count, s.missing, s.mean), (5, 1, (10.0 + 99.0) / 5.0));
    let empty = Region {
        left: 0,
        top: 2,
        right: 1,
        bottom: 3,
    };
    assert_eq!(statistics(&img, empty), Err(Error::NoValues));
}

// Values 0, 1, 2, 3, 4 in two bins of width 2 by hand: [0, 2) holds 0 and 1, [2, 4] holds the
// rest, the upper edge included.
#[test]
fn histogram_counts() {
    let img = image(6, &[&[0.0, 1.0, 2.0, 3.0, 4.0, MISSING]]);
    let h = histogram(&img, Region::all(&img), 2).unwrap();
    assert_eq!(h.edges, [0.0, 2.0, 4.0]);
    assert_eq!(h.counts, [2, 3]);
    assert_eq!(h.centres(), [1.0, 3.0]);
}

// On the plane v = column + 10 row bilinear interpolation is exact, so every point of a profile
// has the value of the plane there; across a width the offsets cancel. Distances: the line
// (0,0) to (3,4) is 5 pixels, and with x step 2 and y step 0.5 it is hypot(6, 2) units.
#[test]
fn line_profile_interpolates() {
    let data = (0..36)
        .map(|i| (i % 6) as f64 + 10.0 * (i / 6) as f64)
        .collect();
    let mut img = Image::new(6, 6, data).unwrap();
    img.x = (0.0, 10.0);
    img.y = (0.0, 2.5);
    let p = line_profile(&img, (0.0, 0.0), (3.0, 4.0), 1).unwrap();
    assert_eq!(p.len(), 6);
    for q in &p {
        assert!(close(q.value, q.column + 10.0 * q.row, 1e-12), "{q:?}");
    }
    assert!(close(p[5].distance, 6f64.hypot(2.0), 1e-12));
    // Width 3 about a horizontal line in row 2: rows 1, 2, 3, mean is the value of row 2.
    let p = line_profile(&img, (0.5, 2.0), (4.5, 2.0), 3).unwrap();
    assert!(p.iter().all(|q| close(q.value, q.column + 20.0, 1e-12)));
    // A missing pixel is not interpolated over, and not read as zero.
    img.data[2] = MISSING;
    let p = line_profile(&img, (0.0, 0.0), (5.0, 0.0), 1).unwrap();
    assert_eq!(p[1].value, 1.0);
    assert!(is_missing(p[2].value));
    // Beside the picture there is nothing.
    let p = line_profile(&img, (0.0, -1.0), (5.0, -1.0), 1).unwrap();
    assert!(p.iter().all(|q| is_missing(q.value)));
}

// The second computation is the definition: the normalized two-dimensional weighted mean over
// the window cut at the edge and at the missing pixels.
#[test]
fn gaussian_is_the_normalized_convolution() {
    let img = noise(23, 17, true);
    let sigma = 1.3;
    let r = (4.0f64 * sigma).ceil() as usize;
    let out = gaussian(&img, sigma).unwrap();
    for y in 0..img.height {
        for x in 0..img.width {
            let v = out.at(x, y);
            if !present(img.at(x, y)) {
                assert!(is_missing(v));
                continue;
            }
            let (mut s, mut w) = (0.0, 0.0);
            for (dx, dy, p) in window(&img, x, y, r) {
                let g = (-0.5 * (dx * dx + dy * dy) / (sigma * sigma)).exp();
                s += g * p;
                w += g;
            }
            assert!(close(v, s / w, 1e-11), "{x},{y}: {v} {}", s / w);
        }
    }
    // A constant picture stays the constant at the edges too: nothing outside is read as zero.
    let flat = Image::new(5, 4, vec![7.0; 20]).unwrap();
    assert!(
        gaussian(&flat, 2.0)
            .unwrap()
            .data
            .iter()
            .all(|&v| close(v, 7.0, 1e-14))
    );
    assert!(gaussian(&flat, 0.0).is_err());
}

// Against the mean computed pixel by pixel over the same window, for radii smaller and larger
// than the picture.
#[test]
fn mean_filter_matches_the_direct_mean() {
    let img = noise(31, 19, true);
    for r in [1, 2, 3, 7, 40] {
        let out = mean(&img, r).unwrap();
        for y in 0..img.height {
            for x in 0..img.width {
                if !present(img.at(x, y)) {
                    assert!(is_missing(out.at(x, y)));
                    continue;
                }
                let w = window(&img, x, y, r);
                let direct = w.iter().map(|p| p.2).sum::<f64>() / w.len() as f64;
                assert!(close(out.at(x, y), direct, 1e-11), "r {r} at {x},{y}");
            }
        }
    }
}

// Against sorting the window. One hot pixel in a flat field disappears.
#[test]
fn median_filter_matches_sorting() {
    let img = noise(21, 13, true);
    let out = median(&img, 2).unwrap();
    for y in 0..img.height {
        for x in 0..img.width {
            if !present(img.at(x, y)) {
                assert!(is_missing(out.at(x, y)));
                continue;
            }
            let mut w: Vec<f64> = window(&img, x, y, 2).iter().map(|p| p.2).collect();
            w.sort_by(f64::total_cmp);
            let m = (w[(w.len() - 1) / 2] + w[w.len() / 2]) / 2.0;
            assert_eq!(out.at(x, y), m, "{x},{y}");
        }
    }
    let mut spike = Image::new(5, 5, vec![3.0; 25]).unwrap();
    spike.data[12] = 1000.0;
    assert_eq!(median(&spike, 1).unwrap().data, vec![3.0; 25]);
}

// The data are a plane, so the fit must return its three numbers, missing pixels or not.
#[test]
fn plane_background_recovers_a_plane() {
    let (w, h) = (40, 30);
    let data = (0..w * h)
        .map(|i| match i % 13 {
            0 => MISSING,
            _ => 100.0 + 0.25 * (i % w) as f64 - 1.5 * (i / w) as f64,
        })
        .collect();
    let img = Image::new(w, h, data).unwrap();
    let p = fit_plane(&img).unwrap();
    assert!(close(p.offset, 100.0, 1e-10) && close(p.per_column, 0.25, 1e-10));
    assert!(close(p.per_row, -1.5, 1e-10));
    let flat = combine(&img, &plane_background(&img).unwrap(), Arithmetic::Subtract).unwrap();
    for (&v, &was) in flat.data.iter().zip(&img.data) {
        assert!(if present(was) {
            v.abs() < 1e-9
        } else {
            is_missing(v)
        });
    }
    // One row tilts along the columns only.
    let line = image(4, &[&[1.0, 3.0, 5.0, 7.0]]);
    assert_eq!(
        fit_plane(&line).unwrap(),
        Plane {
            offset: 1.0,
            per_column: 2.0,
            per_row: 0.0
        }
    );
}

// The second computation is the definition of a grayscale opening with the paraboloid
// a |d|^2: erosion, then dilation, each over every pair of pixels.
#[test]
fn rolling_ball_matches_the_direct_opening() {
    let img = noise(17, 12, true);
    let (radius, unit) = (4.0, 37.0);
    let a = unit / (2.0 * radius);
    let at = |i: usize| ((i % 17) as f64, (i / 17) as f64);
    let dist = |i: usize, j: usize| (at(i).0 - at(j).0).powi(2) + (at(i).1 - at(j).1).powi(2);
    let low: Vec<f64> = (0..img.data.len())
        .map(|p| {
            (0..img.data.len())
                .filter(|&q| present(img.data[q]))
                .map(|q| img.data[q] + a * dist(p, q))
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    let out = rolling_ball(&img, radius, unit, false).unwrap();
    for p in 0..img.data.len() {
        if !present(img.data[p]) {
            assert!(is_missing(out.data[p]));
            continue;
        }
        let high = (0..img.data.len())
            .map(|q| low[q] - a * dist(p, q))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            close(out.data[p], high, 1e-10),
            "{p}: {} {high}",
            out.data[p]
        );
        assert!(
            out.data[p] <= img.data[p] + 1e-9,
            "the ball stays under the data"
        );
    }
    // Dark on light is the same on the negated picture.
    let negated = img.with_data(
        img.data
            .iter()
            .map(|&v| if present(v) { -v } else { v })
            .collect(),
    );
    let over = rolling_ball(&negated, radius, unit, true).unwrap();
    for (a, b) in out.data.iter().zip(&over.data) {
        assert!(if present(*a) {
            close(*a, -b, 1e-10)
        } else {
            is_missing(*b)
        });
    }
}

// A one pixel peak on a flat floor: the ball touches the floor around it, so its apex stands at
// most the drop over one pixel, 1 / (2 * 30), above the floor, under the peak.
#[test]
fn rolling_ball_leaves_a_peak() {
    let mut img = Image::new(41, 41, vec![10.0; 41 * 41]).unwrap();
    img.data[20 * 41 + 20] = 265.0;
    assert_eq!(rolling_ball_unit(&img), 1.0);
    let bg = rolling_ball(&img, 30.0, 1.0, false).unwrap();
    assert!(close(bg.data[20 * 41 + 20], 10.0 + 1.0 / 60.0, 1e-12));
    assert_eq!(
        bg.data.iter().filter(|&&v| close(v, 10.0, 1e-12)).count(),
        41 * 41 - 1
    );
}

// Otsu on two groups {10, 11, 12} and {200, 201}: the split lies between them, and the value
// returned is the largest of the lower group. The mask follows value > threshold.
#[test]
fn threshold_fixed_and_otsu() {
    let img = image(6, &[&[10.0, 11.0, 12.0, 200.0, 201.0, MISSING]]);
    assert_eq!(otsu_threshold(&img).unwrap(), 12.0);
    let m = threshold(&img, 12.0).unwrap();
    assert_eq!(m.data, [0.0, 0.0, 0.0, 1.0, 1.0, MISSING]);
    // The same split on values that are not integers.
    let f = img.with_data(
        img.data
            .iter()
            .map(|&v| if present(v) { v / 7.0 } else { v })
            .collect(),
    );
    assert_eq!(otsu_threshold(&f).unwrap(), 12.0 / 7.0);
    let flat = image(2, &[&[1.0, 1.0]]);
    assert!(otsu_threshold(&flat).is_err());
}

// Drawn by hand: a 2 x 2 square, one pixel touching it only at a corner, and a bar of three.
#[test]
fn connected_objects() {
    let mask = image(
        6,
        &[
            &[1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            &[1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0, 0.0, MISSING, 0.0],
            &[0.0, 1.0, 1.0, 1.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ],
    );
    let values = mask.with_data((0..36).map(|i| i as f64).collect());
    let found = objects(&mask, &values, true, 1).unwrap();
    assert_eq!(found.iter().map(|o| o.pixels).collect::<Vec<_>>(), [5, 3]);
    // The five pixels: columns 0,1,0,1,2 and rows 0,0,1,1,2, values 0,1,6,7,14.
    assert_eq!(found[0].centre, (4.0 / 5.0, 4.0 / 5.0));
    assert_eq!(found[0].position, (1.8, 1.8));
    assert_eq!((found[0].sum, found[0].mean), (28.0, 5.6));
    assert!(close(
        found[0].diameter,
        2.0 * (5.0 / std::f64::consts::PI).sqrt(),
        1e-15
    ));
    assert!(found[0].touches_edge && !found[1].touches_edge);
    let found = objects(&mask, &values, false, 2).unwrap();
    assert_eq!(found.iter().map(|o| o.pixels).collect::<Vec<_>>(), [4, 3]);
    // A U shape joins only at its bottom row: one object, whatever the reading order.
    let u = image(3, &[&[1.0, 0.0, 1.0], &[1.0, 0.0, 1.0], &[1.0, 1.0, 1.0]]);
    assert_eq!(objects(&u, &u, false, 1).unwrap().len(), 1);
}

// By hand on a 3 x 2 picture with x over 10, 20, 30 and y over 1, 2.
#[test]
fn crop_turn_flip_keep_positions() {
    let mut img = image(3, &[&[1.0, 2.0, 3.0], &[4.0, 5.0, MISSING]]);
    img.x = (10.0, 30.0);
    img.y = (1.0, 2.0);
    let c = crop(
        &img,
        Region {
            left: 1,
            top: 0,
            right: 3,
            bottom: 1,
        },
    )
    .unwrap();
    assert_eq!(
        (c.width, c.height, c.data.clone(), c.x, c.y),
        (2, 1, vec![2.0, 3.0], (20.0, 30.0), (1.0, 2.0))
    );
    let cw = turn(&img, Turn::Clockwise);
    assert_eq!((cw.width, cw.height), (2, 3));
    assert_eq!(cw.data, [4.0, 1.0, 5.0, 2.0, MISSING, 3.0]);
    assert_eq!((cw.x, cw.y), ((2.0, 1.0), (10.0, 30.0)));
    // Every value keeps its own position under a quarter turn.
    let was = |im: &Image, v: f64| {
        let i = im.data.iter().position(|&d| d == v).unwrap();
        (
            im.x_at((i % im.width) as f64),
            im.y_at((i / im.width) as f64),
        )
    };
    assert_eq!(was(&img, 2.0), (20.0, 1.0));
    assert_eq!(was(&cw, 2.0), (1.0, 20.0));
    assert_eq!(turn(&cw, Turn::Counterclockwise), img);
    let ccw = turn(&img, Turn::Counterclockwise);
    assert_eq!(ccw.data, [3.0, MISSING, 2.0, 5.0, 1.0, 4.0]);
    assert_eq!(turn(&turn(&img, Turn::Half), Turn::Half), img);
    assert_eq!(flip(&img, true).data, [3.0, 2.0, 1.0, MISSING, 5.0, 4.0]);
    assert_eq!(flip(&img, false).data, [4.0, 5.0, MISSING, 1.0, 2.0, 3.0]);
}

// Blocks of 2 x 2 by hand; the fifth column and third row are left out. A block with a missing
// pixel has no sum, and its mean is that of the other three. Positions are the block middles.
#[test]
fn binning() {
    let mut img = image(
        5,
        &[
            &[1.0, 2.0, 3.0, 4.0, 9.0],
            &[5.0, 6.0, 7.0, MISSING, 9.0],
            &[9.0, 9.0, 9.0, 9.0, 9.0],
        ],
    );
    img.x = (0.0, 8.0);
    img.y = (0.0, 2.0);
    let m = bin(&img, 2, false).unwrap();
    assert_eq!(
        (m.width, m.height, m.data.clone()),
        (2, 1, vec![3.5, 14.0 / 3.0])
    );
    assert_eq!((m.x, m.y), ((1.0, 5.0), (0.5, 2.5)));
    assert_eq!(bin(&img, 2, true).unwrap().data, [14.0, MISSING]);
    assert!(bin(&img, 4, true).is_err());
}

// Nothing divides by zero into infinity, and nothing reads a missing pixel as zero.
#[test]
fn image_arithmetic() {
    let a = image(3, &[&[6.0, MISSING, 1.0]]);
    let b = image(3, &[&[2.0, 2.0, 0.0]]);
    assert_eq!(
        combine(&a, &b, Arithmetic::Subtract).unwrap().data,
        [4.0, MISSING, 1.0]
    );
    assert_eq!(
        combine(&a, &b, Arithmetic::Divide).unwrap().data,
        [3.0, MISSING, MISSING]
    );
    let c = image(2, &[&[1.0, 2.0]]);
    assert_eq!(
        combine(&a, &c, Arithmetic::Divide),
        Err(Error::SizeDiffers((3, 1), (2, 1)))
    );
}

// A cosine of 3 periods over 16 columns and offset 2: |F|^2 / N^2 is 4 at zero frequency and
// (1/2)^2 = 0.25 at +-3/16 cycles per unit (Euler's formula); all else is zero. The second
// picture has sizes 7 x 5, which are not powers of two, checked by Parseval's theorem.
#[test]
fn power_spectrum_of_a_cosine() {
    let data = (0..16 * 8)
        .map(|i| 2.0 + (std::f64::consts::TAU * 3.0 * (i % 16) as f64 / 16.0).cos())
        .collect();
    let img = Image::new(16, 8, data).unwrap();
    let p = power_spectrum(&img).unwrap();
    assert_eq!((p.x_at(8.0), p.y_at(4.0)), (0.0, 0.0));
    assert_eq!(p.x_at(11.0), 3.0 / 16.0);
    for y in 0..8 {
        for x in 0..16 {
            let want = match (x, y) {
                (8, 4) => 4.0,
                (5 | 11, 4) => 0.25,
                _ => 0.0,
            };
            assert!((p.at(x, y) - want).abs() < 1e-12, "{x},{y}: {}", p.at(x, y));
        }
    }
    let odd = noise(7, 5, false);
    let p = power_spectrum(&odd).unwrap();
    let mean_square = odd.data.iter().map(|v| v * v).sum::<f64>() / 35.0;
    assert!(close(p.data.iter().sum(), mean_square, 1e-12));
    assert!(matches!(power_spectrum(&noise(8, 8, true)), Err(Error::Missing(n)) if n > 0));
}

// The threaded path (more than 40 000 pixels) gives the same as the definition at sampled places.
#[test]
fn large_pictures_split_over_threads() {
    let img = noise(300, 257, true);
    let out = mean(&img, 2).unwrap();
    let med = median(&img, 1).unwrap();
    for i in (0..300 * 257).step_by(997) {
        let (x, y) = (i % 300, i / 300);
        if present(img.data[i]) {
            let w = window(&img, x, y, 2);
            assert!(close(
                out.data[i],
                w.iter().map(|p| p.2).sum::<f64>() / w.len() as f64,
                1e-11
            ));
            let mut w: Vec<f64> = window(&img, x, y, 1).iter().map(|p| p.2).collect();
            w.sort_by(f64::total_cmp);
            assert_eq!(med.data[i], (w[(w.len() - 1) / 2] + w[w.len() / 2]) / 2.0);
        }
    }
}
