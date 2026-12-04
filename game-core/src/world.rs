//! The simulation inside a level and on the world map, modelled on KEEN1.EXE.
//!
//! Everything follows the original's object model (see `docs/keen1-re-notes.md`):
//!
//! - Positions are 32-bit integers in 1/256 pixel ("units"); a 16 px tile is
//!   `0x1000`. An object's position is its sprite's top-left corner and its
//!   collision box comes from the sprite table, per sprite.
//! - Velocities are units per PIT tic (145.65 Hz). One game frame is 6 tics
//!   (24.27 frames/s), and the integrators reproduce the original's quirk of
//!   adding the intermediate velocities of a frame's sub-steps.
//! - Objects live in a table (Keen is index 0). Each has a type, a think state
//!   run once per frame and a contact handler called when its box overlaps
//!   another's. Objects sleep or are deleted far from the screen.
//! - Keen's tile handler, the keycard doors, ice cannons, the falling block of
//!   level 16 and the Vorticon border flash run after the objects.
//!
//! The world mutates the level (pickups, doors) and the player's inventory,
//! and reports sounds, points and the level result to the caller.

use crate::formats::{Graphics, Level, TileInfo};
use crate::input;

/// One 16 px tile in position units.
pub const TILE_U: i32 = 0x1000;
/// PIT tics per game frame on any machine fast enough to render in time.
pub const FRAME_TICS: i32 = 6;
/// Info-plane value of Keen's start position.
const OBJECT_KEEN_START: u16 = 255;
/// The tile written over collected items and opened doors.
pub const BLANK_TILE: u16 = 0x8f;

/// Object types, as stored in the original's object table.
pub mod kind {
    pub const KEEN: u8 = 1;
    pub const YORP: u8 = 2;
    pub const GARG: u8 = 3;
    pub const VORTICON: u8 = 4;
    pub const BUTLER: u8 = 5;
    pub const TANK: u8 = 6;
    pub const CHAIN: u8 = 8;
    pub const KEEN_SHOT: u8 = 0xa;
    pub const TANK_SHOT: u8 = 0xb;
    pub const FRAGMENT: u8 = 0xc;
    pub const NEW_SPLASH: u8 = 0xd;
    /// Dying creatures, corpses and splashes: harmless.
    pub const INERT: u8 = 0xe;
    pub const ICE_CHUNK: u8 = 0xf;
}

/// Sprite numbers (indices into the sprite table).
pub mod spr {
    pub const KEEN_WALK_R: u16 = 0x00;
    pub const KEEN_WALK_L: u16 = 0x04;
    pub const KEEN_JUMP_R: i32 = 0x08;
    pub const KEEN_JUMP_L: i32 = 0x0e;
    pub const KEEN_JUMP_R6: u16 = 0x0d;
    pub const KEEN_JUMP_L6: u16 = 0x13;
    pub const KEEN_SHOOT_R: u16 = 0x14;
    pub const KEEN_SHOOT_L: u16 = 0x15;
    pub const KEEN_DEAD: u16 = 0x16;
    pub const KEEN_POGO_R: i32 = 0x18;
    pub const KEEN_POGO_L: i32 = 0x1a;
    pub const KEEN_ICE: u16 = 0x1c;
    pub const KEEN_MELT: u16 = 0x1f;
    pub const MAP_RIGHT: u16 = 0x20;
    pub const MAP_DOWN: u16 = 0x24;
    pub const MAP_LEFT: u16 = 0x28;
    pub const MAP_UP: u16 = 0x2c;
    pub const YORP_STAND: u16 = 0x30;
    pub const YORP_RIGHT: u16 = 0x34;
    pub const YORP_LEFT: u16 = 0x36;
    pub const YORP_STUN: u16 = 0x38;
    pub const YORP_CORPSE: u16 = 0x3a;
    pub const GARG_STAND: u16 = 0x3c;
    pub const GARG_RIGHT: u16 = 0x40;
    pub const GARG_LEFT: u16 = 0x42;
    pub const GARG_CORPSE: u16 = 0x44;
    pub const VORT_LEFT: u16 = 0x46;
    pub const VORT_RIGHT: u16 = 0x4a;
    pub const VORT_STAND: u16 = 0x4e;
    pub const VORT_JUMP_L: u16 = 0x50;
    pub const VORT_JUMP_R: u16 = 0x51;
    pub const VORT_DIE: u16 = 0x52;
    pub const BUTLER_A: u16 = 0x58;
    pub const BUTLER_B: u16 = 0x5c;
    pub const BUTLER_STAND: u16 = 0x60;
    pub const TANK_A: u16 = 0x62;
    pub const TANK_B: u16 = 0x66;
    pub const TANK_STAND: u16 = 0x6a;
    pub const KEEN_SHOT: u16 = 0x6c;
    pub const TANK_SHOT: u16 = 0x6d;
    pub const SPLASH_R: u16 = 0x6e;
    pub const SPLASH_L: u16 = 0x6f;
    pub const ICE_SHOT: u16 = 0x70;
    pub const ICE_CHUNK: u16 = 0x71;
    pub const CHAIN: u16 = 0x72;
}

/// A think state (the original's think function pointer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Think {
    None,
    /// Remove the object on its next think.
    Delete,
    KeenWalk,
    KeenWindup,
    KeenAir,
    KeenPogoAir,
    KeenPogoGround,
    KeenShoot,
    KeenFrozen,
    KeenDying,
    KeenExit,
    YorpWalk,
    YorpLook,
    YorpStun,
    GargLook,
    GargWalk,
    VortWalk,
    VortJump,
    VortLook,
    ButlerWalk,
    ButlerTurn,
    TankFall,
    TankWalk,
    TankTurn,
    TankFire,
    ShotFly,
    Splash,
    DeathSequence,
    Corpse,
    IceFly,
    Fragment,
}

/// A contact handler, called as `contact(this, other)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    None,
    Keen,
    Yorp,
    Garg,
    Vorticon,
    KeenShot,
    TankShot,
    IceChunk,
    Chain,
}

/// One entry of the object table.
#[derive(Clone, Debug)]
pub struct Obj {
    pub kind: u8,
    pub active: bool,
    pub awake: bool,
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
    pub sprite: u16,
    pub think: Think,
    contact: Contact,
    /// Collision box (inclusive): left, top, right, bottom.
    bbox: [i32; 4],
    /// This frame's displacement.
    dx: i32,
    dy: i32,
    /// State timer in tics.
    timer: i32,
    /// Auxiliary fields: jump power / saved velocity / "fired" flag / death
    /// frames left, and a second saved velocity.
    aux: i32,
    aux2: i32,
    /// Keen's jump/pogo base sprite.
    base: i32,
    /// Vorticon hit points.
    hp: i32,
}

impl Obj {
    fn new(kind: u8, x: i32, y: i32, sprite: u16, think: Think, contact: Contact) -> Obj {
        Obj {
            kind,
            active: true,
            awake: true,
            x,
            y,
            vx: 0,
            vy: 0,
            sprite,
            think,
            contact,
            bbox: [0; 4],
            dx: 0,
            dy: 0,
            timer: 0,
            aux: 0,
            aux2: 0,
            base: 0,
            hp: 0,
        }
    }

    /// The collision box, inclusive, in units.
    pub fn bbox(&self) -> [i32; 4] {
        self.bbox
    }
}

/// The player's possessions, owned by the game and lent to the world.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub ammo: u32,
    pub pogo: bool,
    pub keys: [bool; 4],
    /// Ship parts by pickup behaviour 11..=14.
    pub parts: [bool; 4],
}

/// How a level ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelResult {
    Died,
    Done,
    /// Level 13's teleporter: back to the map, the level not finished.
    Teleport,
}

/// What happened during one frame.
#[derive(Debug, Default)]
pub struct Events {
    /// Sounds started this frame, in order (by SOUNDS.CK1 name).
    pub sounds: Vec<&'static str>,
    /// Points scored, one entry per item.
    pub points: Vec<u32>,
    /// Set when the level is over.
    pub result: Option<LevelResult>,
    /// Keen touched a Yorp statue: show the level's message.
    pub statue: bool,
    /// On the map: the info value under Keen when a button was held.
    pub map_code: Option<u16>,
    /// Keen fell out of the level: hold the game until the sound ends.
    pub wait_for_sound: bool,
}

/// The original's two random generators: a 256-byte table read in sequence
/// (`FUN_be70`) and an additive lagged-Fibonacci generator (`FUN_bdfe`).
#[derive(Clone, Debug)]
pub struct Rng {
    table: [u8; 256],
    index: u8,
    fib: [u16; 18],
    i: usize,
    j: usize,
}

impl Rng {
    /// The 256-byte table starts with these bytes in KEEN1.EXE.
    const SIGNATURE: [u8; 8] = [0, 8, 109, 220, 222, 241, 149, 107];

    /// Find the table in the unpacked executable; a fixed stand-in otherwise.
    pub fn from_image(image: &[u8]) -> Rng {
        let mut table = [0u8; 256];
        match image.windows(8).position(|w| w == Self::SIGNATURE) {
            Some(at) if at + 256 <= image.len() => table.copy_from_slice(&image[at..at + 256]),
            _ => {
                for (k, b) in table.iter_mut().enumerate() {
                    *b = (k as u32 * 167 + 13) as u8;
                }
            }
        }
        Rng::with_table(table)
    }

    pub fn with_table(table: [u8; 256]) -> Rng {
        let mut fib = [0u16; 18];
        let init = [1, 1, 2, 3, 5, 8, 13, 21, 54, 75, 129, 204, 323, 527, 850, 1377, 2227];
        fib[1..].copy_from_slice(&init);
        // The original seeds from the clock and draws once; use a fixed seed so
        // the simulation stays deterministic.
        let mut rng = Rng { table, index: 0, fib, i: 17, j: 5 };
        rng.upto(1);
        rng
    }

    /// Load the original's generator state: the table index (`DS:4ecb`),
    /// the 18 words at `DS:4fd1` and the two word indices (`DS:4fcd/4fcf`,
    /// byte offsets / 2). Used to replay recordings of the original.
    pub fn set_state(&mut self, index: u8, fib: [u16; 18], i: usize, j: usize) {
        self.index = index;
        self.fib = fib;
        self.i = i.clamp(1, 17);
        self.j = j.clamp(1, 17);
    }

    /// `FUN_be70`: the next byte of the table.
    pub fn rnd(&mut self) -> i32 {
        self.index = self.index.wrapping_add(1);
        self.table[self.index as usize] as i32
    }

    /// `FUN_bdfe`: a value in 0..=n (folded, not uniform).
    pub fn upto(&mut self, n: i32) -> i32 {
        let bits = 32 - (n.max(1) as u32).leading_zeros();
        let mask = ((1u32 << bits) - 1) as u16;
        let (i, j) = (self.i, self.j);
        self.fib[i] = self.fib[i].wrapping_add(self.fib[j]).wrapping_add(1);
        self.fib[0] = self.fib[0].wrapping_add(self.fib[i]);
        self.i = if i == 1 { 17 } else { i - 1 };
        self.j = if j == 1 { 17 } else { j - 1 };
        let mut r = (self.fib[0] & mask) as i32;
        if r > n {
            r >>= 1;
        }
        r
    }
}

/// Level or world map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldKind {
    Level,
    Map,
}

