//! The frame clock: a square glides across the window for 0.6 s on the display's own frames,
//! then the window rests. A thread reports how many frames came while moving and while at
//! rest (which must be none), and the process quits after 3.5 s.
//! `cargo run -p ordinate-platform-mac --example clock`

use ordinate_platform_mac::{App, Event, Frame, Redraw, Size, media_time};
use ordinate_scene::{Color, Item, PathCommand, Point, Scene};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

const GLIDE: f64 = 0.6;

static MOVING: AtomicU32 = AtomicU32::new(0);
static RESTING: AtomicU32 = AtomicU32::new(0);
static DRAWS: AtomicU32 = AtomicU32::new(0);
static TIMES: Mutex<Vec<f64>> = Mutex::new(Vec::new());

struct Glide {
    start: Option<f64>,
    now: f64,
    done: bool,
}

impl Glide {
    fn progress(&self) -> f64 {
        match self.start {
            None => 0.0,
            Some(s) => {
                let u = ((self.now - s) / GLIDE).clamp(0.0, 1.0);
                1.0 - (1.0 - u).powi(3)
            }
        }
    }
}

impl App for Glide {
    fn frame(&mut self, size: Size) -> Frame {
        DRAWS.fetch_add(1, Ordering::Relaxed);
        let side = 60.0;
        let x = 20.0 + self.progress() * (size.width - side - 40.0);
        let y = (size.height - side) / 2.0;
        let p = |x, y| PathCommand::LineTo(Point { x, y });
        Frame {
            scene: Scene {
                width: size.width,
                height: size.height,
                background: Some(Color::WHITE),
                items: vec![Item::Path {
                    commands: vec![
                        PathCommand::MoveTo(Point { x, y }),
                        p(x + side, y),
                        p(x + side, y + side),
                        p(x, y + side),
                        PathCommand::Close,
                    ],
                    stroke: None,
                    fill: Some(Color {
                        r: 20,
                        g: 90,
                        b: 200,
                        a: 255,
                    }),
                }],
            },
            document: Vec::new(),
        }
    }

    fn event(&mut self, event: Event) -> Redraw {
        if let Event::ReduceMotionChanged(on) = event {
            eprintln!("reduce motion: {on}");
        }
        Redraw::Yes
    }

    fn animating(&self) -> bool {
        !self.done
    }

    fn advance(&mut self, now: f64) -> Redraw {
        if self.done {
            RESTING.fetch_add(1, Ordering::Relaxed);
            return Redraw::No;
        }
        MOVING.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut t) = TIMES.lock() {
            t.push(now);
        }
        let start = *self.start.get_or_insert(now);
        self.now = now;
        self.done = now - start >= GLIDE;
        Redraw::Yes
    }

    fn title(&self) -> String {
        "ordinate clock".to_string()
    }

    fn initial_size(&self) -> Size {
        Size {
            width: 480.0,
            height: 160.0,
        }
    }
}

fn main() {
    let t0 = media_time();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let moving = MOVING.load(Ordering::Relaxed);
        let draws_then = DRAWS.load(Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(2000));
        let resting = RESTING.load(Ordering::Relaxed);
        let draws = DRAWS.load(Ordering::Relaxed);
        let moving_after = MOVING.load(Ordering::Relaxed);
        let times = TIMES.lock().map(|t| t.clone()).unwrap_or_default();
        let gaps: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]) * 1000.0).collect();
        let mean = gaps.iter().sum::<f64>() / gaps.len().max(1) as f64;
        let first = times.first().map_or(f64::NAN, |t| (t - t0) * 1000.0);
        println!(
            "frames while moving: {moving}, mean interval {mean:.2} ms, first frame {first:.0} ms after start"
        );
        println!(
            "during 2 s at rest: {} more ticks, {resting} ticks after done, {} more draws",
            moving_after - moving,
            draws - draws_then
        );
    });
    ordinate_platform_mac::quit_after(3.5);
    let app = Glide {
        start: None,
        now: 0.0,
        done: false,
    };
    if let Err(e) = ordinate_platform_mac::run(app) {
        eprintln!("clock: {e}");
        std::process::exit(1);
    }
}
