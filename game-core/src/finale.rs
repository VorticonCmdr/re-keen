//! The ending (KEEN1.EXE `FUN_823f`): Keen back at the ship on the map, the
//! flight home over LEVEL81, the bedroom scene on FINALE.CK1 and the
//! Mothership, then ENDTEXT and the high scores. Built as a small script of
//! the original's steps; positions, delays (vertical retraces at 70 Hz) and
//! motion tables are the original's, the text comes from the executable.

use crate::formats::{read_level, Level};
use crate::screens::{decode_picture, ds};
use crate::ui::Canvas;
use crate::{blit_sprite, screens, Game, Mode, Tiles, FRAME, WIDTH};

/// Sprites the finale draws.
mod spr {
    pub const MAPKEENL1: u16 = 40;
    pub const SMALLSHIP1: u16 = 115;
    pub const SMALLSHIP2: u16 = 116;
    pub const POINT: u16 = 117;
    pub const MARK: u16 = 118;
}

const WINDON: usize = 12;
const WINDOFF: usize = 13;
/// Retraces per typed character (`FUN_8203`).
const TYPE_VBLS: u32 = 6;
/// The finale's paced frames run at the game's frame rate.
const FRAME_TICS: u32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Bg {
    Black,
    Map,
    Space,
    Picture,
}