/// A running tile effect.
#[derive(Clone, Debug)]
enum Effect {
    /// An opened keycard door sliding down behind the floor.
    Door { x: i32, y: i32, timer: i32, tile: u16, below2: u16, below3: u16 },
    /// An ice cannon (info codes 6..=9).
    Cannon { x: i32, y: i32, dir: u8, last: u32 },
    /// Level 16's falling block, dropped by shooting the chain.
    Block { cx: i32, y: i32, last: u32, steps: u8 },
    /// The screen border flashing after a Vorticon dies.
    Flash { t: i32 },
}

/// The joystick-style input of one frame: a direction and two buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Buttons {
    /// 0 north, 1 north-east, ... 7 north-west, 8 none.
    dir: u8,
    b1: bool,
    b2: bool,
}

impl Buttons {
    /// Button 1 jumps, button 2 is the pogo; FIRE presses both.
    fn from_input(bits: u32) -> Buttons {
        let up = bits & input::UP != 0;
        let down = bits & input::DOWN != 0;
        let left = bits & input::LEFT != 0;
        let right = bits & input::RIGHT != 0;
        let v = match (up, down) {
            (true, false) => -1,
            (false, true) => 1,
            _ => 0,
        };
        let h = match (left, right) {
            (true, false) => -1,
            (false, true) => 1,
            _ => 0,
        };
        let dir = match (h, v) {
            (0, -1) => 0,
            (1, -1) => 1,
            (1, 0) => 2,
            (1, 1) => 3,
            (0, 1) => 4,
            (-1, 1) => 5,
            (-1, 0) => 6,
            (-1, -1) => 7,
            _ => 8,
        };
        let fire = bits & input::FIRE != 0;
        Buttons {
            dir,
            b1: fire || bits & input::JUMP != 0,
            b2: fire || bits & input::POGO != 0,
        }
    }

    fn rightish(self) -> bool {
        matches!(self.dir, 1..=3)
    }

    fn leftish(self) -> bool {
        matches!(self.dir, 5..=7)
    }
}

/// Everything a think needs besides the object itself.
struct Frame<'a> {
    level: &'a mut Level,
    info: &'a [TileInfo],
    inv: &'a mut Inventory,
    rng: &'a mut Rng,
    ev: &'a mut Events,
    tics: i32,
    now: Buttons,
    prev: Buttons,
}

/// Tile number at a cell; zero outside the map.
fn tile_at(level: &Level, x: i32, y: i32) -> u16 {
    if x < 0 || y < 0 || x >= level.width as i32 || y >= level.height as i32 {
        return 0;
    }
    level.tiles[y as usize * level.width + x as usize]
}

fn info_of(info: &[TileInfo], tile: u16) -> TileInfo {
    info.get(tile as usize).copied().unwrap_or_default()
}

fn object_at(level: &Level, x: i32, y: i32) -> u16 {
    if x < 0 || y < 0 || x >= level.width as i32 || y >= level.height as i32 {
        return 0;
    }
    level.objects[y as usize * level.width + x as usize]
}

// --- the integrators (KEEN1.EXE FUN_2c0e, 2c53, 2c9e, 2ce1) ----------------

/// Accelerate x by `a` per tic, |vx| <= 120, adding the intermediate
/// velocities of all but the last tic to this frame's dx.
fn accel_x(o: &mut Obj, a: i32, tics: i32) {
    for i in 1..=tics {
        o.vx = (o.vx + a).clamp(-0x78, 0x78);
        if i != tics {
            o.dx += o.vx;
        }
    }
}

fn accel_y(o: &mut Obj, limit: i32, a: i32, tics: i32) {
    for i in 1..=tics {
        o.vy = (o.vy + a).clamp(-limit, limit);
        if i != tics {
            o.dy += o.vy;
        }
    }
}

fn gravity(o: &mut Obj, tics: i32) {
    for i in 1..=tics {
        o.vy = (o.vy + 3).clamp(-400, 200);
        if i != tics {
            o.dy += o.vy;
        }
    }
}

/// Collision bits from [`clip`].
const HIT_LEFT: u8 = 1;
const LANDED: u8 = 2;
const HIT_RIGHT: u8 = 4;
const HIT_CEILING: u8 = 8;

/// Add the velocity for the frame, then clip against the tiles.
fn integrate(o: &mut Obj, level: &Level, info: &[TileInfo], tics: i32) -> u8 {
    o.dx += o.vx * tics;
    o.dy += o.vy * tics;
    clip(o, level, info, false)
}

type Edge = fn(&TileInfo) -> u16;

/// `FUN_2d0b`: move the box by (dx, dy), vertically first, testing only the
/// row or column the moving edge enters. Tiles with only a top edge are thus
/// one-way platforms. `gates` makes info cells with bit 15 solid (world map).
fn clip(o: &mut Obj, level: &Level, info: &[TileInfo], gates: bool) -> u8 {
    let solid = |x: i32, y: i32, edge: Edge| {
        edge(&info_of(info, tile_at(level, x, y))) != 0 || (gates && object_at(level, x, y) & 0x8000 != 0)
    };
    let top_e: Edge = |t| t.top;
    let bottom_e: Edge = |t| t.bottom;
    let left_e: Edge = |t| t.left;
    let right_e: Edge = |t| t.right;
    o.dx = o.dx.clamp(-0xf00, 0xf00);
    o.dy = o.dy.clamp(-0xf00, 0xf00);
    let [left, mut top, right, mut bottom] = o.bbox;
    let mut result = 0;
    top += o.dy;
    bottom += o.dy;
    if o.dy > 0 && bottom >> 12 != (bottom - o.dy) >> 12 {
        if (left >> 12..=right >> 12).any(|c| solid(c, bottom >> 12, top_e)) {
            o.vy = 0;
            let d = (bottom + 1) & 0xfff;
            o.dy -= d;
            top -= d;
            bottom -= d;
            result |= LANDED;
        }
    } else if o.dy < 0 && top >> 12 != (top - o.dy) >> 12 && (left >> 12..=right >> 12).any(|c| solid(c, top >> 12, bottom_e)) {
        o.vy = 0;
        let d = 0x1000 - (top & 0xfff);
        o.dy += d;
        top += d;
        bottom += d;
        result |= HIT_CEILING;
    }
    let (l, r) = (left + o.dx, right + o.dx);
    if o.dx > 0 && r >> 12 != (r - o.dx) >> 12 {
        if (top >> 12..=bottom >> 12).any(|row| solid(r >> 12, row, left_e)) {
            o.vx = 0;
            o.dx -= (r + 1) & 0xfff;
            return result | HIT_RIGHT;
        }
    } else if o.dx < 0 && l >> 12 != (l - o.dx) >> 12 && (top >> 12..=bottom >> 12).any(|row| solid(l >> 12, row, right_e)) {
        o.vx = 0;
        o.dx += 0x1000 - (l & 0xfff);
        return result | HIT_LEFT;
    }
    result
}

/// The level or world map simulation.
#[derive(Clone)]
pub struct World {
    pub kind: WorldKind,
    objs: Vec<Obj>,
    effects: Vec<Effect>,
    /// Per-sprite collision boxes in units: left, top, right, bottom.
    hitboxes: Vec<[i32; 4]>,
    /// The global PIT tic counter (drives every animation).
    pub tic: u32,
    /// Camera (scroll) position in units.
    pub scroll_x: i32,
    pub scroll_y: i32,
    /// Keen's facing: the sign of his last non-zero x velocity.
    facing: i32,
    prev: Buttons,
    level_no: u8,
    width: i32,
    height: i32,
    /// Tiles drawn over the sprites this frame: (tile, x px, y px) in the level.
    overlays: Vec<(u16, i32, i32)>,
    /// Keen fell out of the level; he dies once the sound has played.
    fall_pending: bool,
    /// God mode (the G+O+D cheat): no deaths, no collision on the map.
    pub god: bool,
    /// Extra tiles on each side of the screen in which creatures wake up and
    /// stay awake, for a widescreen view. 0 is the original (KEEN1.EXE).
    pub view_margin: i32,
}

impl World {
    fn hitboxes(graphics: &Graphics) -> Vec<[i32; 4]> {
        graphics.sprites.iter().map(|s| s.hitbox.map(|v| (v * 256.0) as i32)).collect()
    }

    fn blank(kind: WorldKind, level: &Level, graphics: &Graphics, level_no: u8, tic: u32) -> World {
        World {
            kind,
            objs: Vec::new(),
            effects: Vec::new(),
            hitboxes: Self::hitboxes(graphics),
            tic,
            scroll_x: 0,
            scroll_y: 0,
            facing: 1,
            prev: Buttons { dir: 8, b1: true, b2: true },
            level_no,
            width: level.width as i32,
            height: level.height as i32,
            overlays: Vec::new(),
            fall_pending: false,
            god: false,
            view_margin: 0,
        }
    }

    /// Start level `level_no`. `keen_prev` is where Keen's object was before
    /// (his map position): creatures placed above or left of his start see
    /// that position when choosing a direction, as in the original. `tic` is
    /// the game's running tic counter.
    pub fn new_level(level: &Level, graphics: &Graphics, level_no: u8, keen_prev: (i32, i32), tic: u32) -> World {
        let mut w = World::blank(WorldKind::Level, level, graphics, level_no, tic);
        let keen = Obj::new(kind::KEEN, keen_prev.0, keen_prev.1, spr::KEEN_WALK_R, Think::KeenWalk, Contact::Keen);
        w.objs.push(keen);
        for ty in 0..level.height {
            for tx in 0..level.width {
                let code = level.objects[ty * level.width + tx];
                let (x, y) = ((tx as i32) << 12, (ty as i32) << 12);
                let kx = w.objs[0].x;
                match code {
                    1 => {
                        let mut o = Obj::new(kind::YORP, x, y + 0x800, spr::YORP_STAND, Think::YorpWalk, Contact::Yorp);
                        o.vx = if x >= kx { -0x3c } else { 0x3c };
                        w.spawn(o);
                    }
                    2 => {
                        let o = Obj::new(kind::GARG, x, y, spr::GARG_STAND, Think::GargLook, Contact::Garg);
                        w.spawn(o);
                    }
                    3 => {
                        let mut o = Obj::new(kind::VORTICON, x, y, spr::VORT_STAND, Think::VortWalk, Contact::Vorticon);
                        o.hp = if level_no == 16 { 0x68 } else { 3 };
                        o.vx = if x <= kx { 0x5a } else { -0x5a };
                        w.spawn(o);
                    }
                    4 => {
                        let mut o = Obj::new(kind::BUTLER, x, y, spr::BUTLER_STAND, Think::ButlerWalk, Contact::None);
                        o.vx = if x < kx { -0x5a } else { 0x5a };
                        w.spawn(o);
                    }
                    5 => {
                        let mut o = Obj::new(kind::TANK, x, y + 0x800, spr::TANK_STAND, Think::TankFall, Contact::None);
                        o.vx = if x < kx { -0x5a } else { 0x5a };
                        w.spawn(o);
                    }
                    6..=9 => w.effects.push(Effect::Cannon { x: tx as i32, y: ty as i32, dir: (code - 6) as u8, last: tic >> 7 }),
                    10 => {
                        let o = Obj::new(kind::CHAIN, x, y, spr::CHAIN, Think::None, Contact::Chain);
                        w.spawn(o);
                    }
                    OBJECT_KEEN_START => {
                        w.objs[0].x = x;
                        w.objs[0].y = y + 0x800;
                    }
                    _ => {}
                }
            }
        }
        // The camera starts with Keen 160 px from the left and 80 px from the top.
        let (kx, ky) = (w.objs[0].x, w.objs[0].y);
        w.scroll_x = kx - 0xa000;
        w.scroll_y = ky - 0x5000;
        w.clamp_scroll();
        w.update_box(0);
        w
    }

