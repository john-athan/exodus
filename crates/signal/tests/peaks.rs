//! Peak finding and measurement.

mod reference;

use exodus_signal::peaks::*;
use exodus_signal::{Curve, Duplicates};
use reference::*;

fn curve(x: &[f64], y: &[f64]) -> Curve {
    Curve::new(x, y, Duplicates::Refuse).unwrap()
}

fn grid(n: usize, step: f64) -> Vec<f64> {
    (0..n).map(|i| i as f64 * step).collect()
}

fn gauss(x: f64, c: f64, w: f64) -> f64 {
    (-4.0 * 2f64.ln() * ((x - c) / w).powi(2)).exp()
}

#[test]
fn prominence_matches_scipy() {
    let c = curve(&grid(40, 0.25), S);
    let p = find_peaks(&c, Criteria::default(), Reference::Zero).unwrap();
    let index: Vec<f64> = p.iter().map(|p| p.index as f64).collect();
    assert_eq!(index, PK_IDX);
    for (p, want) in p.iter().zip(PK_PROM) {
        assert!((p.prominence - want).abs() < 1e-12);
    }
    let strong = Criteria {
        min_prominence: Some(1.0),
        ..Criteria::default()
    };
    assert_eq!(find_peaks(&c, strong, Reference::Zero).unwrap().len(), 1);
}

#[test]
fn measures_of_a_gauss() {
    let x = grid(401, 0.05);
    let y: Vec<f64> = x
        .iter()
        .map(|&x| 2.0 + 5.0 * gauss(x, 8.013, 1.5))
        .collect();
    let c = curve(&x, &y);
    let base = vec![2.0; x.len()];
    let p = find_peaks(&c, Criteria::default(), Reference::Baseline(&base)).unwrap();
    assert_eq!(p.len(), 1);
    let p = p[0];
    let area = 5.0 * 1.5 * (std::f64::consts::PI / (4.0 * 2f64.ln())).sqrt();
    assert!((p.x - 8.013).abs() < 1e-4, "{}", p.x);
    assert!((p.height - 5.0).abs() < 1e-4, "{}", p.height);
    assert!((p.fwhm.unwrap() - 1.5).abs() < 2e-3);
    assert!((p.area.unwrap() - area).abs() < 1e-4);
    assert!((p.centroid.unwrap() - 8.013).abs() < 1e-4);
    assert!((p.asymmetry.unwrap() - 1.0).abs() < 5e-3);
    // The same through the line between the limits, and as a dip.
    let p = find_peaks(&c, Criteria::default(), Reference::Limits).unwrap()[0];
    assert!((p.area.unwrap() - area).abs() < 1e-3);
    let dip: Vec<f64> = y.iter().map(|v| -v).collect();
    let dips = Criteria {
        dips: true,
        ..Criteria::default()
    };
    let p = find_peaks(&curve(&x, &dip), dips, Reference::Limits).unwrap()[0];
    assert!((p.height - 5.0).abs() < 1e-3);
}

#[test]
fn neighbours_split_the_area_and_tailing_shows() {
    let x = grid(601, 0.05);
    let y: Vec<f64> = x
        .iter()
        .map(|&x| {
            let tail = if x > 20.0 { 3.0 } else { 1.0 };
            4.0 * gauss(x, 8.0, 1.0) + 2.0 * gauss(x, 11.0, 1.0) + 3.0 * gauss(x, 20.0, tail)
        })
        .collect();
    let p = find_peaks(&curve(&x, &y), Criteria::default(), Reference::Zero).unwrap();
    assert_eq!(p.len(), 3);
    assert_eq!(p[0].right, p[1].left);
    let unit = (std::f64::consts::PI / (4.0 * 2f64.ln())).sqrt();
    assert!((p[0].area.unwrap() - 4.0 * unit).abs() < 1e-2);
    assert!((p[1].area.unwrap() - 2.0 * unit).abs() < 1e-2);
    // The fitted apex of such a peak leans into the tail, hence the slack.
    assert!(
        (p[2].asymmetry.unwrap() - 3.0).abs() < 0.1,
        "{:?}",
        p[2].asymmetry
    );
    let apart = Criteria {
        min_distance: Some(4.0),
        ..Criteria::default()
    };
    let p = find_peaks(&curve(&x, &y), apart, Reference::Zero).unwrap();
    assert_eq!(p.len(), 2);
    assert!((p[0].x - 8.0).abs() < 0.01);
    let wide = Criteria {
        min_width: Some(1.5),
        ..Criteria::default()
    };
    let p = find_peaks(&curve(&x, &y), wide, Reference::Zero).unwrap();
    assert_eq!(p.len(), 1);
}