#[derive(Clone, Debug)]
enum Op {
    Bg(Bg),
    Cam(i32, i32),
    Ship(Option<u16>),
    ShipAt(i32, i32),
    Keen(bool),
    Wait(u32),
    FadeIn,
    FadeOut,
    /// A window frame `FUN_5fb6(x1, y1, x2, y2)`; text starts inside it.
    Window(i32, i32, i32, i32),
    /// Type strings into the last window, one character per 6 retraces.
    Type(Vec<u16>),
    /// Print strings into the last window at once.
    Print(Vec<u16>),
    /// Fill the last window with black.
    Clear,
    Bitmap(usize),
    Sound(&'static str),
    /// `n` paced frames moving the ship by (dx, dy) and the camera by
    /// (cdx, cdy), with an optional sprite (MARK or POINT) above the ship.
    Move { n: u32, dx: i32, dy: i32, cdx: i32, cdy: i32, above: Option<u16> },
}

enum Item {
    Frame(i32, i32, i32, i32),
    Text { col: i32, row: i32, bytes: Vec<u8>, shown: usize },
    Black(i32, i32, i32, i32),
    Bitmap(usize),
}

pub(crate) struct Finale {
    ops: Vec<Op>,
    pc: usize,
    vbls: u32,
    tics: u32,
    done: u32,
    bg: Bg,
    cam: (i32, i32),
    ship: (i32, i32),
    ship_sprite: Option<u16>,
    above: Option<u16>,
    keen: bool,
    items: Vec<Item>,
    /// The palette level the scene is shown at (0 black .. 3 full).
    level: u8,
}

/// Expand a table of (count, dx, dy) moves into `Move` ops.
fn path(table: &[(u32, i32, i32)]) -> Vec<Op> {
    table.iter().map(|&(n, dx, dy)| Op::Move { n, dx, dy, cdx: 0, cdy: 0, above: None }).collect()
}

fn script() -> Vec<Op> {
    use Op::*;
    let mut s = vec![
        // 1. Keen at the ship on the map.
        Bg(self::Bg::Map),
        Cam(48, 560),
        Keen(true),
        Wait(300),
        Window(5, 15, 42, 20),
        FadeIn,
        Type(ds::FINALE_MAP.to_vec()),
        Wait(240),
        FadeOut,
        // 2. The flight home.
        Keen(false),
        Bg(self::Bg::Space),
        Cam(0, 0),
        ShipAt(100, 80),
        Ship(Some(spr::SMALLSHIP1)),
        FadeIn,
    ];
    // DS:2936: lift-off, each step followed by 4 retraces.
    for &(dx, dy) in [(0, -3); 10].iter().chain(&[(3, -3), (3, -2), (3, -1), (3, 0)]) {
        s.push(Move { n: 1, dx, dy, cdx: 0, cdy: 0, above: None });
        s.push(Wait(4));
    }
    s.extend([
        Move { n: 21, dx: 3, dy: 1, cdx: 0, cdy: 0, above: None },
        Move { n: 201, dx: 3, dy: 1, cdx: 3, cdy: 1, above: None },
        Move { n: 20, dx: 0, dy: 1, cdx: 0, cdy: 3, above: None },
        Move { n: 41, dx: 0, dy: 1, cdx: 0, cdy: 0, above: None },
        Wait(20),
        Move { n: 31, dx: 0, dy: 0, cdx: 0, cdy: 0, above: Some(spr::MARK) },
        Ship(Some(spr::SMALLSHIP2)),
        Move { n: 51, dx: -2, dy: 0, cdx: 0, cdy: 0, above: None },
        Move { n: 31, dx: 0, dy: 0, cdx: 0, cdy: 0, above: Some(spr::POINT) },
        Ship(Some(spr::SMALLSHIP1)),
    ]);
    // DS:2a1e: down to the house.
    s.extend(path(&[(2, 3, -1), (6, 3, -2), (7, 3, 0), (8, 3, 1), (8, 3, 2), (1, 2, 2), (7, 1, 2)]));
    s.extend([Wait(60), FadeOut, Ship(None), Bg(self::Bg::Picture), FadeIn]);
    // 3. The bedroom.
    let f = |o: &[u16]| o.to_vec();
    s.extend([
        Window(4, 15, 27, 19),
        Type(f(&ds::FINALE_HOME)),
        Wait(120),
        Clear,
        Wait(60),
        Bitmap(WINDON),
        Sound("CLICKSND"),
        Wait(120),
        Bitmap(WINDOFF),
        Sound("CLICKSND"),
        Wait(300),
        Window(4, 15, 27, 19),
        Type(f(&ds::FINALE_HONEY)),
        Wait(180),
        Clear,
        Wait(60),
        Bitmap(WINDON),
        Sound("CLICKSND"),
        Window(4, 15, 27, 20),
        Type(f(&ds::FINALE_BILLY[..1])),
        Print(f(&ds::FINALE_BILLY[1..])),
        Wait(240),
        Clear,
        Window(4, 15, 27, 18),
        Type(f(&ds::FINALE_AW_MOM)),
        Wait(180),
        Clear,
        Window(4, 15, 29, 19),
        Type(f(&ds::FINALE_WELL)),
        Wait(180),
        Clear,
        Window(4, 15, 27, 17),
        Type(vec![ds::FINALE_OK_MOM]),
        Wait(180),
        Window(4, 15, 27, 17),
        Type(vec![ds::FINALE_GOODNIGHT]),
        Wait(180),
        Clear,
        Wait(60),
        Bitmap(WINDOFF),
        Sound("CLICKSND"),
        Wait(300),
        Bitmap(WINDON),
        Window(4, 15, 29, 21),
        Sound("CLICKSND"),
        Type(f(&ds::FINALE_NO_SLEEP)),
        Wait(300),
        FadeOut,
        // 4. Off to the Mothership.
        Bg(self::Bg::Space),
        Ship(Some(spr::SMALLSHIP2)),
        FadeIn,
        Wait(30),
    ]);
    // DS:2972.
    s.extend(path(&[
        (8, -3, -3),
        (8, -3, -2),
        (8, -3, -1),
        (7, -3, 0),
        (2, -3, 1),
        (2, -3, 2),
        (4, -4, 2),
        (1, -4, 3),
        (1, -3, 3),
        (1, -2, 3),
    ]));
    s.extend([
        Ship(Some(spr::SMALLSHIP1)),
        Move { n: 1, dx: 0, dy: 0, cdx: 0, cdy: 0, above: None },
        Wait(60),
        Window(12, 3, 32, 5),
        Type(vec![ds::TO_BE_CONTINUED]),
        Wait(400),
        Sound("keensleft"),
    ]);
    s
}

impl Finale {
    pub(crate) fn new() -> Finale {
        Finale {
            ops: script(),
            pc: 0,
            vbls: 0,
            tics: 0,
            done: 0,
            bg: Bg::Black,
            cam: (0, 0),
            ship: (0, 0),
            ship_sprite: None,
            above: None,
            keen: false,
            items: Vec::new(),
            level: 0,
        }
    }