    /// Open the world map. Keen starts on the start marker unless `resume`
    /// gives his position and the camera (units).
    pub fn new_map(level: &Level, graphics: &Graphics, tic: u32, resume: Option<(i32, i32, i32, i32)>) -> World {
        let mut w = World::blank(WorldKind::Map, level, graphics, 0, tic);
        let start = level
            .objects
            .iter()
            .position(|&v| v == OBJECT_KEEN_START)
            .map(|i| (((i % level.width) as i32) << 12, ((i / level.width) as i32) << 12))
            .unwrap_or((2 << 12, 2 << 12));
        let mut keen = Obj::new(kind::KEEN, start.0, start.1, spr::MAP_DOWN, Think::None, Contact::None);
        keen.base = spr::MAP_DOWN as i32;
        w.objs.push(keen);
        // FUN_7cb6: the map camera starts 144 px left of and 48 px above Keen.
        w.scroll_x = start.0 - 0x9000;
        w.scroll_y = start.1 - 0x3000;
        w.clamp_scroll();
        if let Some((x, y, cx, cy)) = resume {
            w.objs[0].x = x;
            w.objs[0].y = y;
            w.scroll_x = cx;
            w.scroll_y = cy;
        }
        w.update_box(0);
        w
    }

    /// Put a new object in the first free slot after Keen.
    fn spawn(&mut self, o: Obj) -> usize {
        let i = match self.objs.iter().skip(1).position(|s| !s.active) {
            Some(p) => p + 1,
            None => {
                self.objs.push(o.clone());
                self.objs.len() - 1
            }
        };
        self.objs[i] = o;
        self.update_box(i);
        i
    }

    /// Keen's jump/pogo base sprite. The original keeps it in Keen's object
    /// entry, which nothing resets between levels (only jumps and the pogo
    /// write it), so a level starts with the base left from earlier ones.
    pub fn keen_base(&self) -> i32 {
        self.objs[0].base
    }

    pub fn set_keen_base(&mut self, base: i32) {
        self.objs[0].base = base;
    }

    fn hitbox(&self, sprite: u16) -> [i32; 4] {
        self.hitboxes.get(sprite as usize).copied().unwrap_or([0; 4])
    }

    fn update_box(&mut self, i: usize) {
        let mut o = std::mem::replace(&mut self.objs[i], Obj::new(0, 0, 0, 0, Think::None, Contact::None));
        self.set_box(&mut o);
        self.objs[i] = o;
    }

    fn set_box(&self, o: &mut Obj) {
        let h = self.hitbox(o.sprite);
        o.bbox = [o.x + h[0], o.y + h[1], o.x + h[2], o.y + h[3]];
    }

    fn clamp_scroll(&mut self) {
        let max_x = (self.width - 22) << 12;
        let max_y = ((self.height - 15) << 12) + 0x800;
        self.scroll_x = self.scroll_x.min(max_x).max(0x2000);
        self.scroll_y = self.scroll_y.min(max_y).max(0x2000);
    }

    /// Keen's object.
    pub fn keen(&self) -> &Obj {
        &self.objs[0]
    }

    /// Every object, Keen first.
    pub fn objects(&self) -> &[Obj] {
        &self.objs
    }

    /// The camera's top-left corner in pixels.
    pub fn camera(&self) -> (i32, i32) {
        (self.scroll_x >> 8, self.scroll_y >> 8)
    }

    /// Sprites to draw, in the original's order (the last object first, Keen
    /// on top): (sprite number, x px, y px) in level pixels.
    pub fn draw_list(&self) -> Vec<(u16, i32, i32)> {
        self.draw_list_slots().into_iter().map(|(_, s, x, y)| (s, x, y)).collect()
    }

    /// [`World::draw_list`] with each sprite's object slot, so a renderer can
    /// match objects between two frames (smooth motion).
    pub fn draw_list_slots(&self) -> Vec<(usize, u16, i32, i32)> {
        let n = self.objs.len();
        self.objs
            .iter()
            .rev()
            .enumerate()
            .filter(|(_, o)| o.active && o.awake)
            .map(|(i, o)| (n - 1 - i, o.sprite, o.x >> 8, o.y >> 8))
            .collect()
    }

    /// Tiles drawn over the sprites this frame (sliding doors, the exit door).
    pub fn overlays(&self) -> &[(u16, i32, i32)] {
        &self.overlays
    }

    /// The screen border colour, while a Vorticon's death flash runs.
    pub fn border(&self) -> Option<u8> {
        self.effects.iter().find_map(|e| match e {
            Effect::Flash { .. } => Some(if (self.tic >> 6) & 1 != 0 { 14 } else { 3 }),
            _ => None,
        })
    }

    /// Put Keen at (x, y) and the camera at (cx, cy), all in units, without
    /// clamping the camera (map teleporters do this).
    pub fn place_keen(&mut self, x: i32, y: i32, cx: i32, cy: i32) {
        self.objs[0].x = x;
        self.objs[0].y = y;
        self.scroll_x = cx;
        self.scroll_y = cy;
        self.update_box(0);
    }

    /// Whether Keen is in his death sequence.
    pub fn is_dying(&self) -> bool {
        self.objs[0].think == Think::KeenDying
    }

    /// Advance one game frame (6 tics).
    pub fn step(&mut self, input_bits: u32, level: &mut Level, info: &[TileInfo], inv: &mut Inventory, rng: &mut Rng) -> Events {
        self.step_tics(input_bits, FRAME_TICS, level, info, inv, rng)
    }

    /// One frame lasting `tics` (the original measures it, up to 15; on any
    /// fast machine it is 6). Used to replay recordings of the original.
    pub fn step_tics(
        &mut self,
        input_bits: u32,
        tics: i32,
        level: &mut Level,
        info: &[TileInfo],
        inv: &mut Inventory,
        rng: &mut Rng,
    ) -> Events {
        let mut ev = Events::default();
        self.tic = self.tic.wrapping_add(tics as u32);
        let now = Buttons::from_input(input_bits);
        let prev = self.prev;
        self.overlays.clear();
        {
            let mut f = Frame { level, info, inv, rng, ev: &mut ev, tics, now, prev };
            match self.kind {
                WorldKind::Map => self.map_frame(&mut f),
                WorldKind::Level => self.level_frame(&mut f),
            }
        }
        self.prev = now;
        ev
    }

    // --- the level loop (FUN_4bfb) -------------------------------------------

    fn level_frame(&mut self, f: &mut Frame) {
        if self.fall_pending {
            // FUN_433a: after PLUMMETSND, Keen dies where he is.
            self.fall_pending = false;
            self.objs[0].think = Think::KeenWalk;
            let god = std::mem::replace(&mut self.god, false);
            self.kill_keen(f);
            self.god = god;
        }
        let (sx, sy) = (self.scroll_x >> 12, self.scroll_y >> 12);
        let mut i = 0;
        while i < self.objs.len() {
            if !self.objs[i].active {
                i += 1;
                continue;
            }
            let o = &self.objs[i];
            let (tx, ty) = (o.x >> 12, o.y >> 12);
            if !o.awake {
                let m = self.view_margin;
                if tx > sx - 2 - m && tx < sx + 0x17 + m && ty > sy - 2 && ty < sy + 0xc {
                    self.objs[i].awake = true;
                } else {
                    i += 1;
                    continue;
                }
            } else if i != 0 && self.cull(i, sx, sy) {
                i += 1;
                continue;
            }
            self.update_box(i);
            let mut o = self.objs[i].clone();
            o.dx = 0;
            o.dy = 0;
            self.think(&mut o, f);
            o.x += o.dx;
            o.y += o.dy;
            self.set_box(&mut o);
            self.objs[i] = o;
            i += 1;
        }
        self.level_camera();
        self.contacts(f);
        if self.objs[0].active && !matches!(self.objs[0].think, Think::KeenDying | Think::KeenExit) {
            self.keen_tiles(f);
        }
        self.run_effects(f);
        if !self.objs[0].active && f.ev.result.is_none() {
            f.ev.result = Some(LevelResult::Died);
        }
    }

    /// `FUN_3312`: objects outside the level are deleted; far from the screen,
    /// creatures fall asleep and shots, corpses and debris are deleted.
    /// Returns true if the object should skip this frame.
    fn cull(&mut self, i: usize, sx: i32, sy: i32) -> bool {
        let (w, h, m) = (self.width, self.height, self.view_margin);
        let o = &mut self.objs[i];
        if o.x > (w - 2) << 12 || o.x < 0 || o.y > h << 12 {
            o.active = false;
            return true;
        }
        if o.y < 0 {
            o.y = 0;
        }
        let (tx, ty) = (o.x >> 12, o.y >> 12);
        if tx < sx - 8 - m || tx > sx + 0x1c + m || ty < sy - 8 || ty > sy + 0x12 {
            if o.kind < 9 {
                o.awake = false;
            } else {
                o.active = false;
            }
            return true;
        }
        false
    }

    /// `FUN_3494`: the camera follows Keen's movement outside a dead zone.
    fn level_camera(&mut self) {
        let k = &self.objs[0];
        if matches!(k.think, Think::KeenDying | Think::KeenExit) || !k.active {
            return;
        }
        let (x, y, dx, dy) = (k.x, k.y, k.dx, k.dy);
        if (dx > 0 && x - self.scroll_x > 0xb000) || (dx < 0 && x - self.scroll_x < 0x9000) {
            self.scroll_x += dx;
        }
        if (dy > 0 && y - self.scroll_y > 0x7000) || (dy < 0 && y - self.scroll_y < 0x3000) {
            self.scroll_y += dy;
        }
        self.clamp_scroll();
    }

    fn contacts(&mut self, f: &mut Frame) {
        let n = self.objs.len();
        for i in 0..n {
            for j in i + 1..n {
                let (a, b) = (&self.objs[i], &self.objs[j]);
                if !(a.active && a.awake && b.active && b.awake) {
                    continue;
                }
                let (p, q) = (a.bbox, b.bbox);
                if p[0] <= q[2] && p[2] >= q[0] && p[1] <= q[3] && p[3] >= q[1] {
                    self.contact(i, j, f);
                    self.contact(j, i, f);
                }
            }
        }
    }

    fn kill_keen(&mut self, f: &mut Frame) {
        if self.god || self.objs[0].think == Think::KeenDying {
            return;
        }
        let k = &mut self.objs[0];
        k.think = Think::KeenDying;
        k.contact = Contact::None;
        k.y += 0x800;
        k.vx = 0;
        k.vy = 0;
        k.timer = 0;
        k.sprite = spr::KEEN_DEAD;
        f.ev.sounds.push("KEENDIESND");
    }

    fn splash(o: &mut Obj, rng: &mut Rng) {
        o.think = Think::Splash;
        o.contact = Contact::None;
        o.timer = 0;
        o.sprite = if rng.rnd() > 0x80 { spr::SPLASH_R } else { spr::SPLASH_L };
    }

    fn start_death(o: &mut Obj, frames: i32, sprite: u16) {
        o.timer = 0;
        o.aux = frames;
        o.sprite = sprite;
        o.think = Think::DeathSequence;
        o.contact = Contact::None;
    }

