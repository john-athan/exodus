//! Times every operation on a 2048 x 2048 picture: `cargo run --release -p exodus-image
//! --example speed`.

use std::time::Instant;

use exodus_image::*;

fn main() {
    let n = 2048;
    let mut s = 1u64;
    let data = (0..n * n)
        .map(|i| {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let blob = if (i % n) % 64 < 20 && (i / n) % 64 < 20 {
                2000.0
            } else {
                0.0
            };
            1000.0 + blob + (s >> 56) as f64
        })
        .collect();
    let img = Image::new(n, n, data).expect("a picture");
    let time = |name: &str, f: &dyn Fn()| {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let t = Instant::now();
            f();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{name:28} {best:8.1} ms");
    };
    let run = |f: &dyn Fn() -> Result<Image, Error>| {
        std::hint::black_box(f().expect("a result"));
    };
    time("gaussian, sigma 2", &|| run(&|| gaussian(&img, 2.0)));
    time("gaussian, sigma 10", &|| run(&|| gaussian(&img, 10.0)));
    time("mean 5 x 5", &|| run(&|| mean(&img, 2)));
    time("mean 101 x 101", &|| run(&|| mean(&img, 50)));
    time("median 3 x 3", &|| run(&|| median(&img, 1)));
    time("median 5 x 5", &|| run(&|| median(&img, 2)));
    time("median 11 x 11", &|| run(&|| median(&img, 5)));
    time("plane background", &|| run(&|| plane_background(&img)));
    time("rolling ball, radius 50", &|| {
        run(&|| rolling_ball(&img, 50.0, 1.0, false))
    });
    time("otsu and threshold", &|| {
        run(&|| threshold(&img, otsu_threshold(&img)?))
    });
    let mask = threshold(&img, 2000.0).expect("mask");
    time("connected objects", &|| {
        std::hint::black_box(objects(&mask, &img, true, 1).expect("objects"));
    });
    time("statistics", &|| {
        std::hint::black_box(statistics(&img, Region::all(&img)).expect("statistics"));
    });
    time("histogram, 256 bins", &|| {
        std::hint::black_box(histogram(&img, Region::all(&img), 256).expect("histogram"));
    });
    time("turn", &|| run(&|| Ok(turn(&img, Turn::Clockwise))));
    time("bin 4 x 4", &|| run(&|| bin(&img, 4, false)));
    time("divide", &|| {
        run(&|| combine(&img, &img, Arithmetic::Divide))
    });
    time("power spectrum", &|| run(&|| power_spectrum(&img)));
}
