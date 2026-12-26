//! Interface symbols share a 24-point grid and round caps. Drawing paths keeps
//! their weights and extents stable with different system fonts.
use crate::paint::{Painter, circle_path, round_path};
use exodus_scene::{Color, LineCap, LineJoin, PathCommand, Point, Rect, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Folder,
    Graph,
    Book,
    Source,
    Overview,
    /// Windows lying over one another.
    Desktop,
    Report,
    Search,
    Filter,
    Check,
    Close,
    Right,
    Down,
    Back,
    Forward,
    Open,
    Undo,
    Redo,
    Save,
    Export,
    Focus,
    Restore,
    Compare,
    Split,
    Project,
    Inspector,
    Plus,
    Minus,
    Sun,
    Moon,
    Shield,
    Help,
    Warning,
    Info,
    More,
    Menu,
    Done,
}

struct Outline {
    x: f64,
    y: f64,
    k: f64,
    commands: Vec<PathCommand>,
}

impl Outline {
    fn at(&self, x: f64, y: f64) -> Point {
        Point {
            x: self.x + x * self.k,
            y: self.y + y * self.k,
        }
    }
    fn lines(&mut self, pts: &[(i32, i32)]) {
        for (i, &(x, y)) in pts.iter().enumerate() {
            let p = self.at(x.into(), y.into());
            self.commands.push(if i == 0 {
                PathCommand::MoveTo(p)
            } else {
                PathCommand::LineTo(p)
            });
        }
    }
    fn curve(&mut self, a: (f64, f64), b: (f64, f64), c: (f64, f64)) {
        self.commands.push(PathCommand::CubicTo(
            self.at(a.0, a.1),
            self.at(b.0, b.1),
            self.at(c.0, c.1),
        ));
    }
    fn circle(&mut self, x: f64, y: f64, r: f64) {
        self.commands.extend(circle_path(self.at(x, y), r * self.k))
    }
    fn box_at(&mut self, x: i32, y: i32, w: i32, h: i32, r: f64) {
        let at = self.at(x.into(), y.into());
        self.commands.extend(round_path(
            Rect {
                x: at.x,
                y: at.y,
                width: f64::from(w) * self.k,
                height: f64::from(h) * self.k,
            },
            r * self.k,
        ));
    }
    fn dot(&mut self, x: f64, y: f64) {
        self.commands
            .push(PathCommand::MoveTo(self.at(x - 0.15, y)));
        self.commands
            .push(PathCommand::LineTo(self.at(x + 0.15, y)));
    }
}