    /// Run `objs[me]`'s contact handler against `objs[other]`.
    fn contact(&mut self, me: usize, other: usize, f: &mut Frame) {
        let other_kind = self.objs[other].kind;
        match self.objs[me].contact {
            Contact::None => {}
            Contact::Keen => self.keen_contact(other, f),
            Contact::Yorp | Contact::Garg => {
                if other_kind == kind::KEEN_SHOT || other_kind == kind::TANK_SHOT {
                    let yorp = self.objs[me].contact == Contact::Yorp;
                    let o = &mut self.objs[me];
                    Self::start_death(o, 2, if yorp { spr::YORP_CORPSE } else { spr::GARG_CORPSE });
                    o.vy = -0x50;
                    f.ev.sounds.push(if yorp { "YORPSCREAM" } else { "GARGSCREAM" });
                }
            }
            Contact::Vorticon => {
                if other_kind == kind::KEEN_SHOT || other_kind == kind::TANK_SHOT {
                    let o = &mut self.objs[me];
                    let hp = o.hp;
                    o.hp -= 1;
                    if hp == 0 {
                        Self::start_death(o, 6, spr::VORT_DIE);
                        f.ev.sounds.push("vortscream");
                        self.effects.push(Effect::Flash { t: 0 });
                    }
                }
            }
            Contact::KeenShot => {
                if other_kind != kind::KEEN && other_kind != kind::INERT {
                    Self::splash(&mut self.objs[me], f.rng);
                    f.ev.sounds.push("SHOTHIT");
                }
            }
            Contact::TankShot => {
                if other_kind != kind::TANK && other_kind != kind::INERT {
                    Self::splash(&mut self.objs[me], f.rng);
                    f.ev.sounds.push("SHOTHIT");
                }
            }
            Contact::IceChunk => {
                if other_kind == kind::KEEN {
                    self.objs[me].think = Think::Delete;
                }
            }
            Contact::Chain => {
                if other_kind == kind::KEEN_SHOT {
                    let (cx, cy) = (self.objs[me].x >> 12, self.objs[me].y >> 12);
                    Self::splash(&mut self.objs[me], f.rng);
                    self.effects.push(Effect::Block { cx, y: cy + 1, last: self.tic >> 5, steps: 0 });
                    if let Some(v) = self.objs.iter_mut().rev().find(|o| o.active && o.kind == kind::VORTICON) {
                        Self::start_death(v, 6, spr::VORT_DIE);
                        f.ev.sounds.push("vortscream");
                    }
                }
            }
        }
    }

    /// `FUN_464b`: Keen touching another object.
    fn keen_contact(&mut self, other: usize, f: &mut Frame) {
        let o = self.objs[other].clone();
        match o.kind {
            kind::YORP => {
                if o.think == Think::YorpStun {
                    return;
                }
                let k = &mut self.objs[0];
                if k.vy > 0 && k.y + 0x800 <= o.y {
                    k.vy = 0;
                    if matches!(k.think, Think::KeenAir) {
                        k.think = Think::KeenWalk;
                    }
                    let y = &mut self.objs[other];
                    y.think = Think::YorpStun;
                    y.timer = 0;
                    f.ev.sounds.push("YORPBOPSND");
                } else {
                    k.vy = 0;
                    k.vx = if o.vx > 0 { 0xf0 } else { -0xf0 };
                    f.ev.sounds.push("YORPBUMPSND");
                }
            }
            kind::GARG | kind::VORTICON => self.kill_keen(f),
            kind::TANK_SHOT => {
                if self.objs[0].think == Think::KeenFrozen {
                    self.objs[0].timer = 0;
                } else {
                    self.kill_keen(f);
                }
            }
            kind::BUTLER | kind::TANK => {
                let k = &mut self.objs[0];
                k.vy = 0;
                k.vx = if o.vx > 0 { 0xf0 } else { -0xf0 };
                f.ev.sounds.push("YORPBUMPSND");
            }
            kind::ICE_CHUNK => {
                let k = &mut self.objs[0];
                if k.think == Think::KeenDying {
                    return;
                }
                k.think = Think::KeenFrozen;
                k.vx = o.vx;
                k.vy = o.vy;
                k.timer = 800;
                f.ev.sounds.push("keencicle");
            }
            _ => {}
        }
    }

    // --- thinks ----------------------------------------------------------------

    fn think(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        let anim16 = (self.tic >> 4) as i32;
        let keen_x = self.objs[0].x;
        match o.think {
            Think::None => {}
            Think::Delete => o.active = false,
            Think::KeenWalk => self.keen_walk(o, f),
            Think::KeenWindup => self.keen_windup(o, f),
            Think::KeenAir => self.keen_air(o, f),
            Think::KeenPogoAir => self.keen_pogo_air(o, f),
            Think::KeenPogoGround => self.keen_pogo_ground(o, f),
            Think::KeenShoot => self.keen_shoot(o, f),
            Think::KeenFrozen => {
                o.sprite = spr::KEEN_ICE + ((self.tic >> 5) & 1) as u16;
                o.timer -= tics;
                if o.timer < 0 {
                    o.sprite = spr::KEEN_MELT;
                }
                if o.timer < -50 {
                    o.think = Think::KeenWalk;
                }
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
                self.clamp_keen(o, f);
            }
            Think::KeenDying => {
                o.timer += tics;
                if o.timer >= 200 && o.timer < 1000 {
                    o.timer = 1000;
                    o.vx = f.rng.rnd() - 128;
                    o.vy = -400;
                }
                o.sprite = spr::KEEN_DEAD + ((self.tic >> 4) & 1) as u16;
                o.dx = o.vx * tics;
                o.dy = o.vy * tics;
                if o.bbox[3] < self.scroll_y {
                    o.active = false;
                }
            }
            Think::KeenExit => {
                o.dx = 0x3c * tics;
                o.sprite = spr::KEEN_WALK_R + (anim16 & 3) as u16;
                // x is the door's right post (two columns past the left post
                // Keen touched). The post and the column after it are drawn
                // over him, so he vanishes into the doorway.
                let (x, y) = (o.timer, o.aux);
                self.overlays.extend([
                    (0xa0, x * 16, y * 16),
                    (0xa0, x * 16, y * 16 + 16),
                    (BLANK_TILE, (x + 1) * 16, y * 16),
                    (BLANK_TILE, (x + 1) * 16, y * 16 + 16),
                ]);
                if x << 12 <= o.x {
                    o.active = false;
                    f.ev.result = Some(LevelResult::Done);
                }
            }
            Think::YorpWalk => {
                if o.vy == 0 {
                    if f.rng.rnd() < tics {
                        o.vy = -f.rng.upto(0x80);
                    } else if f.rng.rnd() < tics {
                        o.think = Think::YorpLook;
                        o.timer = 0;
                    }
                }
                o.sprite = if o.vx < 1 { spr::YORP_LEFT } else { spr::YORP_RIGHT } + (anim16 & 1) as u16;
                gravity(o, tics);
                let hit = integrate(o, f.level, f.info, tics);
                Self::bounce(o, hit, 0x3c);
            }
            Think::YorpLook => {
                o.vx = 0;
                o.sprite = spr::YORP_STAND + ((self.tic >> 5) & 3) as u16;
                o.timer += tics;
                if o.timer > 199 {
                    o.vx = if o.x >= keen_x { -0x3c } else { 0x3c };
                    o.think = Think::YorpWalk;
                }
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
            }
            Think::YorpStun => {
                o.sprite = spr::YORP_STUN + (anim16 & 1) as u16;
                o.vx = 0;
                o.timer += tics;
                if o.timer > 799 {
                    o.timer = 0;
                    o.think = Think::YorpLook;
                }
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
            }
            Think::GargLook => {
                o.vx = 0;
                o.sprite = spr::GARG_STAND + ((self.tic >> 5) & 3) as u16;
                o.timer += tics;
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
                if o.timer > 0x4f {
                    let speed = if o.y + 0x800 == self.objs[0].y { 0xdc } else { 0x3c };
                    o.vx = if keen_x < o.x { -speed } else { speed };
                    o.think = Think::GargWalk;
                    o.timer = 0;
                }
            }
            Think::GargWalk => {
                if o.vy == 0 && o.vx.abs() < 0xdc && f.rng.rnd() < tics {
                    o.think = Think::GargLook;
                    o.timer = 0;
                }
                o.sprite = if o.vx < 1 { spr::GARG_LEFT } else { spr::GARG_RIGHT } + (anim16 & 1) as u16;
                gravity(o, tics);
                let hit = integrate(o, f.level, f.info, tics);
                Self::bounce(o, hit, 0x3c);
                if hit & LANDED == 0 {
                    if o.vx.abs() == 0xdc && o.timer == 0 {
                        o.timer = 1;
                        o.vy = -200;
                    }
                } else if o.think == Think::GargWalk {
                    o.timer = 0;
                }
            }
            Think::VortWalk => {
                o.sprite = if o.vx < 1 { spr::VORT_LEFT } else { spr::VORT_RIGHT } + (anim16 & 3) as u16;
                if f.rng.rnd() < 2 * tics {
                    o.vy = -f.rng.upto(300);
                    o.think = Think::VortJump;
                } else if f.rng.rnd() < 2 * tics {
                    o.vx = match o.vx {
                        0x5a => 0x78,
                        0x78 => 0x5a,
                        -0x5a => -0x78,
                        -0x78 => -0x5a,
                        v => v,
                    };
                }
                gravity(o, tics);
                let hit = integrate(o, f.level, f.info, tics);
                Self::bounce(o, hit, 0x5a);
            }
            Think::VortJump => {
                o.sprite = if o.vx < 1 { spr::VORT_JUMP_R } else { spr::VORT_JUMP_L };
                gravity(o, tics);
                let hit = integrate(o, f.level, f.info, tics);
                if hit & LANDED != 0 {
                    o.think = Think::VortLook;
                    o.timer = 0;
                }
                Self::bounce(o, hit, 0x5a);
            }
            Think::VortLook => {
                o.vx = 0;
                o.sprite = spr::VORT_STAND + ((self.tic >> 5) & 3) as u16;
                o.timer += tics;
                if o.timer > 0x4f {
                    o.vx = if keen_x < o.x { -0x5a } else { 0x5a };
                    o.think = Think::VortWalk;
                }
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
            }
            Think::ButlerWalk => {
                o.sprite = if o.vx < 1 { spr::BUTLER_B } else { spr::BUTLER_A } + ((self.tic >> 5) & 3) as u16;
                gravity(o, tics);
                let hit = integrate(o, f.level, f.info, tics);
                if hit & LANDED == 0 {
                    // About to walk off a ledge: back off and turn round.
                    o.dx *= -2;
                    o.dy = 0;
                    o.vy = 0;
                    o.aux = -o.vx;
                    Self::turn(o, Think::ButlerTurn);
                }
                if hit & HIT_RIGHT != 0 {
                    o.aux = -0x5a;
                    Self::turn(o, Think::ButlerTurn);
                }
                if hit & HIT_LEFT != 0 {
                    o.aux = 0x5a;
                    Self::turn(o, Think::ButlerTurn);
                }
            }
            Think::ButlerTurn => {
                o.timer += tics;
                if o.timer > 0x32 {
                    o.think = Think::ButlerWalk;
                    o.vx = o.aux;
                }
                o.sprite = spr::BUTLER_STAND + ((self.tic >> 5) & 1) as u16;
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
            }
            Think::TankFall => {
                gravity(o, tics);
                if integrate(o, f.level, f.info, tics) & LANDED != 0 {
                    o.think = Think::TankWalk;
                }
            }
            Think::TankWalk => {
                o.sprite = if o.vx < 1 { spr::TANK_B } else { spr::TANK_A } + ((self.tic >> 3) & 3) as u16;
                if f.rng.rnd() < tics {
                    o.think = Think::TankFire;
                    o.timer = 0;
                    o.aux = 0;
                    o.aux2 = o.vx;
                    o.vx = 0;
                }
                gravity(o, tics);
                let hit = integrate(o, f.level, f.info, tics);
                o.vy = 0;
                o.dy = 0;
                if hit & LANDED == 0 {
                    let moving_right = o.sprite < spr::TANK_B;
                    o.dx = if moving_right { -0xb4 } else { 0xb4 } * tics;
                    o.aux = if moving_right { -0x5a } else { 0x5a };
                    Self::turn(o, Think::TankTurn);
                } else {
                    if hit & HIT_RIGHT != 0 {
                        o.aux = -0x5a;
                        Self::turn(o, Think::TankTurn);
                    }
                    if hit & HIT_LEFT != 0 {
                        o.aux = 0x5a;
                        Self::turn(o, Think::TankTurn);
                    }
                }
            }
            Think::TankTurn => {
                o.timer += tics;
                o.sprite = spr::TANK_STAND + (anim16 & 1) as u16;
                if o.timer > 0x32 {
                    o.think = Think::TankWalk;
                    o.vx = o.aux;
                }
            }
            Think::TankFire => {
                o.timer += tics;
                if o.aux == 0 && o.timer > 0x50 {
                    f.ev.sounds.push("TANKFIRE");
                    let vx = if o.aux2 < 0 { -0x15e } else { 0x15e };
                    self.spawn_shot(kind::TANK_SHOT, o.x, o.y + 0x500, vx, f);
                    o.aux = 1;
                }
                if o.timer > 0x78 {
                    o.aux = if keen_x < o.x { -0x5a } else { 0x5a };
                    o.timer = 0;
                    o.think = Think::TankTurn;
                }
            }
            Think::ShotFly => {
                if integrate(o, f.level, f.info, tics) != 0 {
                    f.ev.sounds.push("SHOTHIT");
                    o.kind = kind::NEW_SPLASH;
                    Self::splash(o, f.rng);
                }
            }
            Think::Splash => {
                o.kind = kind::INERT;
                o.timer += tics;
                if o.timer > 20 {
                    o.active = false;
                }
            }
            Think::DeathSequence => {
                o.kind = kind::INERT;
                o.timer += tics;
                if o.timer > 0x28 {
                    o.timer -= 0x28;
                    o.sprite += 1;
                    o.aux -= 1;
                    if o.aux <= 1 {
                        o.think = Think::Corpse;
                    }
                }
                o.vx = 0;
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
            }
            Think::Corpse => {
                gravity(o, tics);
                integrate(o, f.level, f.info, tics);
            }
            Think::IceFly => {
                if integrate(o, f.level, f.info, tics) != 0 {
                    o.active = false;
                    f.ev.sounds.push("CHUNKSMASH");
                    for (vx, vy) in [(300, 300), (300, -300), (-300, 300), (-300, -300)] {
                        let mut c = Obj::new(kind::FRAGMENT, o.x, o.y, spr::ICE_CHUNK, Think::Fragment, Contact::None);
                        c.vx = vx;
                        c.vy = vy;
                        self.spawn(c);
                    }
                }
            }
            Think::Fragment => {
                o.timer += tics;
                if o.timer < 0x3d {
                    gravity(o, tics);
                    o.dx += o.vx * tics;
                    o.dy += o.vy * tics;
                } else {
                    o.active = false;
                }
            }
        }
    }

