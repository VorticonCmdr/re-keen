//! Gameplay simulation: the player entity, platformer physics and tile-accurate
//! collision. Positions are in world pixels. The simulation runs at the fixed
//! tick rate the shell drives, so behaviour is reproducible on one platform.
//!
//! Collision uses the executable's per-tile edge flags (see
//! [`crate::formats::TileInfo`]): a tile's `top` flag makes its top edge a
//! floor, `left`/`right` make its sides walls, `bottom` a ceiling. A
//! fully-solid tile blocks on all four; a one-way platform sets only `top`.
//!
//! The physics (gravity, walk speed, jump impulse) is a hand-tuned platformer
//! feel, not the original executable's exact constants — matching those needs
//! reverse-engineering and is a later refinement.

use crate::formats::{Level, TileInfo};
use crate::{input, TILE};

const GRAVITY: f32 = 0.5;
const MAX_FALL: f32 = 9.0;
const WALK_SPEED: f32 = 2.0;
const JUMP_VELOCITY: f32 = -7.5;

/// Keen's start marker in the object (sprite) plane.
pub const OBJECT_KEEN_START: u16 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facing {
    Left,
    Right,
}

/// Which edge of a tile is being tested for solidity.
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
    /// Collision box size in pixels (from the sprite's hitbox).
    pub w: f32,
    pub h: f32,
    /// Offset from the collision box to the sprite's top-left, for drawing.
    pub off_x: f32,
    pub off_y: f32,
    pub facing: Facing,
    pub on_ground: bool,
    pub anim: u32,
    pub alive: bool,
}

/// Something the player touched this tick that the owner must react to.
#[derive(Debug, Default, Clone, Copy)]
pub struct StepEvents {
    /// Tile behaviour codes collected (points/items/keys) at their cells.
    pub picked_up: [Option<(usize, i16)>; 8],
    pub picked_count: usize,
    pub reached_exit: bool,
    pub died: bool,
}

/// The gameplay state for one level.
pub struct World {
    pub player: Player,
    prev_input: u32,
    spawn_x: f32,
    spawn_y: f32,
}

impl World {
    /// Create a world for `level`, spawning the player at the Keen start marker
    /// (object code 255), using `hitbox` [l, t, r, b] for the collision box.
    pub fn new(level: &Level, hitbox: [f32; 4]) -> World {
        let (mut cx, mut cy) = (level.width / 2, level.height / 2);
        for (i, &obj) in level.objects.iter().enumerate() {
            if obj == OBJECT_KEEN_START {
                cx = i % level.width;
                cy = i / level.width;
                break;
            }
        }
        let w = (hitbox[2] - hitbox[0]).max(1.0);
        let h = (hitbox[3] - hitbox[1]).max(1.0);
        // Place the box inside the marked tile; gravity settles it onto a floor.
        let x = (cx * TILE) as f32 + (TILE as f32 - w) / 2.0;
        let y = (cy * TILE) as f32;
        let player = Player {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            w,
            h,
            off_x: hitbox[0],
            off_y: hitbox[1],
            facing: Facing::Right,
            on_ground: false,
            anim: 0,
            alive: true,
        };
        World { player, prev_input: 0, spawn_x: x, spawn_y: y }
    }

    /// Advance one tick. Returns what the player touched so the caller can apply
    /// pickups/exit to the (mutable) level and tally score.
    pub fn step(&mut self, input: u32, level: &Level, info: &[TileInfo]) -> StepEvents {
        let mut events = StepEvents::default();
        let left = input & input::LEFT != 0;
        let right = input & input::RIGHT != 0;
        let jump = input & input::JUMP != 0;
        let jump_pressed = jump && (self.prev_input & input::JUMP == 0);
        self.prev_input = input;

        let p = &mut self.player;

        // Horizontal intent.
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

        // Jump, then gravity.
        if jump_pressed && p.on_ground {
            p.vy = JUMP_VELOCITY;
            p.on_ground = false;
        }
        p.vy = (p.vy + GRAVITY).min(MAX_FALL);

        let dx = p.vx;
        move_x(p, dx, level, info);
        let dy = p.vy;
        p.on_ground = move_y(p, dy, level, info);

        if p.vx != 0.0 && p.on_ground {
            p.anim = p.anim.wrapping_add(1);
        }

        self.scan_tiles(level, info, &mut events);

        if events.died {
            self.respawn();
        }
        events
    }

