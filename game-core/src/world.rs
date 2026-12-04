//! Gameplay simulation: the player, enemies, platformer physics and
//! tile-accurate collision. Positions are in world pixels. The simulation runs
//! at the fixed tick rate the shell drives, so behaviour is reproducible on one
//! platform.
//!
//! Collision uses the executable's per-tile edge flags (see
//! [`crate::formats::TileInfo`]): a tile's `top` flag makes its top edge a
//! floor, `left`/`right` make its sides walls, `bottom` a ceiling. A
//! fully-solid tile blocks on all four; a one-way platform sets only `top`.
//!
//! The physics (gravity, speeds, jump impulse) and the enemy AI are a hand-
//! tuned platformer feel, not the original executable's exact behaviour;
//! matching those needs reverse-engineering and is a later refinement. Enemies
//! here all use a walk-and-turn AI (turning at walls and ledges); the real
//! Gargs, Vorticons and robots differ.

use crate::formats::{Graphics, Level, TileInfo};
use crate::{input, TILE};

const GRAVITY: f32 = 0.5;
const MAX_FALL: f32 = 9.0;
const WALK_SPEED: f32 = 2.0;
const JUMP_VELOCITY: f32 = -7.5;
const POGO_VELOCITY: f32 = -8.5; // a plain pogo bounce, higher than a jump
const POGO_HIGH: f32 = -11.0; // holding Jump bounces higher still
const SHOT_SPEED: f32 = 6.0;
const START_AMMO: u32 = 5;
const DEATH_JUMP: f32 = -8.0; // the upward kick of Keen's death leap
const DEATH_FALL: f32 = 200.0; // fall this far below the death point, then respawn

const T: f32 = TILE as f32;
const EPS: f32 = 0.001;

/// Keen's start marker in the object (sprite) plane.
pub const OBJECT_KEEN_START: u16 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    Left,
    Right,
}

/// A platforming level (gravity, enemies, shooting) or the overworld map
/// (free four-directional walking, level entrances, no gravity).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldKind {
    Level,
    Map,
}

#[derive(Clone, Copy)]
enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

/// The player (Commander Keen). Position is the collision box's top-left corner.
pub struct Player {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub w: f32,
    pub h: f32,
    pub off_x: f32,
    pub off_y: f32,
    pub facing: Facing,
    pub on_ground: bool,
    pub anim: u32,
    pub alive: bool,
}

/// An enemy actor driven by a per-species AI.
pub struct Actor {
    pub kind: u16,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub w: f32,
    pub h: f32,
    pub off_x: f32,
    pub off_y: f32,
    pub facing: Facing,
    pub on_ground: bool,
    pub anim: u32,
    pub alive: bool,
    right_base: &'static str,
    left_base: &'static str,
    stand: &'static str,
    frames: u32,
    speed: f32,
    /// Shots still needed to kill it (ignored when `immortal`).
    hp: u8,
    /// Keen's raygun cannot kill it (robots) — the bolt just stops.
    immortal: bool,
    /// Touching it kills Keen.
    lethal: bool,
    /// Push Keen along its facing on contact (Butler Robot) instead of killing.
    pushes: bool,
    /// Upward velocity of its periodic hop (0 = never jumps).
    jump_vel: f32,
    /// Chase Keen when he is near and roughly level (Garg).
    charges: bool,
    /// Faster walk once it sees Keen on its row (Vorticon); 0 = no change.
    sight_speed: f32,
    /// Fire a lethal bolt at Keen when roughly level (Tank Robot).
    shoots: bool,
    /// Counts down to the next hop or shot.
    timer: u32,
    /// Killed: it now lies as a corpse / plays its death animation, harmless.
    dead: bool,
    /// Sprite base for the death/corpse frames (e.g. "YORPCORPSE", "VORTDIE").
    death_base: &'static str,
    /// Number of death frames; the animation advances to the last and holds.
    death_n: u8,
}

/// A raygun shot travelling horizontally.
pub struct Shot {
    pub x: f32,
    pub y: f32,
    vx: f32,
    pub w: f32,
    pub h: f32,
    life: u32,
}

/// The reverse-engineered behaviour of one Keen 1 creature, keyed by its
/// sprite-plane object code. Codes were identified by cross-referencing each
/// level's code counts against the KeenWiki level descriptions:
///   1=Yorp, 2=Garg, 3=Vorticon, 4=Butler Robot, 5=Tank Robot.
/// Behaviours (contact harm, shots-to-kill, jumps, charging, the Tank's bolt)
/// come from the KeenWiki creature pages. Pat Pats are tile hazards, not sprite
/// objects, and codes 6/9/10/23/144 are rare non-creature markers left inert.
#[derive(Clone, Copy)]
struct Profile {
    right: &'static str,
    left: &'static str,
    stand: &'static str,
    frames: u32,
    speed: f32,
    hp: u8,
    immortal: bool,
    lethal: bool,
    pushes: bool,
    jump_vel: f32,
    charges: bool,
    sight_speed: f32,
    shoots: bool,
    death_base: &'static str,
    death_n: u8,
}

fn species(kind: u16) -> Option<Profile> {
    let base = Profile {
        right: "",
        left: "",
        stand: "",
        frames: 2,
        speed: 1.0,
        hp: 1,
        immortal: false,
        lethal: true,
        pushes: false,
        jump_vel: 0.0,
        charges: false,
        sight_speed: 0.0,
        shoots: false,
        death_base: "",
        death_n: 0,
    };
    Some(match kind {
        // Yorp: slow, harmless to touch, dies in one shot, makes small hops.
        1 => Profile {
            right: "YORPRIGHT", left: "YORPLEFT", stand: "YORPSTAND1",
            frames: 2, speed: 0.5, lethal: false, jump_vel: -3.5,
            death_base: "YORPCORPSE", death_n: 2, ..base
        },
        // Garg: fast, deadly, charges at Keen when near; dies in one shot.
        2 => Profile {
            right: "GARGRIGHT", left: "GARGLEFT", stand: "GARGSTAND1",
            frames: 2, speed: 1.1, charges: true,
            death_base: "GARGCORPSE", death_n: 2, ..base
        },
        // Vorticon: deadly, jumps high, speeds up on sight, takes four shots.
        3 => Profile {
            right: "VORTRIGHT", left: "VORTLEFT", stand: "VORTSTAND1",
            frames: 4, speed: 1.0, hp: 4, jump_vel: -8.0, sight_speed: 1.7,
            death_base: "VORTDIE", death_n: 6, ..base
        },
        // Butler Robot: indestructible, harmless but shoves Keen along its path.
        4 => Profile {
            right: "CANRIGHT", left: "CANLEFT", stand: "CANSTAND1",
            frames: 4, speed: 0.8, immortal: true, lethal: false, pushes: true, ..base
        },
        // Tank Robot: indestructible, fires a deadly bolt when level with Keen.
        5 => Profile {
            right: "TANKRIGHT", left: "TANKLEFT", stand: "TANKSTAND1",
            frames: 4, speed: 0.5, immortal: true, lethal: false, shoots: true, ..base
        },
        _ => return None,
    })
}