    /// Turn round at a wall: x velocity after a wall on that side.
    fn bounce(o: &mut Obj, hit: u8, speed: i32) {
        if hit & HIT_RIGHT != 0 {
            o.vx = -speed;
        }
        if hit & HIT_LEFT != 0 {
            o.vx = speed;
        }
    }

    fn turn(o: &mut Obj, think: Think) {
        o.think = think;
        o.vx = 0;
        o.timer = 0;
    }

    /// Spawn a raygun or tank shot; it splashes at once if it starts in a wall.
    fn spawn_shot(&mut self, k: u8, x: i32, y: i32, vx: i32, f: &mut Frame) {
        let (sprite, contact) = if k == kind::KEEN_SHOT { (spr::KEEN_SHOT, Contact::KeenShot) } else { (spr::TANK_SHOT, Contact::TankShot) };
        let mut o = Obj::new(k, x, y, sprite, Think::ShotFly, contact);
        o.vx = vx;
        let (tx, ty) = (x >> 12, (y - if k == kind::KEEN_SHOT { 0x900 } else { 0x500 }) >> 12);
        let in_wall = if vx > 0 {
            info_of(f.info, tile_at(f.level, tx + 1, ty + 1)).right != 0
        } else {
            info_of(f.info, tile_at(f.level, tx, ty + 1)).left != 0
        };
        if in_wall {
            f.ev.sounds.push("SHOTHIT");
            o.kind = kind::NEW_SPLASH;
            Self::splash(&mut o, f.rng);
        }
        self.spawn(o);
    }

    // --- Keen's think states -------------------------------------------------

    /// Steer with acceleration `n`; returns the direction, as "none" (8) when
    /// pushing against the motion so that friction then applies.
    fn steer(o: &mut Obj, b: Buttons, n: i32, tics: i32) -> u8 {
        let mut dir = b.dir;
        if b.rightish() {
            accel_x(o, n, tics);
            if o.vx < 0 {
                dir = 8;
            }
        } else if b.leftish() {
            accel_x(o, -n, tics);
            if o.vx > 0 {
                dir = 8;
            }
        }
        dir
    }

    fn friction(o: &mut Obj, n: i32, tics: i32) {
        if o.vx > 0 {
            accel_x(o, -n, tics);
            if o.vx < 0 {
                o.vx = 0;
            }
        } else if o.vx < 0 {
            accel_x(o, n, tics);
            if o.vx > 0 {
                o.vx = 0;
            }
        }
    }

    fn start_windup(&self, o: &mut Obj) {
        o.aux2 = o.vx;
        o.vx = 0;
        o.aux = 0;
        o.timer = 0;
        o.base = if self.facing < 0 { spr::KEEN_JUMP_L } else { spr::KEEN_JUMP_R };
        o.think = Think::KeenWindup;
    }

    fn start_shoot(&self, o: &mut Obj) {
        o.dx = 0;
        o.aux = 0;
        o.timer = 0;
        o.think = Think::KeenShoot;
        o.sprite = if self.facing <= 0 { spr::KEEN_SHOOT_L } else { spr::KEEN_SHOOT_R };
    }

    /// Both buttons newly pressed.
    fn fire_pressed(f: &Frame) -> bool {
        f.now.b1 && f.now.b2 && !f.prev.b1 && !f.prev.b2
    }

    /// The floor under Keen: 1 normal, 2 slippery, 3 ice.
    fn floor_type(o: &Obj, f: &Frame) -> u16 {
        let row = (o.bbox[3] >> 12) + 1;
        let mut floor = 1;
        for c in o.bbox[0] >> 12..=o.bbox[2] >> 12 {
            let top = info_of(f.info, tile_at(f.level, c, row)).top;
            if top > 1 {
                floor = top;
            }
        }
        floor
    }

    /// `FUN_33e1`: keep Keen inside the level; falling out kills him. It runs
    /// after the move was computed but tests the position from before it:
    /// Keen may overshoot a limit for one frame, then is put back on it with
    /// that frame's motion cancelled.
    fn clamp_keen(&mut self, o: &mut Obj, f: &mut Frame) {
        let (nx, ny) = (o.x, o.y);
        if nx < 0x2008 {
            o.x = 0x2008;
            o.dx = 0;
            o.vx = 0;
        }
        if nx > (self.width - 3) << 12 {
            o.x = (self.width - 3) << 12;
            o.dx = 0;
            o.vx = 0;
        }
        if ny < 0x2000 {
            o.y = 0x2000;
            o.dy = 0;
            o.vy = 0;
        }
        if ny > self.height << 12 && !self.fall_pending && o.think != Think::KeenDying {
            if self.god {
                o.dy = 0;
                o.vy = -400;
                return;
            }
            f.ev.sounds.push("PLUMMETSND");
            f.ev.wait_for_sound = true;
            self.fall_pending = true;
        }
    }

    fn keen_walk(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        let anim16 = (self.tic >> 4) as i32;
        let floor = Self::floor_type(o, f);
        // The original starts the wind-up twice: here, which stops Keen
        // before this frame's steering, and again after the move, which keeps
        // that frame's small speed. The rest of the walk think still runs.
        if f.now.b1 {
            self.start_windup(o);
        }
        let mut dir = f.now.dir;
        if floor < 3 {
            dir = Self::steer(o, f.now, 2, tics);
        }
        if floor == 1 && dir == 8 {
            Self::friction(o, 3, tics);
        }
        if floor == 3 {
            if self.facing > 0 {
                o.vx = 0xb4;
            } else if self.facing < 0 {
                o.vx = -0xb4;
            }
        }
        let step = if floor < 3 { (anim16 & 3) as u16 } else { 0 };
        o.sprite = if o.vx == 0 {
            if self.facing < 0 {
                spr::KEEN_WALK_L
            } else {
                spr::KEEN_WALK_R
            }
        } else if o.vx < 0 {
            spr::KEEN_WALK_L + step
        } else {
            spr::KEEN_WALK_R + step
        };
        if o.vx != 0 {
            self.facing = o.vx;
            if anim16 & 1 != 0 && floor < 3 && (self.tic.wrapping_sub(f.tics as u32) >> 4) & 1 == 0 {
                f.ev.sounds.push(if (anim16 >> 1) & 1 != 0 { "KEENWLK2SND" } else { "KEENWALKSND" });
            }
        }
        gravity(o, tics);
        let hit = integrate(o, f.level, f.info, tics);
        self.clamp_keen(o, f);
        if hit & (HIT_LEFT | HIT_RIGHT) != 0 && anim16 & 1 != 0 {
            f.ev.sounds.push("KEENBLOKSND");
        }
        if hit & LANDED == 0 {
            o.think = Think::KeenAir;
            return;
        }
        if f.now.b1 {
            self.start_windup(o);
        }
        // A fresh Alt press stops Keen even without the pogo stick; with it
        // he mounts the pogo (overriding a wind-up started this frame).
        if f.now.b2 && !f.prev.b2 {
            o.timer = 0;
            o.aux = o.vx;
            o.vx = 0;
            if f.inv.pogo {
                // The base sprite is left over from the last jump, so the first
                // compressed frame shows a jump or walk frame, as in the original.
                o.think = Think::KeenPogoGround;
            }
        }
        // Firing from the ground needs both buttons freshly pressed; with one
        // already held Keen winds up and fires from the wind-up next frame.
        if f.now.b1 && f.now.b2 && !f.prev.b1 && !f.prev.b2 {
            self.start_shoot(o);
        }
    }

    fn keen_windup(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        o.sprite = (o.base + (o.timer / 6).min(5)) as u16;
        if !f.now.b1 {
            if o.timer < 12 {
                o.timer = 24 - o.timer;
            }
        } else {
            o.aux = (o.aux + 6 * tics).min(216);
        }
        if f.now.rightish() {
            o.aux2 = (o.aux2 + 2 * tics).min(0x78);
        } else if f.now.leftish() {
            o.aux2 = (o.aux2 - 2 * tics).max(-0x78);
        }
        o.vx = 0;
        o.timer += tics;
        if o.timer > 35 {
            o.think = Think::KeenAir;
            o.vy -= o.aux;
            o.vx = o.aux2;
            f.ev.sounds.push("KEENJUMPSND");
        }
        gravity(o, tics);
        integrate(o, f.level, f.info, tics);
        self.clamp_keen(o, f);
        if f.now.b1 && f.now.b2 {
            self.start_shoot(o);
        }
    }

