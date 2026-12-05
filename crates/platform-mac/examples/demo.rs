//! A window showing a hand-built scene, redrawn on resize.
//! `DEMO_QUIT_AFTER=3 cargo run -p ordinate-platform-mac --example demo` quits by itself.

mod common;

use ordinate_platform_mac::{App, Event, Redraw, Size};
use ordinate_scene::Scene;

struct Demo {
    draws: u32,
}

impl App for Demo {
    fn scene(&mut self, size: Size) -> Scene {
        self.draws += 1;
        eprintln!("draw #{} at {} x {}", self.draws, size.width, size.height);
        common::demo_scene(size.width, size.height)
    }

    fn event(&mut self, event: Event) -> Redraw {
        match event {
            Event::MouseMove { .. } => Redraw::No,
            other => {
                eprintln!("event: {other:?}");
                Redraw::Yes
            }
        }
    }

    fn title(&self) -> String {
        "ordinate demo".to_string()
    }
}

fn main() {
    if let Some(secs) = std::env::var("DEMO_QUIT_AFTER")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
    {
        ordinate_platform_mac::quit_after(secs);
    }
    if let Err(e) = ordinate_platform_mac::run(Demo { draws: 0 }) {
        eprintln!("demo: {e}");
        std::process::exit(1);
    }
}
