//! `render OUT.png [SCALE] [REPEAT]`: renders the demo scene, and with REPEAT renders it that
//! many times (for leak checks) and writes the file once.

mod common;

use ordinate_platform_mac::render_png;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: render OUT.png [SCALE] [REPEAT]");
    let scale: f64 = args.next().map_or(2.0, |s| s.parse().expect("scale"));
    let repeat: usize = args.next().map_or(1, |s| s.parse().expect("repeat"));
    let scene = common::demo_scene(900.0, 600.0);
    let mut png = Vec::new();
    for _ in 0..repeat {
        png = render_png(&scene, scale).expect("render");
    }
    std::fs::write(&out, &png).expect("write");
    eprintln!("{} bytes, {repeat} renders", png.len());
}