    /// The last window's text position.
    fn text_origin(&self) -> (i32, i32) {
        self.items
            .iter()
            .rev()
            .find_map(|i| match i {
                Item::Frame(x1, y1, _, _) => Some((x1 + 1, y1 + 1)),
                _ => None,
            })
            .unwrap_or((5, 16))
    }

    fn last_window(&self) -> Option<(i32, i32, i32, i32)> {
        self.items.iter().rev().find_map(|i| match *i {
            Item::Frame(a, b, c, d) => Some((a, b, c, d)),
            _ => None,
        })
    }

    fn next(&mut self) {
        self.pc += 1;
        self.vbls = 0;
        self.tics = 0;
        self.done = 0;
    }
}

impl Game {
    pub(crate) fn start_finale(&mut self) {
        self.render_level();
        self.fade_to(Mode::Finale(Box::new(Finale::new())));
    }

    fn finale_level(&mut self, name: &str) -> Option<Level> {
        if let Some((_, l)) = self.finale_levels.iter().find(|(n, _)| n == name) {
            return Some(l.clone());
        }
        let level = read_level(self.file(name).ok()?).ok()?;
        self.finale_levels.push((name.to_string(), level.clone()));
        Some(level)
    }

    pub(crate) fn finale_tick(&mut self, mut f: Box<Finale>, tics: u32, vbls: u32) {
        f.vbls += vbls;
        f.tics += tics;
        loop {
            let Some(op) = f.ops.get(f.pc).cloned() else {
                // Game over is drawn over the bare scene, its scroll snapped
                // to whole tiles (FUN_8b87).
                f.items.clear();
                f.ship_sprite = None;
                f.cam = (f.cam.0 & !15, f.cam.1 & !15);
                f.level = 3;
                self.render_finale(&f);
                self.game_over = true;
                self.mode = self.open_end_text();
                return;
            };
            match op {
                Op::Bg(bg) => {
                    if f.bg != bg {
                        f.items.clear();
                    }
                    f.bg = bg;
                }
                Op::Cam(x, y) => f.cam = (x, y),
                Op::Ship(s) => f.ship_sprite = s,
                Op::ShipAt(x, y) => f.ship = (x, y),
                Op::Keen(k) => f.keen = k,
                Op::Wait(n) => {
                    if f.vbls < n {
                        break;
                    }
                }
                Op::FadeIn => {
                    f.level = match f.vbls {
                        0..=8 => 0,
                        9..=16 => 1,
                        _ => 3,
                    };
                    if f.vbls < 17 {
                        break;
                    }
                }
                Op::FadeOut => {
                    f.level = match f.vbls {
                        0..=7 => 3,
                        8..=15 => 2,
                        16..=23 => 1,
                        _ => 0,
                    };
                    if f.vbls < 24 {
                        break;
                    }
                }
                Op::Window(x1, y1, x2, y2) => f.items.push(Item::Frame(x1, y1, x2, y2)),
                Op::Type(offs) | Op::Print(offs) => {
                    let typed = matches!(f.ops[f.pc], Op::Type(_));
                    let bytes: Vec<u8> = offs.iter().flat_map(|&o| self.strings.bytes(o).to_vec()).collect();
                    // Text starts inside the window, or right after text
                    // already printed there.
                    let start = match f.items.last() {
                        Some(Item::Text { col, row, bytes: b, .. }) => {
                            let mut end = (*col, *row);
                            for &c in b {
                                if c == b'\n' {
                                    end = (*col, end.1 + 1);
                                } else {
                                    end.0 += 1;
                                }
                            }
                            end
                        }
                        _ => f.text_origin(),
                    };
                    let n = bytes.len();
                    let shown = if typed { ((f.vbls / TYPE_VBLS) as usize).min(n) } else { n };
                    if f.done == 0 {
                        let (c, r) = start;
                        f.items.push(Item::Text { col: c, row: r, bytes, shown });
                        f.done = 1;
                    } else if let Some(Item::Text { shown: s, .. }) = f.items.last_mut() {
                        *s = shown;
                    }
                    if shown < n {
                        break;
                    }
                }
                Op::Clear => {
                    if let Some((a, b, c, d)) = f.last_window() {
                        f.items.retain(|i| matches!(i, Item::Bitmap(_) | Item::Black(..)));
                        f.items.push(Item::Black(a, b, c, d));
                    }
                }
                Op::Bitmap(n) => {
                    f.items.retain(|i| !matches!(i, Item::Bitmap(_)));
                    f.items.insert(0, Item::Bitmap(n));
                }
                Op::Sound(name) => self.play_sound(name),
                Op::Move { n, dx, dy, cdx, cdy, above } => {
                    f.above = above;
                    while f.done < n && f.tics >= FRAME_TICS {
                        f.tics -= FRAME_TICS;
                        f.done += 1;
                        f.ship.0 += dx;
                        f.ship.1 += dy;
                        f.cam.0 += cdx;
                        f.cam.1 += cdy;
                    }
                    if f.done < n {
                        break;
                    }
                    f.above = None;
                }
            }
            f.next();
        }
        self.render_finale(&f);
        self.mode = Mode::Finale(f);
    }

