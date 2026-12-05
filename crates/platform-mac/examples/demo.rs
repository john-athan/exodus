//! A window showing a hand-built scene, redrawn on resize.
//! `DEMO_QUIT_AFTER=3 cargo run -p ordinate-platform-mac --example demo` quits by itself.

mod common;

use ordinate_platform_mac::{App, Event, Frame, Redraw, Size};

struct Demo {
    draws: u32,
}

impl App for Demo {
    fn frame(&mut self, size: Size) -> Frame {
        self.draws += 1;
        eprintln!("draw #{} at {} x {}", self.draws, size.width, size.height);
        let scene = common::demo_scene(size.width, size.height);
        // The demo scene is a figure: all of it in the document's fonts.
        Frame {
            document: std::iter::once(0..scene.items.len()).collect(),
            scene,
        }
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