    fn keen_air(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        let anim16 = (self.tic >> 4) as i32;
        if Self::steer(o, f.now, 2, tics) == 8 {
            Self::friction(o, 1, tics);
        }
        if o.vx != 0 {
            self.facing = o.vx;
        }
        o.sprite = if self.facing < 0 { spr::KEEN_JUMP_L6 } else { spr::KEEN_JUMP_R6 };
        gravity(o, tics);
        let hit = integrate(o, f.level, f.info, tics);
        if hit & (HIT_LEFT | HIT_RIGHT) != 0 && anim16 & 1 != 0 {
            f.ev.sounds.push("KEENBLOKSND");
        }
        self.clamp_keen(o, f);
        if hit & LANDED != 0 {
            o.think = Think::KeenWalk;
            f.ev.sounds.push("KEENLANDSND");
            return;
        }
        if hit & HIT_CEILING != 0 {
            f.ev.sounds.push("BUMPHEADSND");
        }
        // Mount the pogo in mid-air (keeping vy), even with Ctrl held.
        if f.now.b2 && !f.prev.b2 && f.inv.pogo {
            o.think = Think::KeenPogoAir;
        }
        if Self::fire_pressed(f) {
            self.start_shoot(o);
        }
    }

    fn keen_pogo_air(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        let anim16 = (self.tic >> 4) as i32;
        Self::steer(o, f.now, 1, tics);
        if f.now.b1 && o.vy < 0 {
            accel_y(o, 200, -1, tics);
        }
        if self.god && f.now.b1 {
            o.vy = -200;
        }
        if o.vx != 0 {
            self.facing = o.vx;
        }
        o.base = if self.facing < 0 { spr::KEEN_POGO_L } else { spr::KEEN_POGO_R };
        o.sprite = o.base as u16;
        gravity(o, tics);
        let hit = integrate(o, f.level, f.info, tics);
        if hit & (HIT_LEFT | HIT_RIGHT) != 0 && anim16 & 1 != 0 {
            f.ev.sounds.push("KEENBLOKSND");
        }
        self.clamp_keen(o, f);
        if hit & LANDED != 0 {
            o.think = Think::KeenPogoGround;
            o.timer = 0;
            o.aux = o.vx;
            o.vx = 0;
        }
        if hit & HIT_CEILING != 0 {
            f.ev.sounds.push("BUMPHEADSND");
        }
        if f.now.b2 && !f.prev.b2 {
            o.think = Think::KeenAir;
        }
        if f.now.b1 && f.now.b2 {
            self.start_shoot(o);
        }
    }

    fn keen_pogo_ground(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        o.vx = 0;
        o.dx = 0;
        o.sprite = (o.base + 1) as u16;
        o.timer += tics;
        if o.timer > 22 {
            o.think = Think::KeenPogoAir;
            o.vy -= 200;
            o.vx = o.aux;
            f.ev.sounds.push("KEENJUMPSND");
        }
        // Dismounting leaves Keen at rest (unless he bounced this frame).
        if f.now.b2 && !f.prev.b2 {
            o.think = Think::KeenWalk;
        }
        if f.now.b1 && f.now.b2 {
            self.start_shoot(o);
        }
        // No gravity while compressed.
        integrate(o, f.level, f.info, tics);
    }

    fn keen_shoot(&mut self, o: &mut Obj, f: &mut Frame) {
        let tics = f.tics;
        o.timer += tics;
        if o.aux == 0 && o.timer > 1 {
            if f.inv.ammo == 0 {
                f.ev.sounds.push("GUNCLICK");
            } else {
                f.ev.sounds.push("KEENFIRESND");
                f.inv.ammo -= 1;
                let vx = if self.facing > 0 { 0x190 } else { -0x190 };
                self.spawn_shot(kind::KEEN_SHOT, o.x, o.y + 0x900, vx, f);
            }
            o.aux = 1;
        }
        if o.timer > 30 && !f.now.b1 && !f.now.b2 {
            o.think = Think::KeenWalk;
        }
        Self::friction(o, 1, tics);
        gravity(o, tics);
        integrate(o, f.level, f.info, tics);
        self.clamp_keen(o, f);
    }

    // --- Keen's tile handler (FUN_4378) -----------------------------------------

    fn keen_tiles(&mut self, f: &mut Frame) {
        let [left, top, right, bottom] = self.objs[0].bbox;
        for x in left >> 12..=right >> 12 {
            for y in top >> 12..=bottom >> 12 {
                if x < 0 || y < 0 || x >= self.width || y >= self.height {
                    continue;
                }
                let tile = tile_at(f.level, x, y);
                let beh = info_of(f.info, tile).behaviour;
                let i = y as usize * f.level.width + x as usize;
                match beh {
                    1 => self.kill_keen(f),
                    2..=5 => {
                        let key = (beh - 2) as usize;
                        if f.inv.keys[key] {
                            self.open_door(x, y, beh, f);
                        } else {
                            // Locked: push Keen back onto the tile grid.
                            let k = &mut self.objs[0];
                            k.x = if k.dx < 0 { (k.x + 0xfff) & !0xfff } else { k.x & !0xfff };
                            k.vx = 0;
                            let mut k = k.clone();
                            self.set_box(&mut k);
                            self.objs[0] = k;
                        }
                    }
                    6..=10 => {
                        f.ev.points.push([500, 100, 200, 1000, 5000][(beh - 6) as usize]);
                        f.ev.sounds.push("GOTBONUSSND");
                        f.level.tiles[i] = BLANK_TILE;
                    }
                    11..=14 => {
                        f.inv.parts[(beh - 11) as usize] = true;
                        f.ev.points.push(10000);
                        f.ev.sounds.push("GOTPARTSND");
                        f.level.tiles[i] = BLANK_TILE;
                    }
                    15 => {
                        f.inv.ammo += 5;
                        f.ev.sounds.push("GOTITEMSND");
                        f.level.tiles[i] = BLANK_TILE;
                    }
                    16 => {
                        f.inv.pogo = true;
                        f.ev.sounds.push("GOTITEMSND");
                        f.level.tiles[i] = BLANK_TILE;
                    }
                    17 => {
                        let k = &mut self.objs[0];
                        if k.think == Think::KeenWalk {
                            f.ev.sounds.push("LVLDONESND");
                            k.think = Think::KeenExit;
                            k.contact = Contact::None;
                            k.vx = 0;
                            k.vy = 0;
                            // The exit door is the first exit column Keen
                            // touches; he walks to two tiles past it.
                            k.timer = x + 2;
                            k.aux = y - if info_of(f.info, tile_at(f.level, x, y - 1)).behaviour == 17 { 1 } else { 0 };
                            return;
                        }
                    }
                    18..=21 => {
                        f.inv.keys[(beh - 18) as usize] = true;
                        f.ev.sounds.push("GETCARDSND");
                        f.level.tiles[i] = BLANK_TILE;
                    }
                    22 => {
                        f.ev.statue = true;
                        f.level.tiles[i] = if self.level_no == 11 { 0x1b2 } else { 0x13b };
                    }
                    24 if f.ev.result.is_none() => f.ev.result = Some(LevelResult::Teleport),
                    _ => {}
                }
            }
        }
    }

    /// `FUN_2862`: open a keycard door. Exactly two cells open; the key is
    /// used up and the door slides down behind the floor.
    fn open_door(&mut self, x: i32, y: i32, beh: i16, f: &mut Frame) {
        f.ev.sounds.push("DOOROPENSND");
        let y = if info_of(f.info, tile_at(f.level, x, y - 1)).behaviour == beh { y - 1 } else { y };
        self.effects.push(Effect::Door {
            x,
            y,
            timer: 0,
            tile: tile_at(f.level, x, y),
            below2: tile_at(f.level, x, y + 2),
            below3: tile_at(f.level, x, y + 3),
        });
        f.inv.keys[(beh - 2) as usize] = false;
        let w = f.level.width;
        for row in [y, y + 1] {
            if row >= 0 && (row as usize) < f.level.height {
                f.level.tiles[row as usize * w + x as usize] = BLANK_TILE;
            }
        }
    }

    // --- effects (DS:7d62) ---------------------------------------------------------

    fn run_effects(&mut self, f: &mut Frame) {
        let (sx, sy) = (self.scroll_x >> 12, self.scroll_y >> 12);
        let tic = self.tic;
        let mut spawns = Vec::new();
        let mut keep = Vec::with_capacity(self.effects.len());
        for mut e in std::mem::take(&mut self.effects) {
            let alive = match &mut e {
                Effect::Door { x, y, timer, tile, below2, below3 } => {
                    *timer += f.tics;
                    let off = (*timer / 5).min(32);
                    let (px, py) = (*x * 16, *y * 16);
                    self.overlays.extend([(*tile, px, py + off), (*tile + 1, px, py + 16 + off), (*below2, px, py + 32), (*below3, px, py + 48)]);
                    *timer / 5 <= 32
                }
                Effect::Cannon { x, y, dir, last } => {
                    if tic >> 7 != *last {
                        *last = tic >> 7;
                        if *x > sx - 4 && *x < sx + 0x18 && *y > sy - 4 && *y < sy + 0xe {
                            f.ev.sounds.push("CANNONFIRE");
                            let (ox, vx, vy) = match dir {
                                0 => (0x1000, 200, -200),
                                1 => (0, 0, -200),
                                2 => (0, 0, 200),
                                _ => (0, -200, -200),
                            };
                            let mut c = Obj::new(kind::ICE_CHUNK, (*x << 12) + ox, *y << 12, spr::ICE_SHOT, Think::IceFly, Contact::IceChunk);
                            c.vx = vx;
                            c.vy = vy;
                            spawns.push(c);
                        }
                    }
                    true
                }
                Effect::Block { cx, y, last, steps } => {
                    if tic >> 5 != *last {
                        *last = tic >> 5;
                        let w = f.level.width as i32;
                        let h = f.level.height as i32;
                        for c in *cx - 4..=*cx + 4 {
                            let side = if c == *cx - 4 {
                                0
                            } else if c == *cx + 4 {
                                2
                            } else {
                                1
                            };
                            for (row, tile) in [(*y, 0x9b), (*y + 1, 0x1dc + side), (*y + 2, 0x1e9 + side)] {
                                if c >= 0 && c < w && row >= 0 && row < h {
                                    f.level.tiles[(row * w + c) as usize] = tile;
                                }
                            }
                        }
                        *y += 1;
                        *steps += 1;
                    }
                    *steps < 4
                }
                Effect::Flash { t } => {
                    *t += f.tics;
                    *t <= 300
                }
            };
            if alive {
                keep.push(e);
            }
        }
        keep.append(&mut self.effects);
        self.effects = keep;
        for c in spawns {
            self.spawn(c);
        }
    }

    // --- the world map (FUN_a838) -----------------------------------------------