    /// Check tiles overlapping the player's box for behaviour effects.
    fn scan_tiles(&self, level: &Level, info: &[TileInfo], events: &mut StepEvents) {
        let p = &self.player;
        let x0 = (p.x / TILE as f32).floor() as i32;
        let x1 = ((p.x + p.w - 1.0) / TILE as f32).floor() as i32;
        let y0 = (p.y / TILE as f32).floor() as i32;
        let y1 = ((p.y + p.h - 1.0) / TILE as f32).floor() as i32;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                if cx < 0 || cy < 0 || cx >= level.width as i32 || cy >= level.height as i32 {
                    continue;
                }
                let cell = (cy as usize) * level.width + cx as usize;
                let tile = level.tiles[cell] as usize;
                let Some(ti) = info.get(tile) else { continue };
                match ti.behaviour {
                    1 => events.died = true, // deadly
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
    }

    /// The sprite frame name to draw this tick.
    pub fn sprite_name(&self) -> String {
        let p = &self.player;
        let dir = match p.facing {
            Facing::Right => 'R',
            Facing::Left => 'L',
        };
        if !p.on_ground {
            format!("KEENJUMP{dir}{}", if p.vy < 0.0 { 1 } else { 4 })
        } else if p.vx != 0.0 {
            let frame = (p.anim / 6) % 4 + 1;
            format!("KEENWALK{dir}{frame}")
        } else {
            format!("KEENWALK{dir}1")
        }
    }

    /// The sprite's top-left draw position in world pixels.
    pub fn sprite_pos(&self) -> (f32, f32) {
        (self.player.x - self.player.off_x, self.player.y - self.player.off_y)
    }
}

/// Is the given tile edge solid? Out-of-map is a wall on the sides and a floor
/// below; above the map is open sky.
fn edge_solid(level: &Level, info: &[TileInfo], cx: i32, cy: i32, edge: Edge) -> bool {
    if cy < 0 {
        return false;
    }
    if cx < 0 || cx >= level.width as i32 || cy >= level.height as i32 {
        return true;
    }
    let tile = level.tiles[(cy as usize) * level.width + cx as usize] as usize;
    let Some(ti) = info.get(tile) else { return false };
    match edge {
        Edge::Top => ti.top > 0,
        Edge::Right => ti.right > 0,
        Edge::Bottom => ti.bottom > 0,
        Edge::Left => ti.left > 0,
    }
}

const T: f32 = TILE as f32;
const EPS: f32 = 0.001;

/// Rows the box's current vertical span [y, y+h) overlaps.
fn row_span(p: &Player) -> (i32, i32) {
    ((p.y / T).floor() as i32, ((p.y + p.h - 1.0) / T).floor() as i32)
}
/// Columns the box's current horizontal span [x, x+w) overlaps.
fn col_span(p: &Player) -> (i32, i32) {
    ((p.x / T).floor() as i32, ((p.x + p.w - 1.0) / T).floor() as i32)
}

/// Move horizontally, stopping the leading edge at the first solid tile plane.
fn move_x(p: &mut Player, dx: f32, level: &Level, info: &[TileInfo]) {
    if dx == 0.0 {
        return;
    }
    let (y0, y1) = row_span(p);
    if dx > 0.0 {
        let (r0, r1) = (p.x + p.w, p.x + p.w + dx); // right edge sweep
        for c in (r0 / T).floor() as i32..=(r1 / T).floor() as i32 {
            let plane = c as f32 * T; // left face of column c
            if plane >= r0 - EPS
                && plane <= r1 + EPS
                && (y0..=y1).any(|cy| edge_solid(level, info, c, cy, Edge::Left))
            {
                p.x = plane - p.w;
                p.vx = 0.0;
                return;
            }
        }
    } else {
        let (l0, l1) = (p.x, p.x + dx); // left edge sweep (l1 < l0)
        for c in (l1 / T).floor() as i32..=(l0 / T).floor() as i32 {
            let plane = (c + 1) as f32 * T; // right face of column c
            if plane <= l0 + EPS
                && plane >= l1 - EPS
                && (y0..=y1).any(|cy| edge_solid(level, info, c, cy, Edge::Right))
            {
                p.x = plane;
                p.vx = 0.0;
                return;
            }
        }
    }
    p.x += dx;
}

/// Move vertically, stopping at the first solid tile plane. Returns true if the
/// player is resting on a floor afterwards.
fn move_y(p: &mut Player, dy: f32, level: &Level, info: &[TileInfo]) -> bool {
    if dy == 0.0 {
        return p.on_ground;
    }
    let (x0, x1) = col_span(p);
    if dy > 0.0 {
        let (b0, b1) = (p.y + p.h, p.y + p.h + dy); // bottom edge sweep
        for r in (b0 / T).floor() as i32..=(b1 / T).floor() as i32 {
            let plane = r as f32 * T; // top face of row r
            if plane >= b0 - EPS
                && plane <= b1 + EPS
                && (x0..=x1).any(|cx| edge_solid(level, info, cx, r, Edge::Top))
            {
                p.y = plane - p.h;
                p.vy = 0.0;
                return true; // landed / resting
            }
        }
        p.y += dy;
        false
    } else {
        let (h0, h1) = (p.y, p.y + dy); // head (top) edge sweep (h1 < h0)
        for r in (h1 / T).floor() as i32..=(h0 / T).floor() as i32 {
            let plane = (r + 1) as f32 * T; // bottom face of row r
            if plane <= h0 + EPS
                && plane >= h1 - EPS
                && (x0..=x1).any(|cx| edge_solid(level, info, cx, r, Edge::Bottom))
            {
                p.y = plane;
                p.vy = 0.0;
                return false;
            }
        }
        p.y += dy;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::Level;

    // A tiny level: a solid floor row along the bottom, open above, Keen start
    // in the middle. Tile 1 = fully solid, tile 0 = open.
    fn test_world() -> (World, Level, Vec<TileInfo>) {
        let width = 10;
        let height = 6;
        let mut tiles = vec![0u16; width * height];
        for x in 0..width {
            tiles[(height - 1) * width + x] = 1; // floor
        }
        let mut objects = vec![0u16; width * height];
        objects[2 * width + 4] = OBJECT_KEEN_START;
        let level = Level {
            width,
            height,
            tiles,
            objects,
            header: vec![0; 32],
            tile_padding: vec![],
            object_padding: vec![],
            trailing: vec![],
        };
        let mut info = vec![TileInfo::default(); 2];
        info[1] = TileInfo { frames: 1, behaviour: 0, top: 1, right: 1, bottom: 1, left: 1 };
        let world = World::new(&level, [4.0, 1.0, 11.0, 23.0]);
        (world, level, info)
    }

    #[test]
    fn spawns_at_keen_marker() {
        let (world, _l, _i) = test_world();
        // Marker at cell (4,2) -> box x around 4*16 + a few, y at 2*16.
        assert!((world.player.x - (4.0 * 16.0 + (16.0 - world.player.w) / 2.0)).abs() < 0.01);
        assert_eq!(world.player.y, 32.0);
    }

    #[test]
    fn gravity_lands_on_floor() {
        let (mut world, level, info) = test_world();
        for _ in 0..120 {
            world.step(0, &level, &info);
        }
        // Floor top is at y = (height-1)*16 = 80; box bottom rests there.
        assert!(world.player.on_ground);
        assert!((world.player.y + world.player.h - 80.0).abs() < 0.01);
    }

    #[test]
    fn walks_right_and_faces_right() {
        let (mut world, level, info) = test_world();
        for _ in 0..30 {
            world.step(0, &level, &info); // settle
        }
        let x0 = world.player.x;
        for _ in 0..10 {
            world.step(input::RIGHT, &level, &info);
        }
        assert!(world.player.x > x0);
        assert_eq!(world.player.facing, Facing::Right);
    }

    #[test]
    fn jump_leaves_the_ground_then_returns() {
        let (mut world, level, info) = test_world();
        for _ in 0..60 {
            world.step(0, &level, &info);
        }
        assert!(world.player.on_ground);
        world.step(input::JUMP, &level, &info);
        assert!(!world.player.on_ground);
        assert!(world.player.vy < 0.0); // rising
        for _ in 0..120 {
            world.step(0, &level, &info);
        }
        assert!(world.player.on_ground); // landed again
    }

    #[test]
    fn stops_at_a_wall() {
        let (mut world, mut level, info) = test_world();
        // Put a wall column just right of spawn.
        for y in 0..level.height {
            level.tiles[y * level.width + 6] = 1;
        }
        for _ in 0..30 {
            world.step(0, &level, &info);
        }
        for _ in 0..60 {
            world.step(input::RIGHT, &level, &info);
        }
        // Box right edge cannot pass the wall's left edge at x = 6*16 = 96.
        assert!(world.player.x + world.player.w <= 96.0 + 0.01);
    }
}