impl Actor {
    pub fn sprite_name(&self) -> String {
        if self.dead {
            // Advance through the death frames once, then hold on the last.
            let last = self.death_n.saturating_sub(1) as u32;
            let frame = (self.anim / 6).min(last) + 1;
            return format!("{}{frame}", self.death_base);
        }
        if self.vx == 0.0 {
            return self.stand.to_string();
        }
        let base = match self.facing {
            Facing::Right => self.right_base,
            Facing::Left => self.left_base,
        };
        let frame = (self.anim / 8) % self.frames + 1;
        format!("{base}{frame}")
    }

    pub fn sprite_pos(&self) -> (f32, f32) {
        (self.x - self.off_x, self.y - self.off_y)
    }
}

/// Something the player touched this tick that the owner must react to.
#[derive(Debug, Default, Clone, Copy)]
pub struct StepEvents {
    pub picked_up: [Option<(usize, i16)>; 8],
    pub picked_count: usize,
    pub reached_exit: bool,
    pub died: bool,
    pub jumped: bool,
    pub fired: bool,
    pub hit_enemy: bool,
    pub hit_wall: bool,
    /// Keen's death leap just began (play the death sound once).
    pub death_started: bool,
    /// On the overworld map: the level the player just chose to enter (1..=16).
    pub enter_level: Option<u8>,
    /// Level cells of keycard doors just opened (to clear from the tile map).
    pub opened_doors: [Option<usize>; 8],
    pub opened_count: usize,
}

/// The gameplay state for one level.
pub struct World {
    pub player: Player,
    kind: WorldKind,
    actors: Vec<Actor>,
    shots: Vec<Shot>,
    /// Bolts fired by Tank Robots; lethal to Keen.
    enemy_shots: Vec<Shot>,
    /// While true, Keen is in his death leap (no control, no collision); the
    /// life is lost only when the leap carries him off-screen.
    dying: bool,
    /// The y Keen died at, so the leap can fall a full screen below it.
    death_y0: f32,
    ammo: u32,
    has_pogo: bool,
    pogo: bool,
    /// Facing on the overworld map: 0=down, 1=up, 2=left, 3=right.
    map_dir: u8,
    /// Frames left showing Keen's firing pose after a shot.
    shoot_display: u32,
    prev_input: u32,
    spawn_x: f32,
    spawn_y: f32,
}

impl World {
    /// Create a world for `level`, spawning Keen at object code 255 and an enemy
    /// for each recognised actor code, sizing collision boxes from `graphics`.
    /// Build a platforming level (enemies, gravity, shooting).
    pub fn new(level: &Level, graphics: &Graphics) -> World {
        Self::build(level, graphics, WorldKind::Level)
    }

    /// Build the overworld map: Keen at object code 255, no enemies, no gravity;
    /// info-plane codes 1..=16 are level entrances read live during stepping.
    pub fn new_map(level: &Level, graphics: &Graphics) -> World {
        Self::build(level, graphics, WorldKind::Map)
    }

    fn build(level: &Level, graphics: &Graphics, kind: WorldKind) -> World {
        let keen_hitbox = graphics.sprite("KEENWALKR1").map(|s| s.hitbox).unwrap_or([4.0, 1.0, 11.0, 23.0]);
        let (mut cx, mut cy) = (level.width / 2, level.height / 2);
        let mut actors = Vec::new();

        for (i, &obj) in level.objects.iter().enumerate() {
            let (ox, oy) = (i % level.width, i / level.width);
            if obj == OBJECT_KEEN_START {
                cx = ox;
                cy = oy;
            } else if kind == WorldKind::Level {
                if let Some(p) = species(obj) {
                let (right, left, stand, frames, speed) = (p.right, p.left, p.stand, p.frames, p.speed);
                let s = graphics.sprite(stand);
                let (w, h, hb) = s
                    .map(|s| (s.width as f32, s.height as f32, s.hitbox))
                    .unwrap_or((16.0, 24.0, [2.0, 2.0, 14.0, 22.0]));
                let bw = (hb[2] - hb[0]).max(1.0);
                let bh = (hb[3] - hb[1]).max(1.0);
                // Rest the actor's feet on the bottom of its marked tile.
                let x = (ox * TILE) as f32 + (T - bw) / 2.0;
                let y = ((oy + 1) * TILE) as f32 - bh;
                let _ = (w, h);
                actors.push(Actor {
                    kind: obj,
                    x,
                    y,
                    vx: 0.0,
                    vy: 0.0,
                    w: bw,
                    h: bh,
                    off_x: hb[0],
                    off_y: hb[1],
                    facing: Facing::Left,
                    on_ground: false,
                    anim: 0,
                    alive: true,
                    right_base: right,
                    left_base: left,
                    stand,
                    frames,
                    speed,
                    hp: p.hp,
                    immortal: p.immortal,
                    lethal: p.lethal,
                    pushes: p.pushes,
                    jump_vel: p.jump_vel,
                    charges: p.charges,
                    sight_speed: p.sight_speed,
                    shoots: p.shoots,
                    // Stagger initial hop/shot timers so a row of actors doesn't
                    // act in lockstep.
                    timer: 40 + (i as u32 * 17) % 50,
                    dead: false,
                    death_base: p.death_base,
                    death_n: p.death_n,
                });
                }
            }
        }

        let w = (keen_hitbox[2] - keen_hitbox[0]).max(1.0);
        let full_h = (keen_hitbox[3] - keen_hitbox[1]).max(1.0);
        // On the overworld Keen clips as roughly one tile so he fits through the
        // narrow paths; his full platforming box is 22px tall and would not.
        let (h, off_y) = match kind {
            WorldKind::Level => (full_h, keen_hitbox[1]),
            WorldKind::Map => (14.0, keen_hitbox[1] + full_h - 14.0),
        };
        let x = (cx * TILE) as f32 + (T - w) / 2.0;
        let y = (cy * TILE) as f32;
        let player = Player {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            w,
            h,
            off_x: keen_hitbox[0],
            off_y,
            facing: Facing::Right,
            on_ground: false,
            anim: 0,
            alive: true,
        };
        World {
            player,
            kind,
            actors,
            shots: Vec::new(),
            enemy_shots: Vec::new(),
            dying: false,
            death_y0: 0.0,
            ammo: START_AMMO,
            has_pogo: false,
            pogo: false,
            map_dir: 0,
            shoot_display: 0,
            prev_input: 0,
            spawn_x: x,
            spawn_y: y,
        }
    }

    /// Seed carried-over ammo when entering a level.
    pub fn set_ammo(&mut self, ammo: u32) {
        self.ammo = ammo;
    }