    fn map_frame(&mut self, f: &mut Frame) {
        self.update_box(0);
        let mut o = self.objs[0].clone();
        if f.now.b1 || f.now.b2 {
            let [l, t, r, b] = o.bbox;
            for x in l >> 12..=r >> 12 {
                for y in t >> 12..=b >> 12 {
                    let v = object_at(f.level, x, y);
                    if v != 0 && v != OBJECT_KEEN_START {
                        f.ev.map_code = Some(v);
                    }
                }
            }
        }
        const STEP: i32 = 0x400;
        let (dx, dy, base) = match f.now.dir {
            0 => (0, -STEP, spr::MAP_UP),
            1 => (STEP, -STEP, spr::MAP_UP),
            2 => (STEP, 0, spr::MAP_RIGHT),
            3 => (STEP, STEP, spr::MAP_DOWN),
            4 => (0, STEP, spr::MAP_DOWN),
            5 => (-STEP, STEP, spr::MAP_DOWN),
            6 => (-STEP, 0, spr::MAP_LEFT),
            7 => (-STEP, -STEP, spr::MAP_UP),
            _ => (0, 0, o.base as u16),
        };
        let moving = f.now.dir != 8;
        o.base = base as i32;
        o.sprite = base + if moving { ((self.tic >> 4) & 3) as u16 } else { 0 };
        o.dx = dx;
        o.dy = dy;
        let blocked = if self.god { false } else { clip(&mut o, f.level, f.info, true) != 0 };
        o.x += o.dx;
        o.y += o.dy;
        if moving && (self.tic >> 3) & 3 == 0 {
            f.ev.sounds.push(if blocked { "WLDBLOCKSND" } else { "WLDWALKSND" });
        }
        let (mx, my) = (o.x - self.scroll_x, o.y - self.scroll_y);
        if o.dx > 0 && mx >= 0xb001 {
            self.scroll_x = (self.scroll_x + o.dx).min((self.width - 22) << 12);
        }
        if o.dx < 0 && mx < 0x9000 {
            self.scroll_x = (self.scroll_x + o.dx).max(0x2000);
        }
        if o.dy > 0 && my > 0x7000 {
            self.scroll_y = (self.scroll_y + o.dy).min(((self.height - 15) << 12) + 0x800);
        }
        if o.dy < 0 && my < 0x3000 {
            self.scroll_y = (self.scroll_y + o.dy).max(0x2000);
        }
        self.set_box(&mut o);
        self.objs[0] = o;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{EgaHeader, Sprite};

    /// A sprite table with the original's hitboxes (in pixels) for the
    /// sprites the simulation uses.
    pub(crate) fn graphics() -> Graphics {
        let hitbox = |n: usize| -> [f32; 4] {
            match n {
                0x00..=0x15 | 0x1c..=0x1f => [4.0, 1.0, 11.0, 23.0],
                0x16 | 0x17 => [4.0, 4.0, 11.0, 15.0],
                0x18..=0x1b => [4.0, 0.0, 11.0, 23.0],
                0x20..=0x2f => [3.0, 3.0, 12.0, 12.0],
                0x30..=0x3b => [4.0, 4.0, 11.0, 23.0],
                0x3c..=0x45 => [4.0, 4.0, 19.0, 31.0],
                0x46..=0x57 => [2.0, 1.0, 20.0, 31.0],
                0x58..=0x61 => [3.0, 3.0, 12.0, 15.0],
                0x62..=0x6b => [0.0, 0.0, 15.0, 23.0],
                0x6c..=0x6f => [0.0, 0.0, 15.0, 7.0],
                0x70 | 0x71 => [4.0, 4.0, 13.0, 13.0],
                _ => [0.0, 0.0, 15.0, 15.0],
            }
        };
        let sprites = (0..0x77)
            .map(|n| Sprite { name: format!("S{n}"), width: 16, height: 32, pixels: vec![0; 16 * 32], mask: vec![true; 16 * 32], hitbox: hitbox(n) })
            .collect();
        let header = EgaHeader {
            latch_plane: 0,
            sprite_plane: 0,
            font_count: 0,
            font_offset: 0,
            tile_count: 2,
            tile_offset: 0,
            bitmap_count: 0,
            bitmap_offset: 0,
            sprite_count: 0,
            sprite_offset: 0,
            compression: 0,
            bitmaps: vec![],
            sprites: vec![],
        };
        Graphics { header, tiles: vec![vec![0; 256], vec![0; 256]], sprites, fonts: Vec::new(), bitmaps: Vec::new() }
    }

    /// A 40x20 level with solid borders and a floor from row 12; Keen starts
    /// at (6, 10), so his feet rest on the floor. `extra` edits tiles/objects.
    fn make_level(extra: impl Fn(&mut Vec<u16>, &mut Vec<u16>, usize)) -> Level {
        let (width, height) = (40, 20);
        let mut tiles = vec![0u16; width * height];
        for x in 0..width {
            for y in 12..height {
                tiles[y * width + x] = 1;
            }
            tiles[x] = 1;
            tiles[width + x] = 1;
        }
        for y in 0..height {
            for x in [0, 1, width - 2, width - 1] {
                tiles[y * width + x] = 1;
            }
        }
        let mut objects = vec![0u16; width * height];
        objects[10 * width + 6] = OBJECT_KEEN_START;
        extra(&mut tiles, &mut objects, width);
        Level { width, height, tiles, objects, header: vec![0; 32], tile_padding: vec![], object_padding: vec![], trailing: vec![] }
    }

    /// Tile 0 is empty, tile 1 solid on all sides; extra tiles from `more`.
    fn info(more: &[TileInfo]) -> Vec<TileInfo> {
        let mut v = vec![TileInfo::default(), TileInfo { frames: 1, behaviour: 0, top: 1, right: 1, bottom: 1, left: 1 }];
        v.extend_from_slice(more);
        v
    }

    struct Sim {
        world: World,
        level: Level,
        info: Vec<TileInfo>,
        inv: Inventory,
        rng: Rng,
    }

    impl Sim {
        fn new(level: Level, info: Vec<TileInfo>) -> Sim {
            let world = World::new_level(&level, &graphics(), 1, (0, 0), 0);
            Sim { world, level, info, inv: Inventory::default(), rng: Rng::with_table([200; 256]) }
        }
        fn step(&mut self, bits: u32) -> Events {
            self.world.step(bits, &mut self.level, &self.info, &mut self.inv, &mut self.rng)
        }
        fn run(&mut self, bits: u32, frames: usize) {
            for _ in 0..frames {
                self.step(bits);
            }
        }
        fn keen(&self) -> &Obj {
            self.world.keen()
        }
    }

    #[test]
    fn integrator_adds_intermediate_velocities() {
        // One gravity loop from rest over 6 tics: v = 3, 6, ... 18; dy gets the
        // first five, then integrate adds 18 * 6.
        let mut o = Obj::new(kind::YORP, 0, 0, 0, Think::None, Contact::None);
        gravity(&mut o, 6);
        assert_eq!(o.vy, 18);
        assert_eq!(o.dy, 3 + 6 + 9 + 12 + 15);
    }

    #[test]
    fn a_wider_view_margin_wakes_creatures_further_out() {
        // A Yorp at column 33. Creatures start awake; the original puts them
        // to sleep beyond column sx + 0x1c (30, with the camera clamped to
        // column 2), so it sleeps. Five more tiles keep it awake.
        let level = || make_level(|_, objects, width| objects[10 * width + 33] = 1); // object 1 is a Yorp
        let yorp_awake = |s: &Sim| s.world.objs.iter().find(|o| o.active && o.kind == kind::YORP).map(|o| o.awake);
        let mut original = Sim::new(level(), info(&[]));
        original.run(0, 10);
        assert_eq!(yorp_awake(&original), Some(false));
        let mut wide = Sim::new(level(), info(&[]));
        wide.world.view_margin = 5;
        wide.run(0, 10);
        assert_eq!(yorp_awake(&wide), Some(true));
    }

    #[test]
    fn keen_stands_on_the_floor() {
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 10);
        assert_eq!(s.keen().bbox()[3], 12 * TILE_U - 1);
        assert_eq!(s.keen().think, Think::KeenWalk);
    }

    #[test]
    fn walking_reaches_the_original_top_speed() {
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        s.run(input::RIGHT, 12);
        assert_eq!(s.keen().vx, 120, "max walking speed is 0x78");
        let x0 = s.keen().x;
        s.step(input::RIGHT);
        assert_eq!(s.keen().x - x0, 11 * 120, "about 5.16 px per frame at top speed");
    }

    #[test]
    fn the_level_edge_clamp_lets_keen_overshoot_for_one_frame() {
        // FUN_33e1 tests the position from before the move: recorded in
        // DOSBox on level 2, Keen ran 174 units past x = (W-3)<<12 and was
        // put back on it the next frame.
        // Clear the inner wall column so the clamp, not a wall, stops Keen.
        let open = |t: &mut Vec<u16>, _: &mut Vec<u16>, w: usize| (2..12).for_each(|y| t[y * w + w - 2] = 0);
        let mut s = Sim::new(make_level(open), info(&[]));
        let limit = (40 - 3) << 12;
        let mut xs = Vec::new();
        for _ in 0..120 {
            s.step(input::RIGHT);
            xs.push(s.keen().x);
        }
        let over = xs.iter().position(|&x| x > limit).expect("overshoots");
        assert_eq!(xs[over + 1], limit, "put back on the limit next frame");
        // Held against the edge, every overshoot is followed by the limit.
        for w in xs[over..].windows(2) {
            assert!(w[0] == limit || w[1] == limit, "{w:?}");
        }
    }

    #[test]
    fn a_jump_or_alt_press_stops_keen_first() {
        // Both were wrong until replayed against recordings of the original:
        // the wind-up starts before the frame's steering (so a moving Keen
        // stops at once), and a fresh Alt press stops him even without a pogo.
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        s.run(input::RIGHT, 20);
        let x0 = s.keen().x;
        s.step(input::JUMP);
        assert_eq!(s.keen().x, x0, "no slide on the first wind-up frame");
        assert_eq!(s.keen().think, Think::KeenWindup);

        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        s.run(input::RIGHT, 20);
        s.step(input::RIGHT | input::POGO);
        let x0 = s.keen().x;
        s.step(input::RIGHT | input::POGO);
        assert_eq!(s.keen().x - x0, 102, "accelerates again from rest");
    }

    #[test]
    fn dismounting_the_pogo_on_the_ground_leaves_keen_at_rest() {
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.inv.pogo = true;
        s.run(0, 4);
        s.step(input::POGO);
        s.run(input::RIGHT, 30); // bounce along to the right
        while s.keen().think != Think::KeenPogoAir {
            s.step(input::RIGHT);
        }
        while s.keen().think != Think::KeenPogoGround {
            s.step(input::RIGHT);
        }
        s.step(input::RIGHT | input::POGO);
        assert_eq!(s.keen().think, Think::KeenWalk);
        let x0 = s.keen().x;
        s.step(input::RIGHT | input::POGO);
        assert_eq!(s.keen().x - x0, 102, "walks off from rest, as in DOSBox");
    }

    #[test]
    fn firing_from_the_ground_needs_both_buttons_fresh() {
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        s.step(input::POGO);
        s.step(input::POGO | input::JUMP);
        assert_eq!(s.keen().think, Think::KeenWindup, "Alt was already held");
        s.step(input::POGO | input::JUMP);
        assert_eq!(s.keen().think, Think::KeenShoot, "the wind-up fires next frame");
    }