#[test]
fn overlap_leaves_the_width_unknown() {
    let x = grid(201, 0.05);
    let y: Vec<f64> = x
        .iter()
        .map(|&x| 4.0 * gauss(x, 4.0, 1.5) + 4.0 * gauss(x, 5.5, 1.5))
        .collect();
    let p = find_peaks(&curve(&x, &y), Criteria::default(), Reference::Zero).unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].fwhm, None);
}

#[test]
fn a_shoulder_is_found_by_curvature() {
    let x = grid(401, 0.05);
    let y: Vec<f64> = x
        .iter()
        .map(|&x| 10.0 * gauss(x, 9.0, 2.0) + 3.0 * gauss(x, 11.0, 1.5))
        .collect();
    let c = curve(&x, &y);
    let found = find_peaks(&c, Criteria::default(), Reference::Zero).unwrap();
    assert_eq!(found.len(), 1);
    let with = Criteria {
        shoulders: Some(Shoulders {
            window: 9,
            sensitivity: 0.1,
        }),
        ..Criteria::default()
    };
    let found = find_peaks(&c, with, Reference::Zero).unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[1].kind, Kind::Shoulder);
    assert!((found[1].x - 11.0).abs() < 0.3, "{}", found[1].x);
    assert_eq!(found[1].area, None);
    // A lone peak has none.
    let y: Vec<f64> = x.iter().map(|&x| gauss(x, 9.0, 2.0)).collect();
    assert_eq!(
        find_peaks(&curve(&x, &y), with, Reference::Zero)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn flat_tops_noise_and_refusals() {
    let c = curve(&grid(7, 1.0), &[0.0, 1.0, 3.0, 3.0, 3.0, 1.0, 0.0]);
    let p = find_peaks(&c, Criteria::default(), Reference::Zero).unwrap();
    assert_eq!((p.len(), p[0].x, p[0].height), (1, 3.0, 3.0));
    // A rising end is not a peak.
    let c = curve(&grid(5, 1.0), &[0.0, 1.0, 2.0, 3.0, 4.0]);
    assert!(
        find_peaks(&c, Criteria::default(), Reference::Zero)
            .unwrap()
            .is_empty()
    );
    assert!(find_peaks(&c, Criteria::default(), Reference::Baseline(&[0.0])).is_err());
    let y: Vec<f64> = (0..5000u64)
        .map(|i| {
            // Uniform on -0.5..0.5 from a multiplicative generator, standard deviation 0.2887.
            (i.wrapping_add(1).wrapping_mul(0x9E3779B97F4A7C15) ^ (i * i * 7919))
                .wrapping_mul(0xD1B54A32D192ED03) as f64
                / u64::MAX as f64
                - 0.5
        })
        .collect();
    let s = noise(&curve(&grid(5000, 1.0), &y)).unwrap();
    assert!(s > 0.2 && s < 0.4, "{s}");
}

#[test]
fn many_maxima_are_quick() {
    // Quadratic prominence would take minutes here.
    let n = 400_000;
    let y: Vec<f64> = (0..n).map(|i| (i % 2) as f64 + i as f64 * 1e-6).collect();
    let p = find_peaks(
        &curve(&grid(n, 1.0), &y),
        Criteria::default(),
        Reference::Zero,
    )
    .unwrap();
    assert_eq!(p.len(), n / 2 - 1);
}

#[test]
fn prominence_with_many_ties_matches_the_definition() {
    for seed in 0..200u64 {
        let y: Vec<f64> = (0..40u64)
            .map(|i| ((i + 41 * seed).wrapping_mul(0x9E3779B97F4A7C15) >> 61) as f64)
            .collect();
        let c = curve(&grid(40, 1.0), &y);
        for p in find_peaks(&c, Criteria::default(), Reference::Zero).unwrap() {
            let at = y[p.index];
            let low = |side: &mut dyn Iterator<Item = &f64>| {
                side.take_while(|&&v| v <= at).fold(at, |a, &v| a.min(v))
            };
            let left = low(&mut y[..p.index].iter().rev());
            let right = low(&mut y[p.index + 1..].iter());
            assert_eq!(
                p.prominence,
                at - left.max(right),
                "seed {seed} at {}",
                p.index
            );
        }
    }
}