impl Painter<'_> {
    pub fn symbol(&mut self, icon: Symbol, x: f64, y: f64, size: f64, color: Color) {
        use Symbol::*;
        let k = size / 24.0;
        let mut d = Outline {
            x: x - size / 2.0,
            y: y - size / 2.0,
            k,
            commands: Vec::with_capacity(16),
        };
        match icon {
            Folder => {
                d.lines(&[(3, 10), (3, 6)]);
                d.curve((3., 4.8), (3.8, 4.), (5., 4.));
                d.commands.push(PathCommand::LineTo(d.at(10., 4.)));
                d.lines(&[(10, 4), (13, 7), (20, 7)]);
                d.curve((21., 7.), (21.5, 7.6), (21.5, 8.5));
                d.commands.push(PathCommand::LineTo(d.at(21.5, 18.)));
                d.curve((21.5, 19.), (20.7, 20.), (19.5, 20.));
                d.commands.push(PathCommand::LineTo(d.at(5., 20.)));
                d.curve((3.8, 20.), (3., 19.2), (3., 18.));
                d.lines(&[(3, 18), (3, 10), (21, 10)]);
            }
            Graph => {
                d.lines(&[(3, 4), (3, 20), (21, 20)]);
                d.lines(&[(6, 16)]);
                d.curve((9., 16.), (8.7, 6.), (12., 6.));
                d.curve((15., 6.), (15., 14.), (18., 14.));
                d.curve((19., 14.), (20., 13.), (21., 12.));
            }
            Source | Book => {
                d.box_at(3, 5, 18, 14, 2.);
                d.lines(&[(3, 10), (21, 10)]);
                d.lines(&[(9, 10), (9, 19)]);
                d.lines(&[(15, 10), (15, 19)]);
                if icon == Book {
                    d.lines(&[(3, 15), (21, 15)])
                }
            }
            Desktop => {
                d.box_at(8, 9, 13, 11, 1.5);
                d.lines(&[(8, 12), (21, 12)]);
                d.lines(&[(5, 15), (3, 15), (3, 4), (16, 4), (16, 6)]);
            }
            Overview => {
                for x in [3, 14] {
                    for y in [3, 14] {
                        d.box_at(x, y, 7, 7, 1.0)
                    }
                }
            }
            Report => {
                d.box_at(5, 3, 14, 18, 2.);
                for y in [8, 12, 16] {
                    d.lines(&[(9, y), (if y == 16 { 12 } else { 15 }, y)])
                }
            }
            Search => {
                d.circle(10.5, 10.5, 7.5);
                d.lines(&[(16, 16), (21, 21)])
            }
            Filter => {
                d.circle(12., 12., 9.);
                for (x, y) in [(7, 9), (9, 12), (11, 15)] {
                    d.lines(&[(x, y), (24 - x, y)])
                }
            }
            Check => d.lines(&[(4, 12), (9, 17), (20, 6)]),
            Close => {
                d.lines(&[(6, 6), (18, 18)]);
                d.lines(&[(6, 18), (18, 6)])
            }
            Down => d.lines(&[(6, 9), (12, 15), (18, 9)]),
            Right => d.lines(&[(9, 6), (15, 12), (9, 18)]),
            Back | Forward => {
                d.lines(&[(4, 12), (20, 12)]);
                let x = if icon == Back { 4 } else { 20 };
                let t = if icon == Back { 10 } else { 14 };
                d.lines(&[(t, 6), (x, 12), (t, 18)]);
            }
            Open => {
                d.lines(&[(14, 4), (20, 4), (20, 10)]);
                if icon == Open {
                    d.lines(&[(20, 4), (10, 14)]);
                    d.lines(&[
                        (10, 5),
                        (5, 5),
                        (4, 6),
                        (4, 19),
                        (5, 20),
                        (19, 20),
                        (20, 19),
                        (20, 14),
                    ]);
                } else {
                    d.lines(&[(20, 4), (4, 20)]);
                    d.lines(&[(4, 14), (4, 20), (10, 20)]);
                }
            }
            Undo => {
                d.lines(&[(9, 5), (3, 11), (9, 17)]);
                d.lines(&[(3, 11), (13, 11)]);
                d.curve((18., 11.), (20., 13.), (21., 19.))
            }
            Redo => {
                d.lines(&[(15, 5), (21, 11), (15, 17)]);
                d.lines(&[(21, 11), (11, 11)]);
                d.curve((6., 11.), (4., 13.), (3., 19.))
            }
            Save => {
                d.lines(&[
                    (6, 3),
                    (14, 3),
                    (19, 8),
                    (19, 20),
                    (18, 21),
                    (6, 21),
                    (5, 20),
                    (5, 4),
                    (6, 3),
                ]);
                d.lines(&[(14, 3), (14, 8), (19, 8)]);
                d.lines(&[(12, 11), (12, 17)]);
                d.lines(&[(9, 14), (12, 17), (15, 14)]);
            }
            Export => {
                d.lines(&[(12, 14), (12, 2)]);
                d.lines(&[(8, 6), (12, 2), (16, 6)]);
                d.lines(&[
                    (7, 9),
                    (5, 9),
                    (4, 10),
                    (4, 20),
                    (5, 21),
                    (19, 21),
                    (20, 20),
                    (20, 10),
                    (19, 9),
                    (17, 9),
                ]);
            }
            Focus | Restore => {
                for x in [-1, 1] {
                    for y in [-1, 1] {
                        let a = if icon == Focus { 8 } else { 3 };
                        let b = 11 - a;
                        d.lines(&[
                            (12 + a * x, 12 + b * y),
                            (12 + a * x, 12 + a * y),
                            (12 + b * x, 12 + a * y),
                        ]);
                    }
                }
            }
            Compare | Project | Inspector => {
                d.box_at(3, 4, 18, 16, 2.);
                let x = match icon {
                    Project => 9,
                    Inspector => 15,
                    _ => 12,
                };
                d.lines(&[(x, 4), (x, 20)]);
                if icon == Compare {
                    for y in [7, 10, 13, 16] {
                        d.lines(&[(7, y), (9, y)])
                    }
                } else {
                    for y in [8., 11.] {
                        d.dot(if icon == Project { 6. } else { 18. }, y)
                    }
                }
            }
            Split => {
                d.lines(&[(8, 5), (5, 5), (3, 7), (3, 17), (5, 19), (8, 19)]);
                d.lines(&[(16, 5), (19, 5), (21, 7), (21, 17), (19, 19), (16, 19)]);
                d.lines(&[(12, 3), (12, 21)]);
            }
            Plus | Minus => {
                d.lines(&[(5, 12), (19, 12)]);
                if icon == Plus {
                    d.lines(&[(12, 5), (12, 19)])
                }
            }
            Sun => {
                d.circle(12., 12., 5.);
                for (x, y) in [
                    (0, 1),
                    (1, 0),
                    (0, -1),
                    (-1, 0),
                    (1, 1),
                    (-1, 1),
                    (1, -1),
                    (-1, -1),
                ] {
                    let (a, b) = if x * y == 0 { (8, 11) } else { (6, 8) };
                    d.lines(&[(12 + x * a, 12 + y * a), (12 + x * b, 12 + y * b)]);
                }
            }
            Moon => {
                d.lines(&[(21, 13)]);
                d.curve((15., 14.), (10., 9.), (11., 3.));
                d.curve((5., 3.5), (1., 9.), (4., 16.));
                d.curve((8., 24.), (20., 22.), (21., 13.));
            }
            Shield => {
                d.lines(&[(12, 2), (4, 5), (4, 11)]);
                d.curve((4., 16.), (8., 20.), (12., 22.));
                d.curve((16., 20.), (20., 16.), (20., 11.));
                d.lines(&[(20, 11), (20, 5), (12, 2)]);
                d.lines(&[(9, 12), (11, 14), (16, 9)]);
            }
            Help | Info | Done => {
                d.circle(12., 12., 9.);
                if icon == Help {
                    d.lines(&[(9, 9)]);
                    d.curve((9.4, 6.), (14.8, 6.), (14.8, 9.));
                    d.curve((14.8, 11.3), (12., 11.2), (12., 13.5));
                    d.dot(12., 16.5)
                } else if icon == Info {
                    d.lines(&[(12, 11), (12, 16)]);
                    d.dot(12., 7.)
                } else {
                    d.lines(&[(8, 12), (11, 15), (16, 9)])
                }
            }
            Warning => {
                d.lines(&[(11, 4), (2, 19), (3, 21), (21, 21), (22, 19), (13, 4)]);
                d.curve((12.5, 3.), (11.5, 3.), (11., 4.));
                d.lines(&[(12, 9), (12, 14)]);
                d.dot(12., 17.);
            }
            More => {
                for x in [5., 12., 19.] {
                    d.dot(x, 12.)
                }
            }
            Menu => {
                for y in [6, 12, 18] {
                    d.lines(&[(4, y), (20, y)])
                }
            }
        }
        let weight = match icon {
            Check | More => 2.45,
            Right | Down | Plus | Minus => 2.0,
            _ => 1.75,
        };
        self.path(
            d.commands,
            None,
            Some(Stroke {
                color,
                width: (weight * k).max(1.0),
                cap: LineCap::Round,
                join: LineJoin::Round,
                dash: Vec::new(),
            }),
        )
    }
}