    #[test]
    fn walking_matches_the_original_frame_by_frame() {
        // Keen's x per frame measured in DOSBox (KEEN1.EXE, level 1, DS:53ca),
        // in units: accelerating from rest with Right held, then sliding to a
        // stop after release.
        let accel = [102, 234, 366, 498, 630, 762, 894, 1026, 1158, 1290, 1320, 1320];
        let decel = [1167, 969, 771, 573, 375, 177, 15, 0];
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        let mut got = Vec::new();
        for bits in std::iter::repeat_n(input::RIGHT, accel.len()).chain(std::iter::repeat_n(0, decel.len())) {
            let x0 = s.keen().x;
            s.step(bits);
            got.push(s.keen().x - x0);
        }
        assert_eq!(got, [&accel[..], &decel[..]].concat());
    }

    #[test]
    fn a_full_jump_matches_the_original_frame_by_frame() {
        // Keen's y per frame measured in DOSBox (KEEN1.EXE, level 1, DS:53ce),
        // in units, for a free jump with Ctrl held through the wind-up, up to
        // the landing frame.
        let measured = [
            -2223, -2025, -1827, -1629, -1431, -1233, -1035, -837, -639, -441, -243, -45, 153, 351, 549, 747, 945, 1143,
            1341, 1539, 1737, 1935, 2133, 1035,
        ];
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        let mut got = Vec::new();
        for t in 0..40 {
            let y0 = s.keen().y;
            s.step(if t < 10 { input::JUMP } else { 0 });
            if s.keen().y != y0 {
                got.push(s.keen().y - y0);
            }
        }
        assert_eq!(got, measured);
    }

    #[test]
    fn full_jump_has_a_six_frame_windup_and_peaks_near_53_pixels() {
        let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
        s.run(0, 4);
        let y0 = s.keen().y;
        let mut top = y0;
        let mut windup = 0;
        for _ in 0..60 {
            s.step(input::JUMP);
            if s.keen().think == Think::KeenWindup {
                windup += 1;
            }
            top = top.min(s.keen().y);
            if s.keen().think == Think::KeenWalk && top < y0 {
                break;
            }
        }
        assert_eq!(windup, 6, "a six-frame wind-up before take-off");
        let peak = (y0 - top) as f32 / 256.0;
        assert!((peak - 53.2).abs() < 0.1, "peak {peak} px");
    }

    #[test]
    fn pogo_held_jump_bounces_higher() {
        let peak = |hold: bool| {
            let mut s = Sim::new(make_level(|_, _, _| {}), info(&[]));
            s.inv.pogo = true;
            s.run(0, 4);
            s.step(input::POGO);
            assert_eq!(s.keen().think, Think::KeenPogoGround);
            let y0 = s.keen().y;
            let mut top = y0;
            for _ in 0..80 {
                s.step(if hold { input::JUMP } else { 0 });
                top = top.min(s.keen().y);
            }
            (y0 - top) as f32 / 256.0
        };
        let (low, high) = (peak(false), peak(true));
        assert!((low - 50.1).abs() < 0.5 && (high - 104.2).abs() < 0.5, "plain {low}, held {high}");
    }

    #[test]
    fn walls_stop_keen() {
        let mut s = Sim::new(
            make_level(|t, _, w| {
                t[11 * w + 10] = 1;
                t[10 * w + 10] = 1;
            }),
            info(&[]),
        );
        s.run(input::RIGHT, 60);
        assert_eq!(s.keen().bbox()[2], 10 * TILE_U - 1, "Keen's right edge stops at the wall");
    }

    #[test]
    fn one_way_platforms_only_stop_falling() {
        let top_only = TileInfo { frames: 1, behaviour: 0, top: 1, right: 0, bottom: 0, left: 0 };
        let mut s = Sim::new(make_level(|t, _, w| t[9 * w + 6] = 2), info(&[top_only]));
        s.run(0, 4);
        assert_eq!(s.keen().bbox()[3], 12 * TILE_U - 1);
        s.run(input::JUMP, 12);
        s.run(0, 40);
        assert_eq!(s.keen().bbox()[3], 9 * TILE_U - 1, "lands on the one-way platform");
    }

    #[test]
    fn shooting_uses_ammo_and_kills_a_yorp() {
        let mut s = Sim::new(make_level(|_, o, w| o[10 * w + 14] = 1), info(&[]));
        s.inv.ammo = 1;
        s.run(0, 2);
        s.step(input::FIRE);
        s.run(0, 30);
        assert_eq!(s.inv.ammo, 0);
        let dead = s.world.objects().iter().any(|o| matches!(o.think, Think::DeathSequence | Think::Corpse));
        assert!(dead, "the Yorp died");
        s.run(0, 4);
        let mut click = false;
        for bits in [input::FIRE, 0, 0] {
            click |= s.step(bits).sounds.contains(&"GUNCLICK");
        }
        assert!(click, "no charges: the gun clicks");
    }

    #[test]
    fn vorticon_takes_four_shots_and_105_on_level_16() {
        for (level_no, shots) in [(1u8, 4), (16, 105)] {
            let level = make_level(|_, o, w| o[10 * w + 20] = 3);
            let mut world = World::new_level(&level, &graphics(), level_no, (0, 0), 0);
            let mut ev = Events::default();
            let mut inv = Inventory::default();
            let mut rng = Rng::with_table([255; 256]);
            let mut lv = level.clone();
            let info = info(&[]);
            let mut f = Frame { level: &mut lv, info: &info, inv: &mut inv, rng: &mut rng, ev: &mut ev, tics: 6, now: Buttons::default(), prev: Buttons::default() };
            let v = world.objs.iter().position(|o| o.kind == kind::VORTICON).unwrap();
            let shot = world.spawn(Obj::new(kind::KEEN_SHOT, 0, 0, spr::KEEN_SHOT, Think::ShotFly, Contact::KeenShot));
            for n in 1..=shots {
                world.contact(v, shot, &mut f);
                assert_eq!(world.objs[v].think == Think::DeathSequence, n == shots, "after {n} shots");
            }
        }
    }

    #[test]
    fn locked_doors_block_and_keys_open_two_cells() {
        let door = TileInfo { frames: 1, behaviour: 2, top: 1, right: 0, bottom: 1, left: 0 };
        let level = make_level(|t, _, w| {
            for y in 8..12 {
                t[y * w + 10] = 2;
            }
        });
        let mut s = Sim::new(level, info(&[door]));
        s.run(input::RIGHT, 40);
        assert!(s.keen().bbox()[2] < 11 * TILE_U, "the locked door holds Keen back");
        s.inv.keys[0] = true;
        let mut opened = false;
        for _ in 0..10 {
            opened |= s.step(input::RIGHT).sounds.contains(&"DOOROPENSND");
        }
        assert!(opened);
        assert!(!s.inv.keys[0], "the key is used up");
        let w = s.level.width;
        let open = (8..12).filter(|&y| s.level.tiles[y * w + 10] == BLANK_TILE).count();
        assert_eq!(open, 2, "exactly two cells open");
    }

    #[test]
    fn pickups_score_and_fill_the_inventory() {
        let item = |behaviour| TileInfo { frames: 1, behaviour, top: 0, right: 0, bottom: 0, left: 0 };
        let level = make_level(|t, _, w| {
            for (i, x) in (8..13).enumerate() {
                t[11 * w + x] = 2 + i as u16;
            }
        });
        let mut s = Sim::new(level, info(&[item(6), item(15), item(16), item(11), item(18)]));
        let mut points = Vec::new();
        for _ in 0..40 {
            points.extend(s.step(input::RIGHT).points);
        }
        assert_eq!(points, vec![500, 10000]);
        assert_eq!(s.inv.ammo, 5);
        assert!(s.inv.pogo && s.inv.parts[0] && s.inv.keys[0]);
        assert_eq!(s.level.tiles[11 * s.level.width + 8], BLANK_TILE);
    }

    #[test]
    fn deadly_tiles_freeze_keen_then_fly_him_off_screen() {
        let deadly = TileInfo { frames: 1, behaviour: 1, top: 0, right: 0, bottom: 0, left: 0 };
        let mut s = Sim::new(make_level(|t, _, w| t[11 * w + 9] = 2), info(&[deadly]));
        let mut result = None;
        let mut frozen = 0;
        for _ in 0..200 {
            let e = s.step(input::RIGHT);
            if s.keen().think == Think::KeenDying && s.keen().vy == 0 {
                frozen += 1;
            }
            if e.result.is_some() {
                result = e.result;
                break;
            }
        }
        assert_eq!(result, Some(LevelResult::Died));
        assert!((33..=35).contains(&frozen), "200 tics frozen, got {frozen} frames");
    }

    #[test]
    fn exit_door_walks_keen_out() {
        let exit = TileInfo { frames: 1, behaviour: 17, top: 0, right: 0, bottom: 0, left: 0 };
        let mut s = Sim::new(
            make_level(|t, _, w| {
                t[10 * w + 12] = 2;
                t[11 * w + 12] = 2;
            }),
            info(&[exit]),
        );
        let mut result = None;
        for _ in 0..200 {
            if let Some(r) = s.step(input::RIGHT).result {
                result = Some(r);
                break;
            }
        }
        assert_eq!(result, Some(LevelResult::Done));
    }

    #[test]
    fn butler_turns_at_ledges() {
        let level = make_level(|t, o, w| {
            for x in 20..26 {
                t[6 * w + x] = 1;
            }
            o[4 * w + 22] = 4;
        });
        let mut s = Sim::new(level, info(&[]));
        s.run(0, 300);
        let b = s.world.objects().iter().find(|o| o.kind == kind::BUTLER).unwrap();
        assert!(b.y < 6 * TILE_U, "the Butler stays on its platform");
    }

    #[test]
    fn map_walks_four_pixels_and_enters_with_a_button() {
        let level = make_level(|_, o, w| o[10 * w + 9] = 3);
        let mut world = World::new_map(&level, &graphics(), 0, None);
        let (mut lv, inf) = (level.clone(), vec![TileInfo::default(); 2]);
        let (mut inv, mut rng) = (Inventory::default(), Rng::with_table([0; 256]));
        let x0 = world.keen().x;
        world.step(input::RIGHT, &mut lv, &inf, &mut inv, &mut rng);
        assert_eq!(world.keen().x - x0, 0x400, "4 px per frame");
        for _ in 0..12 {
            world.step(input::RIGHT, &mut lv, &inf, &mut inv, &mut rng);
        }
        assert_eq!(world.step(input::UP, &mut lv, &inf, &mut inv, &mut rng).map_code, None, "Up does not enter");
        let code = world.step(input::JUMP, &mut lv, &inf, &mut inv, &mut rng).map_code;
        assert_eq!(code, Some(3));
    }

    #[test]
    fn map_gates_block() {
        let level = make_level(|_, o, w| {
            for y in 0..20 {
                o[y * w + 9] = 0x8001;
            }
        });
        let mut world = World::new_map(&level, &graphics(), 0, None);
        let (mut lv, inf) = (level.clone(), vec![TileInfo::default(); 2]);
        let (mut inv, mut rng) = (Inventory::default(), Rng::with_table([0; 256]));
        for _ in 0..30 {
            world.step(input::RIGHT, &mut lv, &inf, &mut inv, &mut rng);
        }
        assert!(world.keen().bbox()[2] < 9 * TILE_U, "the gate column blocks Keen");
    }

    #[test]
    fn rng_upto_stays_in_range() {
        let mut rng = Rng::with_table([0; 256]);
        for n in [1, 0x80, 300, 255] {
            for _ in 0..500 {
                let r = rng.upto(n);
                assert!((0..=n).contains(&r), "{r} > {n}");
            }
        }
    }
}