    /// Allow pogo bouncing (the player already owns the pogo stick).
    pub fn grant_pogo(&mut self) {
        self.has_pogo = true;
    }

    /// Whether the pogo stick is currently active (bouncing).
    pub fn pogo_active(&self) -> bool {
        self.pogo
    }

    pub fn actors(&self) -> &[Actor] {
        &self.actors
    }

    pub fn enemy_shots(&self) -> &[Shot] {
        &self.enemy_shots
    }

    pub fn shots(&self) -> &[Shot] {
        &self.shots
    }

    pub fn ammo(&self) -> u32 {
        self.ammo
    }

    /// Advance one tick. Returns what the player touched.
    pub fn step(&mut self, input: u32, level: &Level, info: &[TileInfo], keys: [bool; 4]) -> StepEvents {
        if self.kind == WorldKind::Map {
            return self.map_step(input, level, info);
        }
        let mut events = StepEvents::default();

        // Keen's death leap: he kicks up, then falls (no control, no collision,
        // the rest of the world frozen) until he drops a screen below where he
        // died, at which point the life is lost and he respawns.
        if self.dying {
            self.player.vy = (self.player.vy + GRAVITY).min(MAX_FALL);
            self.player.y += self.player.vy;
            self.player.anim = self.player.anim.wrapping_add(1);
            if self.player.y - self.death_y0 > DEATH_FALL {
                self.dying = false;
                self.respawn();
                events.died = true;
            }
            return events;
        }

        self.shoot_display = self.shoot_display.saturating_sub(1);

        // --- player ---
        let left = input & input::LEFT != 0;
        let right = input & input::RIGHT != 0;
        let down = input & input::DOWN != 0;
        let jump = input & input::JUMP != 0;
        let jump_pressed = jump && (self.prev_input & input::JUMP == 0);
        let fire_pressed = (input & input::FIRE != 0) && (self.prev_input & input::FIRE == 0);
        self.prev_input = input;

        // Down+Jump toggles the pogo stick once owned; that press is not a jump.
        let pogo_toggle = self.has_pogo && down && jump_pressed;
        if pogo_toggle {
            self.pogo = !self.pogo;
        }
        let pogo = self.pogo;

        let p = &mut self.player;
        p.vx = match (left, right) {
            (true, false) => -WALK_SPEED,
            (false, true) => WALK_SPEED,
            _ => 0.0,
        };
        if left && !right {
            p.facing = Facing::Left;
        } else if right && !left {
            p.facing = Facing::Right;
        }
        if pogo {
            // Bounce automatically off the ground; holding Jump bounces higher.
            if p.on_ground {
                p.vy = if jump { POGO_HIGH } else { POGO_VELOCITY };
                p.on_ground = false;
                events.jumped = true;
            }
        } else if jump_pressed && !pogo_toggle && p.on_ground {
            p.vy = JUMP_VELOCITY;
            p.on_ground = false;
            events.jumped = true;
        }
        p.vy = (p.vy + GRAVITY).min(MAX_FALL);
        let dx = p.vx;
        move_x(&mut p.x, p.y, &mut p.vx, p.w, p.h, dx, level, info);
        let dy = p.vy;
        p.on_ground = move_y(p.x, &mut p.y, &mut p.vy, p.w, p.h, dy, level, info);
        if p.vx != 0.0 && p.on_ground {
            p.anim = p.anim.wrapping_add(1);
        }

        // --- shooting ---
        if fire_pressed && self.ammo > 0 {
            self.ammo -= 1;
            let p = &self.player;
            let dir = if p.facing == Facing::Right { 1.0 } else { -1.0 };
            let sx = if dir > 0.0 { p.x + p.w } else { p.x - 8.0 };
            self.shots.push(Shot { x: sx, y: p.y + 6.0, vx: dir * SHOT_SPEED, w: 8.0, h: 4.0, life: 110 });
            events.fired = true;
            self.shoot_display = 8; // hold the firing pose briefly

        }

        // --- enemies and shots ---
        let keen = (self.player.x, self.player.y);
        step_actors(&mut self.actors, level, info, keen);
        step_shots(&mut self.shots, &mut self.actors, level, info, &mut events);

        // Tank Robots fire a bolt at Keen when he is roughly on their row.
        for a in self.actors.iter_mut() {
            if !a.shoots {
                continue;
            }
            a.timer = a.timer.saturating_sub(1);
            if a.timer == 0 {
                a.timer = 70;
                if (a.y - keen.1).abs() < T && (a.x - keen.0).abs() < SIGHT_X {
                    let dir = if keen.0 < a.x { -1.0 } else { 1.0 };
                    a.facing = if dir < 0.0 { Facing::Left } else { Facing::Right };
                    let sx = if dir > 0.0 { a.x + a.w } else { a.x - 8.0 };
                    self.enemy_shots.push(Shot {
                        x: sx, y: a.y + a.h / 2.0 - 2.0, vx: dir * SHOT_SPEED,
                        w: 8.0, h: 4.0, life: 150,
                    });
                }
            }
        }
        // Advance enemy bolts; a bolt that reaches Keen kills him.
        step_enemy_shots(&mut self.enemy_shots, &self.player, level, info, &mut events);
        // Corpses stay on the ground (not removed), so no retain here.

        // --- interactions ---
        self.scan_tiles(level, info, &mut events);
        self.detect_doors(level, info, keys, &mut events);
        for item in events.picked_up.iter().take(events.picked_count).flatten() {
            if item.1 == 15 {
                self.ammo += 5; // raygun
            }
        }
        let pb = (self.player.x, self.player.y, self.player.w, self.player.h);
        let mut push: f32 = 0.0;
        for a in &self.actors {
            if a.dead || !overlap(pb.0, pb.1, pb.2, pb.3, a.x, a.y, a.w, a.h) {
                continue;
            }
            if a.lethal {
                events.died = true;
            } else if a.pushes {
                // A Butler Robot shoves Keen along its heading (and can push him
                // into a pit) instead of harming him directly.
                push += if a.facing == Facing::Right { 1.5 } else { -1.5 };
            }
        }
        if push != 0.0 && !events.died {
            let p = &mut self.player;
            let mut v = 0.0;
            move_x(&mut p.x, p.y, &mut v, p.w, p.h, push, level, info);
        }
        if events.died {
            // Don't die instantly: start the death leap. The life is lost when
            // the leap finishes (handled at the top of the next steps).
            self.dying = true;
            self.death_y0 = self.player.y;
            self.player.vx = 0.0;
            self.player.vy = DEATH_JUMP;
            self.player.on_ground = false;
            events.death_started = true;
            events.died = false;
        }
        events
    }