    fn render_finale(&mut self, f: &Finale) {
        match f.bg {
            Bg::Black => self.framebuffer.fill(0),
            Bg::Map | Bg::Space => {
                let name = if f.bg == Bg::Map { "LEVEL80.CK1" } else { "LEVEL81.CK1" };
                match self.finale_level(name) {
                    Some(level) => {
                        let frame = ((self.tics >> 4) & 3) as usize;
                        let Game { graphics, framebuffer, tileinfo, anim_start, .. } = self;
                        if let Some(graphics) = graphics.as_ref() {
                            let tiles = Tiles { graphics, info: tileinfo, anim_start, frame };
                            tiles.draw_level(&mut framebuffer[..], crate::WIDTH, &level, f.cam.0, f.cam.1);
                        }
                    }
                    None => self.framebuffer.fill(0),
                }
            }
            Bg::Picture => {
                if self.finale_picture.is_none() {
                    self.finale_picture = self.file("FINALE.CK1").ok().and_then(decode_picture);
                }
                match self.finale_picture.as_ref() {
                    Some(p) if p.len() == FRAME => self.framebuffer.copy_from_slice(p),
                    _ => self.framebuffer.fill(0),
                }
            }
        }
        let Some(g) = self.graphics.as_ref() else { return };
        let fb = &mut self.framebuffer[..];
        let (cx, cy) = f.cam;
        if f.keen {
            if let Some(s) = g.sprites.get(spr::MAPKEENL1 as usize) {
                blit_sprite(fb, s, 208 - cx, 624 - cy);
            }
        }
        if let Some(n) = f.ship_sprite {
            if let Some(s) = g.sprites.get(n as usize) {
                blit_sprite(fb, s, f.ship.0 - cx, f.ship.1 - cy);
            }
            if let Some(s) = f.above.and_then(|a| g.sprites.get(a as usize)) {
                blit_sprite(fb, s, f.ship.0 + 6 - cx, f.ship.1 - 14 - cy);
            }
        }
        let mut c = Canvas { fb, g, shift: 0 };
        for item in &f.items {
            match item {
                Item::Frame(a, b, cc, d) => c.frame(*a, *b, *cc, *d),
                Item::Text { col, row, bytes, shown } => {
                    c.print(*col, *col, *row, &bytes[..*shown], false);
                }
                Item::Black(a, b, cc, d) => {
                    let (x0, x1) = (c.col_x(*a), c.col_x(*cc + 1));
                    for y in (b * 8).max(0)..((d + 1) * 8).min(200) {
                        for x in x0.max(0)..x1.min(WIDTH as i32) {
                            c.fb[y as usize * WIDTH + x as usize] = 0;
                        }
                    }
                }
                Item::Bitmap(n) => c.bitmap(14, 0, *n),
            }
        }
        screens::fade(&mut self.framebuffer[..], f.level);
    }
}
