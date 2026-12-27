//! Entry window. No project, undo stack, layout file or file handle is
//! created until the person chooses a file or opens the bundled example.
#[cfg(not(target_arch = "wasm32"))]
use crate::brand::Bitmap;
use crate::layout::contains;
use crate::paint::{Painter, inset, round_path, stroke, with_alpha, wrap_width};
use crate::platform::{
    App, Appearance, CoreTextMetrics, Cursor, Event, Frame, MouseButton, Redraw, Request, Size,
};
use crate::symbols::Symbol;
use crate::theme::{Mode, Theme, hex};
use exodus_scene::{Color, HAlign, Point, Rect, Scene, TextMetrics};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Button {
    Open,
    Example,
    Help,
    Appearance,
    Done,
}
use Button::*;

struct Layout {
    buttons: Vec<(Button, Rect)>,
    mark: Rect,
    title: f64,
    word: f64,
    subtitle: f64,
    left: f64,
    compact: bool,
    privacy: f64,
    dialog: Rect,
}
fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn layout(size: Size, help: bool) -> Layout {
    let (w, h) = (size.width, size.height);
    let compact = w < 830.0 || h < 580.;
    let narrow = w < 460.;
    let short = h < 440.;
    let portrait = w < h * 1.12;
    let left = (w * if compact { 0.075 } else { 0.10 }).max(14.);
    let side = if short {
        54.
    } else if compact {
        82.
    } else {
        (w * 0.0835).clamp(98., 144.)
    };
    let word = if short {
        42.
    } else if narrow {
        (w * 0.145).clamp(33., 55.)
    } else if compact {
        62.
    } else {
        (w * 0.061).clamp(67., 114.)
    };
    let sub = if compact {
        17.
    } else {
        (w * 0.0166).clamp(19., 28.)
    };
    let gap = if short {
        14.
    } else if compact {
        22.
    } else {
        35.
    };
    let dy = if narrow { 42. } else { 0. };
    let total = side + word * 1.04 + sub * 1.3 + gap + 97. + dy;
    let y = if portrait {
        ((h - total) * 0.22).max(56.)
    } else {
        (0.475 * h - total / 2. + 5.).max(40.)
    };
    let title = y + side + if compact { 4. } else { 11. } + word * 0.52;
    let subtitle = title + word * 0.52 + if short { 2. } else { 10. } + sub * 0.65;
    let buttons_y = subtitle + sub * 0.65 + gap;
    let bw = if compact { 163. } else { 178. };
    let done = if w < 520. { 16. } else { 32. };
    let dialog_h = if narrow { 454. } else { 375. };
    let dialog = rect(
        (w - 480.).max(24.) * 0.5,
        (h - dialog_h).max(24.) * 0.5,
        (w - 24.).clamp(0., 480.),
        (h - 24.).clamp(0., dialog_h),
    );
    let buttons = if help {
        vec![(
            Done,
            rect(
                dialog.x + dialog.width - 104.,
                dialog.y + dialog.height - 56.,
                84.,
                34.,
            ),
        )]
    } else {
        vec![
            (Open, rect(left, buttons_y, bw, 44.)),
            (
                Example,
                rect(
                    if narrow { left - 12. } else { left + bw + 11. },
                    buttons_y + dy,
                    136.,
                    44.,
                ),
            ),
            (Help, rect(w - done - 140., 21., 94., 34.)),
            (Appearance, rect(w - done - 34., 21., 34., 34.)),
        ]
    };
    Layout {
        buttons,
        mark: rect(left - side * 0.0975, y, side, side),
        left,
        word,
        title,
        subtitle,
        compact,
        privacy: buttons_y + dy + if compact { 65. } else { 76. },
        dialog,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn artwork(p: &mut Painter<'_>, size: Size, dark: bool, ground: Color) {
    static LIGHT: OnceLock<Bitmap> = OnceLock::new();
    static DARK: OnceLock<Bitmap> = OnceLock::new();
    let art = if dark {
        DARK.get_or_init(|| Bitmap::from_png(include_bytes!("../../../assets/launch/dark.png")))
    } else {
        LIGHT.get_or_init(|| Bitmap::from_png(include_bytes!("../../../assets/launch/light.png")))
    };
    let (w, h) = (size.width, size.height);
    let ratio = f64::from(art.width) / f64::from(art.height);
    let portrait = w < h * 1.12;
    let wide = w > h * 1.98;
    let height = if portrait {
        (h * 0.49).min(w * 0.86)
    } else if wide {
        h * 1.035
    } else {
        h.max(w / ratio)
    };
    let width = height * ratio;
    let x = if portrait {
        (w - width) * 0.84
    } else if wide {
        w - width
    } else {
        (w - width) * 0.5
    };
    let y = if portrait {
        h - height
    } else {
        (h - height) * 0.5
    };
    p.items.push(art.place(rect(x, y, width, height)));
    // A soft edge where tall and very wide windows show only part of the image.
    if portrait || wide {
        for i in 0..48 {
            let k = f64::from(i) / 48.;
            let r = if portrait {
                rect(0., y, w, height * (1. - k) * 0.27)
            } else {
                rect(x, 0., width * (1. - k) * 0.28, h)
            };
            p.fill(r, with_alpha(ground, (0.03 + k * k * 0.25).min(1.)));
        }
    }
}

pub struct Home {
    size: Size,
    system_dark: bool,
    display: exodus_shell::DisplayOptions,
    mode: Mode,
    metrics: Box<dyn TextMetrics>,
    help: bool,
    reading: crate::sheets::Reading,
    focus: Option<Button>,
    hover: Option<Button>,
    requests: Vec<Request>,
}

impl Home {
    pub fn new() -> Self {
        Self {
            size: Size {
                width: 1280.,
                height: 800.,
            },
            system_dark: false,
            display: exodus_shell::DisplayOptions::default(),
            mode: Mode::initial(),
            metrics: Box::new(CoreTextMetrics::interface()),
            help: false,
            reading: Default::default(),
            focus: None,
            hover: None,
            requests: Vec::new(),
        }
    }

    fn hit(&self, pos: Point) -> Option<Button> {
        layout(self.size, self.help)
            .buttons
            .into_iter()
            .find(|(_, r)| contains(*r, pos))
            .map(|(b, _)| b)
    }

    fn activate(&mut self, button: Button) {
        self.hover = None;
        match button {
            Open => self.requests.push(Request::OpenPanel),
            Example => self.requests.push(Request::OpenExample),
            Appearance => self.mode.toggle(self.system_dark),
            Help | Done => {
                self.help = button == Help;
                self.reading = Default::default();
                self.focus = Some(if self.help { Done } else { Help });
            }
        }
    }

    fn intro(&self, p: &mut Painter<'_>, size: Size, l: &Layout) {
        let t = p.th;
        let x = l.left;
        let sub = if l.compact {
            17.
        } else {
            (size.width * 0.0166).clamp(19., 28.)
        };
        let m = l.mark;
        p.lift(inset(m, m.width * 0.10), m.width * 0.21, true);
        p.items.push(crate::brand::mark(m));
        p.text(
            x - l.word * 0.045,
            l.title,
            "Exodus",
            l.word,
            true,
            t.text,
            HAlign::Left,
        );
        p.text(
            x,
            l.subtitle,
            "Open and edit Origin projects.",
            sub,
            false,
            if t.contrast {
                t.text
            } else {
                with_alpha(t.text, 0.84)
            },
            HAlign::Left,
        );
        if l.privacy < size.height - 8. {
            p.symbol(Symbol::Shield, x + 8., l.privacy, 16., t.muted);
            p.text(
                x + 22.,
                l.privacy,
                "Files stay on this device.",
                13.,
                false,
                t.muted,
                HAlign::Left,
            );
        }
        if size.height > l.privacy + 70. && size.width > 520. {
            p.text(
                36.,
                size.height - 32.,
                "Origin projects and windows · .opj, .opju, .ogg, .ogw, .ogm",
                12.,
                false,
                t.muted,
                HAlign::Left,
            );
            p.text(
                size.width - 36.,
                size.height - 32.,
                "Drop a project anywhere",
                12.,
                false,
                t.muted,
                HAlign::Right,
            );
        }
    }

    fn guide(p: &mut Painter<'_>, size: Size, r: Rect, reading: &mut crate::sheets::Reading) {
        let t = p.th;
        p.fill(
            rect(0., 0., size.width, size.height),
            if t.opaque {
                t.win
            } else {
                with_alpha(hex(0x151b2a), 0.29)
            },
        );
        p.lift(r, 22., true);
        p.round(r, 22., Some(t.panel), Some(t.line));
        let x = r.x + 26.;
        let y = r.y + 34.;
        p.text(x, y, "Getting started", 19., true, t.text, HAlign::Left);
        let clip = rect(
            x,
            r.y + 60.,
            (r.width - 32.).max(0.),
            (r.height - 127.).max(0.),
        );
        let mut lines = vec![];
        let mut height = 0.;
        for (text, size, c) in [
            (
                "Open an .opj or .opju file, or drop it on this window. Your project stays on this device.",
                14.,
                t.text,
            ),
            (
                "Choose a graph in the sidebar. Use Source to find a trace’s worksheet, or Compare to check the saved Origin preview. Press ? for shortcuts.",
                14.,
                t.text,
            ),
            (
                "Try Example opens a local copy of Urbach.opju. Your first save asks where to keep it.",
                14.,
                t.text,
            ),
            (
                "Example by Mirjana Dimitrievska and Lara Kim Linke (2026) · CC BY 4.0 · doi.org/10.5281/zenodo.19114867",
                12.,
                t.muted,
            ),
        ] {
            for line in wrap_width(text, (r.width - 52.).max(32.), &|s| {
                p.text_width(s, size, false)
            }) {
                lines.push((height, line, size, c));
                height += size + 5.;
            }
            height += 10.;
        }
        reading.measure(clip.height, height);
        p.clip(clip);
        for (off, s, sz, c) in lines {
            p.text(
                x,
                clip.y + off + 10. - reading.offset,
                &s,
                sz,
                false,
                c,
                HAlign::Left,
            );
        }
        p.unclip();
        crate::inspector::scroll_thumb(p, clip, reading.offset, reading.max);
    }

    fn control(&self, p: &mut Painter<'_>, button: Button, r: Rect) {
        let t = p.th;
        let hovered = self.hover == Some(button);
        let x = r.x + r.width / 2.;
        let y = r.y + r.height / 2.;
        let big = if r.width > 165. { 15. } else { 14. };
        if self.focus == Some(button) {
            p.path(
                round_path(inset(r, -3.), r.height / 2. + 3.),
                None,
                Some(stroke(t.focus, 2.)),
            );
        }
        match button {
            Open | Done => {
                p.primary(r, hovered);
                if button == Open {
                    p.symbol(Symbol::Folder, r.x + 31., y, 20., Color::WHITE);
                    p.text(
                        x + 13.,
                        y,
                        "Open Project…",
                        big,
                        true,
                        Color::WHITE,
                        HAlign::Center,
                    )
                } else {
                    p.text(x, y, "Done", 14., true, Color::WHITE, HAlign::Center)
                }
            }
            Example => {
                if hovered {
                    p.round(r, r.height / 2., Some(with_alpha(t.link, 0.08)), None)
                }
                p.text(x - 11., y, "Try Example", big, true, t.link, HAlign::Center);
                p.symbol(Symbol::Forward, x + 45., y, 16., t.link);
            }
            Help | Appearance => {
                p.lift(r, 17., false);
                p.round(
                    r,
                    17.,
                    Some(if hovered { t.well } else { t.chrome }),
                    Some(t.line),
                );
                if button == Help {
                    p.symbol(Symbol::Help, r.x + 22., y, 17., t.text);
                    p.text(x + 11., y, "Guide", 13., false, t.text, HAlign::Center)
                } else {
                    p.symbol(
                        if t.dark { Symbol::Sun } else { Symbol::Moon },
                        x,
                        y,
                        17.,
                        t.text,
                    )
                }
            }
        }
    }
}

impl App for Home {
    fn accessibility_value(&self) -> String {
        if self.help {
            return "Getting started. Open an Origin project or drop one in this window. Your files stay on this device. Choose a graph and press S to find its source, or C to compare it with the saved preview. Press Escape to return.".into();
        }
        match self.focus {
            Some(Open) => "Open Project",
            Some(Example) => "Try Example. Save creates a copy of Urbach.opju.",
            Some(Help) => "Getting started",
            Some(Appearance) => "Switch appearance",
            _ => "Exodus. Press Return to open a project, Tab for other choices, or question mark for help.",
        }.into()
    }
    fn initial_size(&self) -> Size {
        self.size
    }
    fn frame(&mut self, size: Size) -> Frame {
        self.size = size;
        let dark = self.mode.dark(self.system_dark);
        let t = Theme::new(dark, self.display);
        let ground = if dark { hex(0x02030a) } else { hex(0xf2f2f7) };
        let p = Painter::new(t, self.metrics.as_ref());
        #[cfg(not(target_arch = "wasm32"))]
        let mut p = p;
        // The browser has semantic HTML buttons and loads its artwork via
        // CSS. Do not pack the full-size launch images into WebAssembly.
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !t.contrast {
                artwork(&mut p, size, dark, ground);
            }
            let l = layout(size, false);
            self.intro(&mut p, size, &l);
            for (b, r) in l.buttons {
                self.control(&mut p, b, r)
            }
            if self.help {
                Self::guide(&mut p, self.size, l.dialog, &mut self.reading);
                for (b, r) in layout(size, true).buttons {
                    self.control(&mut p, b, r)
                }
            }
        }
        Frame {
            scene: Scene {
                width: size.width,
                height: size.height,
                background: Some(ground),
                items: p.items,
            },
            document: Vec::new(),
        }
    }

    fn event(&mut self, event: Event) -> Redraw {
        if self.help && self.reading.scroll(&event) {
            return Redraw::Yes;
        }
        match event {
            Event::Resize(size) => self.size = size,
            Event::AppearanceChanged(a) => self.system_dark = a == Appearance::Dark,
            Event::DisplayOptionsChanged(options) => self.display = options,
            Event::MouseMove { pos, .. } | Event::MouseDrag { pos, .. } => {
                let hit = self.hit(pos);
                if hit == self.hover {
                    return Redraw::No;
                }
                self.hover = hit
            }
            Event::MouseDown {
                pos,
                button: MouseButton::Left,
                clicks,
                ..
            } => {
                self.focus = None;
                if let Some(b) = self.hit(pos) {
                    self.activate(b)
                } else if self.help {
                    if !contains(layout(self.size, true).dialog, pos) {
                        self.activate(Done)
                    }
                } else if pos.y < 64. {
                    self.requests.push(if clicks == 2 {
                        Request::TitleDoubleClick
                    } else {
                        Request::WindowDrag
                    })
                }
            }
            Event::KeyDown {
                text, key, mods, ..
            } => {
                if key == 48 {
                    let buttons = layout(self.size, self.help).buttons;
                    let i = buttons.iter().position(|(b, _)| Some(*b) == self.focus);
                    let n = buttons.len();
                    let next = if mods.shift {
                        (i.unwrap_or(0) + n - 1) % n
                    } else {
                        i.map_or(0, |i| (i + 1) % n)
                    };
                    self.focus = Some(buttons[next].0)
                } else if key == 53 && self.help {
                    self.activate(Done)
                } else if matches!(key, 36 | 49 | 76) {
                    self.activate(self.focus.unwrap_or(if self.help { Done } else { Open }))
                } else if text == "?" {
                    self.activate(if self.help { Done } else { Help })
                } else if !mods.cmd && !mods.ctrl && text.eq_ignore_ascii_case("d") {
                    self.activate(Appearance)
                } else {
                    return Redraw::No;
                }
            }
            _ => return Redraw::No,
        }
        Redraw::Yes
    }

    fn cursor(&self) -> Cursor {
        if self.hover.is_some() {
            Cursor::PointingHand
        } else {
            Cursor::Arrow
        }
    }
    fn tooltip(&mut self, pos: Point) -> Option<String> {
        self.hit(pos).map(|b| {
            match b {
                Open => "Open a local .opj or .opju project",
                Example => "Explore Urbach.opju without changing the example",
                Help => "Getting started (?)",
                Appearance => "Switch appearance (D)",
                Done => "Close the guide (Esc)",
            }
            .into()
        })
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_and_exploring_have_different_targets() {
        let mut h = Home::new();
        for (w, height) in [(1440., 900.), (800., 500.), (390., 844.), (30., 20.)] {
            let f = h.frame(Size { width: w, height });
            assert!(!f.scene.items.is_empty());
            if w <= 30. {
                continue;
            }
            for (b, r) in layout(h.size, false).buttons {
                let pos = Point {
                    x: r.x + r.width / 2.,
                    y: r.y + r.height / 2.,
                };
                assert_eq!(h.hit(pos), Some(b));
                h.event(Event::MouseMove {
                    pos,
                    mods: Default::default(),
                });
                assert_eq!(h.cursor(), Cursor::PointingHand);
                if matches!(b, Open | Example) {
                    h.event(Event::MouseDown {
                        pos,
                        button: MouseButton::Left,
                        mods: Default::default(),
                        clicks: 1,
                    });
                    assert_eq!(
                        h.requests(),
                        vec![if b == Open {
                            Request::OpenPanel
                        } else {
                            Request::OpenExample
                        }]
                    );
                }
            }
        }
        h.system_dark = true;
        h.mode = Mode::System;
        h.activate(Help);
        h.frame(h.initial_size());
        assert_eq!(h.focus, Some(Done));
        h.activate(Done);
        assert_eq!(h.focus, Some(Help));
    }
}