    /// Overworld movement: free four-directional walking blocked by solid
    /// tiles, no gravity. Pressing Up or Jump on a level entrance (info-plane
    /// code 1..=16) chooses that level.
    fn map_step(&mut self, input: u32, level: &Level, info: &[TileInfo]) -> StepEvents {
        let mut events = StepEvents::default();
        let left = input & input::LEFT != 0;
        let right = input & input::RIGHT != 0;
        let up = input & input::UP != 0;
        let down = input & input::DOWN != 0;
        // Either button held enters a level; Up does not (KEEN1.EXE FUN_a838).
        let enter = input & (input::JUMP | input::FIRE) != 0;
        self.prev_input = input;

        let vx = match (left, right) {
            (true, false) => -WALK_SPEED,
            (false, true) => WALK_SPEED,
            _ => 0.0,
        };
        let vy = match (up, down) {
            (true, false) => -WALK_SPEED,
            (false, true) => WALK_SPEED,
            _ => 0.0,
        };
        // Face the way Keen is walking (horizontal wins over vertical).
        if vx < 0.0 {
            self.player.facing = Facing::Left;
            self.map_dir = 2;
        } else if vx > 0.0 {
            self.player.facing = Facing::Right;
            self.map_dir = 3;
        } else if vy < 0.0 {
            self.map_dir = 1;
        } else if vy > 0.0 {
            self.map_dir = 0;
        }
        let p = &mut self.player;
        p.vx = vx;
        move_x(&mut p.x, p.y, &mut p.vx, p.w, p.h, vx, level, info);
        p.vy = vy;
        move_y(p.x, &mut p.y, &mut p.vy, p.w, p.h, vy, level, info);
        p.on_ground = true; // keep the walking pose, never the jump pose
        if vx != 0.0 || vy != 0.0 {
            p.anim = p.anim.wrapping_add(1);
        }

        // A level entrance under Keen. Gate cells carry bit 15; the level is the
        // low byte.
        if enter {
            let x0 = (p.x / T).floor() as i32;
            let x1 = ((p.x + p.w - 1.0) / T).floor() as i32;
            let y0 = (p.y / T).floor() as i32;
            let y1 = ((p.y + p.h - 1.0) / T).floor() as i32;
            'find: for cy in y0..=y1 {
                for cx in x0..=x1 {
                    if cx < 0 || cy < 0 || cx >= level.width as i32 || cy >= level.height as i32 {
                        continue;
                    }
                    let code = level.objects[(cy as usize) * level.width + cx as usize] & 0xff;
                    if (1..=16).contains(&code) {
                        events.enter_level = Some(code as u8);
                        break 'find;
                    }
                }
            }
        }
        events
    }

    /// Open a keycard door when Keen is up against it and holds the matching
    /// key: records the whole vertical run of door tiles to be cleared.
    fn detect_doors(&self, level: &Level, info: &[TileInfo], keys: [bool; 4], events: &mut StepEvents) {
        let p = &self.player;
        let w = level.width as i32;
        let h = level.height as i32;
        let m = 3.0; // reach a few pixels into an adjacent door
        let x0 = ((p.x - m) / T).floor() as i32;
        let x1 = ((p.x + p.w - 1.0 + m) / T).floor() as i32;
        let y0 = ((p.y - m) / T).floor() as i32;
        let y1 = ((p.y + p.h - 1.0 + m) / T).floor() as i32;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                let Some(beh) = door_behaviour(level, info, cx, cy) else { continue };
                if !keys[(beh - 2) as usize] {
                    continue;
                }
                // Walk to the top of this door's vertical run, then clear down.
                let mut top = cy;
                while top > 0 && door_behaviour(level, info, cx, top - 1) == Some(beh) {
                    top -= 1;
                }
                let mut yy = top;
                while yy < h && door_behaviour(level, info, cx, yy) == Some(beh) {
                    let cell = (yy * w + cx) as usize;
                    let already = events.opened_doors[..events.opened_count].iter().any(|&c| c == Some(cell));
                    if !already && events.opened_count < events.opened_doors.len() {
                        events.opened_doors[events.opened_count] = Some(cell);
                        events.opened_count += 1;
                    }
                    yy += 1;
                }
            }
        }
    }

    fn scan_tiles(&self, level: &Level, info: &[TileInfo], events: &mut StepEvents) {
        let p = &self.player;
        let x0 = (p.x / T).floor() as i32;
        let x1 = ((p.x + p.w - 1.0) / T).floor() as i32;
        let y0 = (p.y / T).floor() as i32;
        let y1 = ((p.y + p.h - 1.0) / T).floor() as i32;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                if cx < 0 || cy < 0 || cx >= level.width as i32 || cy >= level.height as i32 {
                    continue;
                }
                let cell = (cy as usize) * level.width + cx as usize;
                let Some(ti) = info.get(level.tiles[cell] as usize) else { continue };
                match ti.behaviour {
                    1 => events.died = true,
                    17 => events.reached_exit = true,
                    b @ (6..=16 | 18..=21) => {
                        if events.picked_count < events.picked_up.len() {
                            events.picked_up[events.picked_count] = Some((cell, b));
                            events.picked_count += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn respawn(&mut self) {
        let p = &mut self.player;
        p.x = self.spawn_x;
        p.y = self.spawn_y;
        p.vx = 0.0;
        p.vy = 0.0;
        p.on_ground = false;
        p.alive = true;
        self.shots.clear();
        self.enemy_shots.clear();
    }

    /// Whether Keen is mid death-leap (the shell freezes the camera).
    pub fn is_dying(&self) -> bool {
        self.dying
    }

    pub fn sprite_name(&self) -> String {
        let p = &self.player;
        if self.dying {
            // Keen's two-frame "shocked and falling" death pose.
            return format!("KEENISDEAD{}", (p.anim / 6) % 2 + 1);
        }
        // On the overworld, use the dedicated four-direction map sprites.
        if self.kind == WorldKind::Map {
            let d = match self.map_dir {
                1 => 'U',
                2 => 'L',
                3 => 'R',
                _ => 'D',
            };
            let frame = if p.vx != 0.0 || p.vy != 0.0 { (p.anim / 6) % 4 + 1 } else { 1 };
            return format!("MAPKEEN{d}{frame}");
        }
        let dir = match p.facing {
            Facing::Right => 'R',
            Facing::Left => 'L',
        };
        // Briefly strike the firing pose after a shot (while on the ground).
        if self.shoot_display > 0 && p.on_ground {
            return format!("KEENSHOOT{dir}");
        }
        // On the pogo stick Keen holds a two-frame bouncing pose.
        if self.pogo {
            return format!("KEENPOGO{dir}{}", (p.anim / 6) % 2 + 1);
        }
        if !p.on_ground {
            format!("KEENJUMP{dir}{}", if p.vy < 0.0 { 1 } else { 4 })
        } else if p.vx != 0.0 {
            let frame = (p.anim / 6) % 4 + 1;
            format!("KEENWALK{dir}{frame}")
        } else {
            format!("KEENWALK{dir}1")
        }
    }

    pub fn sprite_pos(&self) -> (f32, f32) {
        (self.player.x - self.player.off_x, self.player.y - self.player.off_y)
    }
}

/// Step every enemy: gravity, walk in the facing direction, turn at walls and
/// at ledges so they stay on their platform.
const GARG_AGGRO_X: f32 = 6.0 * T; // how close Keen must be for a Garg to charge
const SIGHT_X: f32 = 8.0 * T; // how far a Vorticon spots Keen on its row

fn step_actors(actors: &mut [Actor], level: &Level, info: &[TileInfo], player: (f32, f32)) {
    for a in actors.iter_mut() {
        a.vy = (a.vy + GRAVITY).min(MAX_FALL);

        // A corpse only falls to the ground and plays out its death frames.
        if a.dead {
            let dy = a.vy;
            a.on_ground = move_y(a.x, &mut a.y, &mut a.vy, a.w, a.h, dy, level, info);
            a.vx = 0.0;
            a.anim = a.anim.wrapping_add(1);
            continue;
        }

        let level_with_keen = (a.y - player.1).abs() < T;
        let sees_keen = level_with_keen && (a.x - player.0).abs() < SIGHT_X;
        // Gargs charge when Keen is near; a Vorticon that spots Keen on its row
        // turns to chase him. Either way the walk-and-turn below still keeps the
        // actor off ledges and out of walls. Yorps and robots just patrol.
        let aggro = (a.charges && level_with_keen && (a.x - player.0).abs() < GARG_AGGRO_X)
            || (a.sight_speed > 0.0 && sees_keen);
        if aggro {
            a.facing = if player.0 < a.x { Facing::Left } else { Facing::Right };
        }

        let dir = match a.facing {
            Facing::Right => 1.0,
            Facing::Left => -1.0,
        };

        // Turn around before stepping off a ledge (only when grounded).
        if a.on_ground {
            let ahead_x = if dir > 0.0 { a.x + a.w } else { a.x - 1.0 };
            let foot_cell_x = (ahead_x / T).floor() as i32;
            let below_cell_y = ((a.y + a.h) / T).floor() as i32;
            if !edge_solid(level, info, foot_cell_x, below_cell_y, Edge::Top) {
                a.facing = flip(a.facing);
            }
        }

        let dir = match a.facing {
            Facing::Right => 1.0,
            Facing::Left => -1.0,
        };
        // A Vorticon runs faster once it has Keen in sight.
        let speed = if a.sight_speed > 0.0 && sees_keen { a.sight_speed } else { a.speed };
        a.vx = dir * speed;
        let before = a.x;
        let dx = a.vx;
        move_x(&mut a.x, a.y, &mut a.vx, a.w, a.h, dx, level, info);
        if (a.x - before).abs() < speed - EPS {
            a.facing = flip(a.facing); // hit a wall
        }

        // Jumpers hop on a timer while grounded: Yorps make little hops, a
        // Vorticon springs high. Shooters (Tanks) keep their timer for firing,
        // handled in World::step.
        if a.jump_vel < 0.0 && a.on_ground {
            a.timer = a.timer.saturating_sub(1);
            if a.timer == 0 {
                a.vy = a.jump_vel;
                a.timer = 90;
            }
        }

        let dy = a.vy;
        a.on_ground = move_y(a.x, &mut a.y, &mut a.vy, a.w, a.h, dy, level, info);
        a.anim = a.anim.wrapping_add(1);
    }
}

/// Advance shots: travel horizontally, expire with age, vanish on a solid tile,
/// and kill the first enemy they overlap.
fn step_shots(shots: &mut Vec<Shot>, actors: &mut [Actor], level: &Level, info: &[TileInfo], events: &mut StepEvents) {
    let mut kept = Vec::with_capacity(shots.len());
    for mut shot in shots.drain(..) {
        shot.x += shot.vx;
        if shot.life == 0 {
            continue;
        }
        shot.life -= 1;

        let cx = ((shot.x + shot.w / 2.0) / T).floor() as i32;
        let cy = ((shot.y + shot.h / 2.0) / T).floor() as i32;
        let into = if shot.vx > 0.0 { Edge::Left } else { Edge::Right };
        if edge_solid(level, info, cx, cy, into) {
            events.hit_wall = true;
            continue;
        }

        let mut hit = false;
        for a in actors.iter_mut() {
            if !a.dead && overlap(shot.x, shot.y, shot.w, shot.h, a.x, a.y, a.w, a.h) {
                hit = true;
                // Robots are indestructible — the bolt stops but they live on.
                // Everything else loses a hit point and dies at zero (a Yorp or
                // Garg in one shot, a Vorticon in four), leaving a corpse.
                if !a.immortal {
                    a.hp = a.hp.saturating_sub(1);
                    if a.hp == 0 {
                        a.dead = true;
                        a.anim = 0; // restart for the death animation
                    }
                }
                break;
            }
        }
        if hit {
            events.hit_enemy = true;
            continue;
        }
        kept.push(shot);
    }
    *shots = kept;
}

/// Advance Tank bolts: travel horizontally, expire with age, vanish on a solid
/// tile, and kill Keen on contact.
fn step_enemy_shots(shots: &mut Vec<Shot>, player: &Player, level: &Level, info: &[TileInfo], events: &mut StepEvents) {
    let mut kept = Vec::with_capacity(shots.len());
    for mut shot in shots.drain(..) {
        shot.x += shot.vx;
        if shot.life == 0 {
            continue;
        }
        shot.life -= 1;

        let cx = ((shot.x + shot.w / 2.0) / T).floor() as i32;
        let cy = ((shot.y + shot.h / 2.0) / T).floor() as i32;
        let into = if shot.vx > 0.0 { Edge::Left } else { Edge::Right };
        if edge_solid(level, info, cx, cy, into) {
            continue;
        }
        if overlap(shot.x, shot.y, shot.w, shot.h, player.x, player.y, player.w, player.h) {
            events.died = true;
            continue;
        }
        kept.push(shot);
    }
    *shots = kept;
}

fn flip(f: Facing) -> Facing {
    match f {
        Facing::Left => Facing::Right,
        Facing::Right => Facing::Left,
    }
}

fn overlap(ax: f32, ay: f32, aw: f32, ah: f32, bx: f32, by: f32, bw: f32, bh: f32) -> bool {
    ax < bx + bw && ax + aw > bx && ay < by + bh && ay + ah > by
}

/// Is the given tile edge solid? Out-of-map is a wall on the sides and a floor
/// below; above the map is open sky.
/// The keycard-door behaviour (2..=5) of the tile at (`cx`, `cy`), if any.
fn door_behaviour(level: &Level, info: &[TileInfo], cx: i32, cy: i32) -> Option<i16> {
    if cx < 0 || cy < 0 || cx >= level.width as i32 || cy >= level.height as i32 {
        return None;
    }
    let beh = info.get(level.tiles[(cy as usize) * level.width + cx as usize] as usize)?.behaviour;
    (2..=5).contains(&beh).then_some(beh)
}

fn edge_solid(level: &Level, info: &[TileInfo], cx: i32, cy: i32, edge: Edge) -> bool {
    if cy < 0 {
        return false;
    }
    if cx < 0 || cx >= level.width as i32 || cy >= level.height as i32 {
        return true;
    }
    let Some(ti) = info.get(level.tiles[(cy as usize) * level.width + cx as usize] as usize) else {
        return false;
    };
    // Keycard doors (behaviours 2..=5) block from every side until opened (their
    // raw collision flags are only top/bottom, so the engine special-cases them).
    if (2..=5).contains(&ti.behaviour) {
        return true;
    }
    match edge {
        Edge::Top => ti.top > 0,
        Edge::Right => ti.right > 0,
        Edge::Bottom => ti.bottom > 0,
        Edge::Left => ti.left > 0,
    }
}

/// Move a box horizontally, stopping its leading edge at the first solid plane.
#[allow(clippy::too_many_arguments)]
fn move_x(x: &mut f32, y: f32, vx: &mut f32, w: f32, h: f32, dx: f32, level: &Level, info: &[TileInfo]) {
    if dx == 0.0 {
        return;
    }
    let y0 = (y / T).floor() as i32;
    let y1 = ((y + h - 1.0) / T).floor() as i32;
    if dx > 0.0 {
        let (r0, r1) = (*x + w, *x + w + dx);
        for c in (r0 / T).floor() as i32..=(r1 / T).floor() as i32 {
            let plane = c as f32 * T;
            if plane >= r0 - EPS
                && plane <= r1 + EPS
                && (y0..=y1).any(|cy| edge_solid(level, info, c, cy, Edge::Left))
            {
                *x = plane - w;
                *vx = 0.0;
                return;
            }
        }
    } else {
        let (l0, l1) = (*x, *x + dx);
        for c in (l1 / T).floor() as i32..=(l0 / T).floor() as i32 {
            let plane = (c + 1) as f32 * T;
            if plane <= l0 + EPS
                && plane >= l1 - EPS
                && (y0..=y1).any(|cy| edge_solid(level, info, c, cy, Edge::Right))
            {
                *x = plane;
                *vx = 0.0;
                return;
            }
        }
    }
    *x += dx;
}

/// Move a box vertically, stopping at the first solid plane. Returns true if it
/// is resting on a floor afterwards.
#[allow(clippy::too_many_arguments)]
fn move_y(x: f32, y: &mut f32, vy: &mut f32, w: f32, h: f32, dy: f32, level: &Level, info: &[TileInfo]) -> bool {
    if dy == 0.0 {
        return false;
    }
    let x0 = (x / T).floor() as i32;
    let x1 = ((x + w - 1.0) / T).floor() as i32;
    if dy > 0.0 {
        let (b0, b1) = (*y + h, *y + h + dy);
        for r in (b0 / T).floor() as i32..=(b1 / T).floor() as i32 {
            let plane = r as f32 * T;
            if plane >= b0 - EPS
                && plane <= b1 + EPS
                && (x0..=x1).any(|cx| edge_solid(level, info, cx, r, Edge::Top))
            {
                *y = plane - h;
                *vy = 0.0;
                return true;
            }
        }
        *y += dy;
        false
    } else {
        let (h0, h1) = (*y, *y + dy);
        for r in (h1 / T).floor() as i32..=(h0 / T).floor() as i32 {
            let plane = (r + 1) as f32 * T;
            if plane <= h0 + EPS
                && plane >= h1 - EPS
                && (x0..=x1).any(|cx| edge_solid(level, info, cx, r, Edge::Bottom))
            {
                *y = plane;
                *vy = 0.0;
                return false;
            }
        }
        *y += dy;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::{Level, Sprite};

    fn sprite(name: &str, w: usize, h: usize, hitbox: [f32; 4]) -> Sprite {
        Sprite { name: name.into(), width: w, height: h, pixels: vec![0; w * h], mask: vec![true; w * h], hitbox }
    }

    fn graphics() -> Graphics {
        use crate::formats::{EgaHeader, Graphics};
        let header = EgaHeader {
            latch_plane: 0, sprite_plane: 0, font_count: 0, font_offset: 0, tile_count: 2,
            tile_offset: 0, bitmap_count: 0, bitmap_offset: 0, sprite_count: 0, sprite_offset: 0,
            compression: 0, bitmaps: vec![], sprites: vec![],
        };
        Graphics {
            header,
            tiles: vec![vec![0; 256], vec![0; 256]],
            sprites: vec![
                sprite("KEENWALKR1", 16, 24, [4.0, 1.0, 11.0, 23.0]),
                sprite("YORPSTAND1", 16, 24, [4.0, 4.0, 11.0, 23.0]),
            ],
            fonts: Vec::new(),
        }
    }

    // A floor along the bottom row; Keen start at (4,2), optional extras.
    fn make_level(extra: impl Fn(&mut Vec<u16>, &mut Vec<u16>, usize)) -> Level {
        let width = 12;
        let height = 7;
        let mut tiles = vec![0u16; width * height];
        for x in 0..width {
            tiles[(height - 1) * width + x] = 1;
        }
        let mut objects = vec![0u16; width * height];
        objects[2 * width + 4] = OBJECT_KEEN_START;
        extra(&mut tiles, &mut objects, width);
        Level { width, height, tiles, objects, header: vec![0; 32], tile_padding: vec![], object_padding: vec![], trailing: vec![] }
    }

    fn info() -> Vec<TileInfo> {
        vec![
            TileInfo::default(),
            TileInfo { frames: 1, behaviour: 0, top: 1, right: 1, bottom: 1, left: 1 },
        ]
    }

    #[test]
    fn spawns_and_lands() {
        let level = make_level(|_, _, _| {});
        let mut world = World::new(&level, &graphics());
        for _ in 0..120 {
            world.step(0, &level, &info(), [false; 4]);
        }
        assert!(world.player.on_ground);
        assert!((world.player.y + world.player.h - (6.0 * 16.0)).abs() < 0.01);
    }

    #[test]
    fn jump_leaves_ground_then_returns() {
        let level = make_level(|_, _, _| {});
        let i = info();
        let mut world = World::new(&level, &graphics());
        for _ in 0..60 {
            world.step(0, &level, &i, [false; 4]);
        }
        world.step(input::JUMP, &level, &i, [false; 4]);
        assert!(!world.player.on_ground);
        for _ in 0..120 {
            world.step(0, &level, &i, [false; 4]);
        }
        assert!(world.player.on_ground);
    }

    #[test]
    fn keycard_door_blocks_then_opens_with_key() {
        // tile 2 is a door (behaviour 2): only top/bottom collision in its info,
        // but edge_solid must still treat it as a full barrier until opened.
        let i = vec![
            TileInfo::default(),
            TileInfo { frames: 1, behaviour: 0, top: 1, right: 1, bottom: 1, left: 1 },
            TileInfo { frames: 1, behaviour: 2, top: 1, right: 0, bottom: 1, left: 0 },
        ];
        let level = make_level(|tiles, _, width| {
            tiles[5 * width + 6] = 2; // a door tile on Keen's row, to his right
        });
        let mut world = World::new(&level, &graphics());
        // Walk right into the door without the key: blocked before column 6.
        for _ in 0..60 {
            world.step(input::RIGHT, &level, &i, [false; 4]);
        }
        assert!(world.player.x < 6.0 * 16.0, "the closed door blocks Keen");
        // With Key 1 (behaviour 18 -> index 0) the door opens.
        let mut opened = false;
        for _ in 0..5 {
            if world.step(input::RIGHT, &level, &i, [true, false, false, false]).opened_count > 0 {
                opened = true;
            }
        }
        assert!(opened, "the matching key opens the door");
    }

    #[test]
    fn yorp_contact_is_harmless() {
        let i = info();
        let level = make_level(|_, o, w| {
            o[5 * w + 4] = 1; // a Yorp in Keen's own column
        });
        let mut world = World::new(&level, &graphics());
        let (mut overlapped, mut died) = (false, false);
        for _ in 0..90 {
            if world.step(0, &level, &i, [false; 4]).died {
                died = true;
            }
            let (a, p) = (&world.actors()[0], &world.player);
            if a.x < p.x + p.w && a.x + a.w > p.x && a.y < p.y + p.h && a.y + a.h > p.y {
                overlapped = true;
            }
        }
        assert!(overlapped, "the Yorp and Keen share space at some point");
        assert!(!died, "touching a Yorp never kills Keen");
    }

    #[test]
    fn vorticon_needs_four_shots_and_robots_are_immortal() {
        let i = info();
        let level = make_level(|_, o, w| {
            o[5 * w + 6] = 3; // Vorticon
            o[5 * w + 8] = 4; // Butler Robot
        });
        let mut world = World::new(&level, &graphics());
        assert_eq!(world.actors()[0].kind, 3);
        assert_eq!(world.actors()[1].kind, 4);
        // Drive shots straight at each actor so the result doesn't hinge on
        // Keen's aim or the Vorticon's chase.
        for n in 1..=4u8 {
            let bolt = |a: &Actor| Shot { x: a.x, y: a.y, vx: SHOT_SPEED, w: a.w, h: a.h, life: 3 };
            let mut shots = vec![bolt(&world.actors()[0]), bolt(&world.actors()[1])];
            let mut ev = StepEvents::default();
            step_shots(&mut shots, &mut world.actors, &level, &i, &mut ev);
            if n < 4 {
                assert!(!world.actors()[0].dead, "Vorticon still up after {n} shot(s)");
            } else {
                assert!(world.actors()[0].dead, "the fourth shot kills the Vorticon");
            }
            assert!(!world.actors()[1].dead, "the Butler Robot is indestructible");
        }
    }

    #[test]
    fn tank_robot_fires_a_deadly_bolt() {
        let i = info();
        let level = make_level(|_, o, w| {
            o[5 * w + 8] = 5; // a Tank Robot to Keen's right, on his row
        });
        let mut world = World::new(&level, &graphics());
        let mut died = false;
        for _ in 0..200 {
            if world.step(0, &level, &i, [false; 4]).died {
                died = true;
                break;
            }
        }
        assert!(died, "the Tank's bolt reaches and kills a standing Keen");
        assert!(!world.enemy_shots().is_empty() || died, "the Tank fired");
    }

    #[test]
    fn stops_at_wall() {
        // Wall column at x=6.
        let level = make_level(|tiles, _, width| {
            for y in 0..7 {
                tiles[y * width + 6] = 1;
            }
        });
        let i = info();
        let mut world = World::new(&level, &graphics());
        for _ in 0..30 {
            world.step(0, &level, &i, [false; 4]);
        }
        for _ in 0..80 {
            world.step(input::RIGHT, &level, &i, [false; 4]);
        }
        assert!(world.player.x + world.player.w <= 96.0 + 0.01);
    }

    #[test]
    fn collects_point_item() {
        // Put a 500-point tile (behaviour 6, non-solid) at Keen's feet cell.
        let level = make_level(|tiles, _, width| {
            tiles[2 * width + 4] = 1 + 0; // leave; we tag a new tile id 2 below
            tiles[3 * width + 4] = 2; // tile id 2 under spawn
        });
        let mut i = info();
        i.push(TileInfo { frames: 1, behaviour: 6, top: 0, right: 0, bottom: 0, left: 0 });
        let mut world = World::new(&level, &graphics());
        let mut got = false;
        for _ in 0..30 {
            let e = world.step(0, &level, &i, [false; 4]);
            if e.picked_count > 0 && e.picked_up[0].map(|(_, b)| b) == Some(6) {
                got = true;
            }
        }
        assert!(got, "should collect the point tile it overlaps");
    }

    #[test]
    fn deadly_tile_kills_and_respawns() {
        let level = make_level(|tiles, _, width| {
            tiles[5 * width + 7] = 2; // a deadly tile on Keen's walking path
        });
        let mut i = info();
        i.push(TileInfo { frames: 1, behaviour: 1, top: 0, right: 0, bottom: 0, left: 0 });
        let mut world = World::new(&level, &graphics());
        let spawn = (world.player.x, world.player.y);
        let (mut started, mut died) = (false, false);
        for _ in 0..200 {
            let e = world.step(input::RIGHT, &level, &i, [false; 4]);
            if e.death_started {
                started = true;
            }
            if e.died {
                died = true;
                break; // respawn has just happened
            }
        }
        assert!(started, "touching the deadly tile starts the death leap");
        assert!(died, "the life is lost once the leap finishes");
        assert_eq!((world.player.x, world.player.y), spawn, "Keen respawns at the start");
    }

    #[test]
    fn death_leap_defers_the_life_loss_and_carries_keen_off_screen() {
        let level = make_level(|tiles, _, width| {
            tiles[5 * width + 7] = 2; // deadly tile to walk into
        });
        let mut i = info();
        i.push(TileInfo { frames: 1, behaviour: 1, top: 0, right: 0, bottom: 0, left: 0 });
        let mut world = World::new(&level, &graphics());
        // Walk into the hazard; the frame it bites, the leap starts but no life
        // is lost yet, and Keen is launched upward.
        let mut start_tick = None;
        for t in 0..60 {
            let e = world.step(input::RIGHT, &level, &i, [false; 4]);
            if e.death_started {
                assert!(!e.died, "the life is not lost on the first frame");
                assert!(world.is_dying());
                assert!(world.player.vy < 0.0, "the death leap kicks Keen upward");
                start_tick = Some(t);
                break;
            }
        }
        let start_tick = start_tick.expect("Keen reaches the hazard and dies");
        // The leap falls well below where it began before the life is counted.
        let mut died_tick = None;
        for t in (start_tick + 1)..(start_tick + 200) {
            if world.step(input::RIGHT, &level, &i, [false; 4]).died {
                died_tick = Some(t);
                break;
            }
        }
        assert!(died_tick.unwrap() > start_tick + 5, "the leap plays out over several frames");
    }

    #[test]
    fn garg_charges_toward_keen() {
        // A Garg (code 2) to Keen's left should turn to face right (toward Keen),
        // overriding its default leftward wandering.
        let level = make_level(|_, objects, width| {
            objects[5 * width + 1] = 2;
        });
        let i = info();
        let mut world = World::new(&level, &graphics());
        assert_eq!(world.actors()[0].facing, Facing::Left, "Gargs start facing left");
        for _ in 0..20 {
            world.step(0, &level, &i, [false; 4]); // settle; Keen is to the Garg's right
        }
        assert_eq!(world.actors()[0].facing, Facing::Right, "the Garg charges toward Keen");
    }

    #[test]
    fn pogo_bounces_higher_than_a_jump() {
        let level = make_level(|_, _, _| {});
        let i = info();

        // With the pogo: Down+Jump enables it, then it bounces on its own.
        let mut world = World::new(&level, &graphics());
        world.grant_pogo();
        for _ in 0..40 {
            world.step(0, &level, &i, [false; 4]);
        }
        let ground = world.player.y;
        world.step(input::DOWN | input::JUMP, &level, &i, [false; 4]);
        assert!(world.pogo_active(), "Down+Jump turns the pogo on");
        let mut apex = world.player.y;
        for _ in 0..60 {
            world.step(0, &level, &i, [false; 4]);
            apex = apex.min(world.player.y);
        }
        let pogo_height = ground - apex;

        // A plain jump from the same spot, for comparison.
        let mut plain = World::new(&level, &graphics());
        for _ in 0..40 {
            plain.step(0, &level, &i, [false; 4]);
        }
        let g2 = plain.player.y;
        let mut apex2 = plain.player.y;
        plain.step(input::JUMP, &level, &i, [false; 4]);
        for _ in 0..60 {
            plain.step(0, &level, &i, [false; 4]);
            apex2 = apex2.min(plain.player.y);
        }
        let jump_height = g2 - apex2;

        assert!(pogo_height > jump_height, "pogo {pogo_height} should exceed jump {jump_height}");
    }

    #[test]
    fn map_skips_enemies_and_enters_a_level() {
        let level = make_level(|_, objects, width| {
            objects[2 * width + 5] = 3; // a level-3 entrance just right of Keen
            objects[5 * width + 6] = 1; // an enemy code — ignored on the map
        });
        let i = info();
        let mut world = World::new_map(&level, &graphics());
        assert!(world.actors().is_empty(), "the map spawns no enemies");
        // Walk right onto the entrance (no gravity on the map). Up does not
        // enter; a button does.
        for _ in 0..6 {
            world.step(input::RIGHT, &level, &i, [false; 4]);
        }
        assert_eq!(world.step(input::UP, &level, &i, [false; 4]).enter_level, None);
        let e = world.step(input::JUMP, &level, &i, [false; 4]);
        assert_eq!(e.enter_level, Some(3));
    }

    #[test]
    fn shot_kills_enemy() {
        let level = make_level(|_, objects, width| {
            objects[5 * width + 6] = 1; // a Yorp just right of Keen
        });
        let i = info();
        let mut world = World::new(&level, &graphics());
        assert_eq!(world.actors().len(), 1);
        for _ in 0..20 {
            world.step(0, &level, &i, [false; 4]); // settle onto the floor
        }
        // Fire once (rising edge), facing right; the shot may already connect.
        let mut killed = world.step(input::FIRE, &level, &i, [false; 4]).hit_enemy;
        for _ in 0..20 {
            if world.step(0, &level, &i, [false; 4]).hit_enemy {
                killed = true;
            }
        }
        assert!(killed, "the shot should hit the enemy");
        assert_eq!(world.actors().len(), 1, "the corpse stays on the ground");
        assert!(world.actors()[0].dead, "the Yorp is now a corpse");
    }

    #[test]
    fn enemy_spawns_and_walks_on_platform() {
        let level = make_level(|_, objects, width| {
            objects[5 * width + 7] = 1; // a Yorp on the floor row above
        });
        let i = info();
        let mut world = World::new(&level, &graphics());
        assert_eq!(world.actors().len(), 1);
        let start = world.actors()[0].x;
        for _ in 0..60 {
            world.step(0, &level, &i, [false; 4]);
        }
        // It moved and stayed on the floor (did not fall through).
        let a = &world.actors()[0];
        assert!(a.on_ground);
        assert!((a.x - start).abs() > 1.0);
        assert!(a.y + a.h <= 6.0 * 16.0 + 0.01);
    }
}


#[cfg(test)]
mod map_reach {
    use super::*;
    use crate::formats::{find_tile_info, read_level, unpack_pklite};
    fn gf(n: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{}/../game/{n}", env!("CARGO_MANIFEST_DIR"))).ok()
    }

    /// The overworld must be traversable: a walkable path of non-solid tiles has
    /// to connect Keen's start to the first level's entrance.
    #[test]
    fn level_one_is_reachable_on_the_map() {
        let Some(exe) = gf("KEEN1.EXE") else { return };
        let info = find_tile_info(&unpack_pklite(&exe).unwrap().image, 611).unwrap();
        let m = read_level(&gf("LEVEL80.CK1").unwrap()).unwrap();
        let (w, h) = (m.width, m.height);
        let solid = |c: usize| {
            let t = &info[m.tiles[c] as usize];
            t.top != 0 || t.right != 0 || t.bottom != 0 || t.left != 0
        };
        let start = m.objects.iter().position(|&o| o == OBJECT_KEEN_START).unwrap();
        let mut seen = vec![false; w * h];
        let mut q = std::collections::VecDeque::new();
        seen[start] = true;
        q.push_back(start);
        let mut reached = std::collections::BTreeSet::new();
        while let Some(c) = q.pop_front() {
            let o = m.objects[c];
            if (1..=16).contains(&o) {
                reached.insert(o);
            }
            let (x, y) = (c % w, c / w);
            for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let nc = ny as usize * w + nx as usize;
                if !seen[nc] && !solid(nc) {
                    seen[nc] = true;
                    q.push_back(nc);
                }
            }
        }
        assert!(reached.contains(&1), "level 1 must be reachable from the start: {reached:?}");
    }
}
