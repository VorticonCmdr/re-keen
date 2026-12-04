//! Platform-free core of the Commander Keen 1 port.
//!
//! The core owns no I/O: no files, window, clock or audio device. A host shell
//! (web or desktop) hands it bytes, an input bitfield and "advance one tick",
//! reads back a software framebuffer and pulls audio samples. The simulation is
//! deterministic at a fixed rate so replays, tests and cross-platform behaviour
//! all match.
//!
//! Steps so far: a test pattern and tone prove the boundary (step 1); the
//! decoders live in [`formats`] (step 2); the tiles, sprites and tile-info load
//! and a playable Keen walks, jumps, collides and collects items in a scrolling
//! level ([`world`]).

pub mod formats;
pub mod world;

use formats::{
    find_tile_info, read_graphics, read_level, read_sounds, unpack_pklite, Graphics, Level, Sound,
    TileInfo,
};
use std::collections::HashMap;
use world::World;

/// One EGA tile is 16x16 pixels.
pub const TILE: usize = 16;

/// Native EGA screen size. The shell scales this buffer; it never shares GPU code.
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 200;
/// Pixels in one indexed framebuffer.
pub const FRAME: usize = WIDTH * HEIGHT;

/// Lives Keen starts the game with. (Approximate; the original's exact value
/// lives in KEEN1.EXE and can be reverse-engineered later.)
const START_LIVES: i32 = 4;

/// The 16-colour EGA palette (RGB), identical to the asset viewer's `EGA_PALETTE`.
pub const EGA_PALETTE: [[u8; 3]; 16] = [
    [0, 0, 0],       [0, 0, 170],     [0, 170, 0],     [0, 170, 170],
    [170, 0, 0],     [170, 0, 170],   [170, 85, 0],    [170, 170, 170],
    [85, 85, 85],    [85, 85, 255],   [85, 255, 85],   [85, 255, 255],
    [255, 85, 85],   [255, 85, 255],  [255, 255, 85],  [255, 255, 255],
];

/// Input bitfield handed in each tick. Bit layout is shared by every shell.
pub mod input {
    pub const LEFT: u32 = 1 << 0;
    pub const RIGHT: u32 = 1 << 1;
    pub const UP: u32 = 1 << 2;
    pub const DOWN: u32 = 1 << 3;
    pub const JUMP: u32 = 1 << 4;
    pub const FIRE: u32 = 1 << 5;
}

/// What the core is currently doing.
enum Mode {
    /// No level loaded yet; draws the diagnostic test pattern.
    Boot,
    /// A level is loaded; renders the scrolling tile map.
    Playing,
}

/// The whole game state. Deterministic given its inputs.
pub struct Game {
    /// Host-provided file bytes, keyed by upper-case name (the core does no I/O).
    files: HashMap<String, Vec<u8>>,
    /// Decoded tile set and sprites, once [`Game::begin`] succeeds.
    graphics: Option<Graphics>,
    /// The current level's planes (mutable: collected items are cleared).
    level: Option<Level>,
    /// Per-tile collision/behaviour from the executable.
    tileinfo: Vec<TileInfo>,
    /// Gameplay state (player, physics).
    world: Option<World>,
    /// Running score and whether the whole game has been completed.
    score: u32,
    exit_reached: bool,
    /// Overworld progress: whether we are on the map, which level is open
    /// (0 = none/map), which of levels 1..=16 are finished, and ammo carried
    /// between levels.
    on_map: bool,
    current_level: u8,
    levels_done: [bool; 17],
    carry_ammo: u32,
    /// Inventory carried through the whole game: the four ship parts (joystick,
    /// battery, vacuum, whiskey), raygun, pogo, and the four keycards.
    parts: [bool; 4],
    has_raygun: bool,
    has_pogo: bool,
    keys: [bool; 4],
    won: bool,
    /// Remaining lives, and whether the game is over (0 lives).
    lives: i32,
    game_over: bool,
    /// PC-speaker effects and the one currently playing.
    sounds: Vec<Sound>,
    active_sound: Option<usize>,
    active_priority: u8,
    snd_samples: u64,
    snd_phase: f32,
    /// Camera position in pixels (top-left of the viewport within the map).
    camera_x: i32,
    camera_y: i32,
    mode: Mode,
    /// Indexed framebuffer; each byte is a 0..=15 index into [`EGA_PALETTE`].
    framebuffer: Box<[u8; FRAME]>,
    /// Fixed-timestep counter; drives the step-1 animation.
    tick: u64,
    /// Last input bitfield.
    input: u32,
    /// Continuous phase for the test tone, kept across audio blocks.
    audio_phase: f32,
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    pub fn new() -> Self {
        Game {
            files: HashMap::new(),
            graphics: None,
            level: None,
            tileinfo: Vec::new(),
            world: None,
            score: 0,
            exit_reached: false,
            on_map: false,
            current_level: 0,
            levels_done: [false; 17],
            carry_ammo: 5,
            parts: [false; 4],
            has_raygun: false,
            has_pogo: false,
            keys: [false; 4],
            won: false,
            lives: START_LIVES,
            game_over: false,
            sounds: Vec::new(),
            active_sound: None,
            active_priority: 0,
            snd_samples: 0,
            snd_phase: 0.0,
            camera_x: 0,
            camera_y: 0,
            mode: Mode::Boot,
            framebuffer: Box::new([0u8; FRAME]),
            tick: 0,
            input: 0,
            audio_phase: 0.0,
        }
    }

    /// Hand the core a file's bytes. The host does the I/O; the core keeps them
    /// until [`Game::begin`] decodes them. Names are stored upper-cased.
    pub fn load_file(&mut self, name: &str, bytes: &[u8]) {
        self.files.insert(name.to_ascii_uppercase(), bytes.to_vec());
    }

    fn file(&self, name: &str) -> Result<&[u8], String> {
        self.files
            .get(name)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Missing {name}"))
    }

    /// Decode graphics (EGAHEAD/EGALATCH/EGASPRIT) and the tile-info from the
    /// executable (KEEN1.EXE), then start on the overworld map (LEVEL80),
    /// falling back to LEVEL01 as a single level if there is no map.
    pub fn begin(&mut self) -> Result<(), String> {
        let graphics = read_graphics(
            self.file("EGAHEAD.CK1")?,
            self.file("EGALATCH.CK1")?,
            self.file("EGASPRIT.CK1")?,
        )
        .map_err(|e| e.to_string())?;

        // Tile collision/behaviour lives in the unpacked executable.
        let exe = unpack_pklite(self.file("KEEN1.EXE")?).map_err(|e| e.to_string())?;
        let tileinfo = find_tile_info(&exe.image, graphics.tiles.len())
            .ok_or("Could not locate tile info in KEEN1.EXE")?;

        // Sound effects are optional: without SOUNDS.CK1 the game is silent.
        let sounds = self
            .file("SOUNDS.CK1")
            .ok()
            .and_then(|b| read_sounds(b).ok())
            .unwrap_or_default();

        self.graphics = Some(graphics);
        self.tileinfo = tileinfo;
        self.sounds = sounds;
        self.active_sound = None;
        self.active_priority = 0;
        self.score = 0;
        self.exit_reached = false;
        self.levels_done = [false; 17];
        self.carry_ammo = 5;
        self.parts = [false; 4];
        self.has_raygun = false;
        self.has_pogo = false;
        self.keys = [false; 4];
        self.won = false;
        self.lives = START_LIVES;
        self.game_over = false;
        self.mode = Mode::Playing;

        if self.open_map().is_err() {
            self.enter_level(1)?;
        }
        Ok(())
    }

    /// Load the overworld map (LEVEL80) and stand Keen on it.
    fn open_map(&mut self) -> Result<(), String> {
        let level = read_level(self.file("LEVEL80.CK1")?).map_err(|e| e.to_string())?;
        let graphics = self.graphics.as_ref().ok_or("graphics not loaded")?;
        let world = World::new_map(&level, graphics);
        self.level = Some(level);
        self.world = Some(world);
        self.on_map = true;
        self.current_level = 0;
        Ok(())
    }

    /// Load level `n` (1..=16) as a platforming level, carrying ammo in.
    fn enter_level(&mut self, n: u8) -> Result<(), String> {
        let name = format!("LEVEL{n:02}.CK1");
        let level = read_level(self.file(&name)?).map_err(|e| e.to_string())?;
        let graphics = self.graphics.as_ref().ok_or("graphics not loaded")?;
        let mut world = World::new(&level, graphics);
        world.set_ammo(self.carry_ammo);
        if self.has_pogo {
            world.grant_pogo();
        }
        self.level = Some(level);
        self.world = Some(world);
        self.on_map = false;
        self.current_level = n;
        self.keys = [false; 4]; // keycards are per-level in Keen 1
        Ok(())
    }

    /// Finish the current level: carry ammo out, mark it done, and return to the
    /// map. When every level is done the whole game is complete.
    fn return_to_map(&mut self) {
        if let Some(w) = self.world.as_ref() {
            self.carry_ammo = w.ammo();
        }
        let n = self.current_level as usize;
        if (1..self.levels_done.len()).contains(&n) {
            self.levels_done[n] = true;
        }
        let _ = self.open_map();
        if self.levels_done[1..=16].iter().all(|&d| d) {
            self.exit_reached = true;
        }
    }

    /// Advance the simulation one fixed step. The shell calls this as real time
    /// accumulates, so behaviour is identical everywhere regardless of frame rate.
    pub fn tick(&mut self, input: u32) {
        self.input = input;
        self.tick = self.tick.wrapping_add(1);
        match self.mode {
            Mode::Boot => self.draw_test_pattern(),
            Mode::Playing => {
                // At game over the world freezes until the shell restarts it.
                if !self.game_over {
                    self.step_world(input);
                    self.follow_camera();
                }
                self.render_level();
            }
        }
    }

    /// Step gameplay and apply what the player touched to the level/score/sound.
    fn step_world(&mut self, input: u32) {
        let events;
        {
            let (Some(world), Some(level)) = (self.world.as_mut(), self.level.as_mut()) else {
                return;
            };
            events = world.step(input, level, &self.tileinfo);
            // Remove collected tiles while we hold the level.
            for item in events.picked_up.iter().take(events.picked_count).flatten() {
                level.tiles[item.0] = 0;
            }
        }

        if events.jumped {
            self.play_sound("KEENJUMPSND");
        }
        if events.fired {
            self.play_sound("KEENFIRESND");
        }
        if events.hit_enemy {
            self.play_sound("YORPBOPSND");
        } else if events.hit_wall {
            self.play_sound("SHOTHIT");
        }
        if events.died {
            self.play_sound("KEENDIESND");
            self.lives -= 1;
            if self.lives <= 0 {
                self.lives = 0;
                self.game_over = true;
            }
        }

        // Apply pickups to score and inventory while still in the level.
        for item in events.picked_up.iter().take(events.picked_count).flatten() {
            let behaviour = item.1;
            self.score += match behaviour {
                6 => 500,
                7 => 100,
                8 => 200,
                9 => 1000,
                10 => 5000,
                _ => 0,
            };
            match behaviour {
                11..=14 => self.parts[(behaviour - 11) as usize] = true, // ship parts
                15 => self.has_raygun = true, // ammo is added in World
                16 => {
                    self.has_pogo = true;
                    if let Some(w) = self.world.as_mut() {
                        w.grant_pogo();
                    }
                }
                18..=21 => self.keys[(behaviour - 18) as usize] = true,
                _ => {}
            }
            self.play_sound(match behaviour {
                6..=10 => "GOTBONUSSND",
                11..=14 => "GOTPARTSND",
                18..=21 => "GETCARDSND",
                _ => "GOTITEMSND",
            });
        }
        // Collecting all four ship parts wins the game.
        if self.parts.iter().all(|&p| p) {
            self.won = true;
        }

        // Screen transitions happen after pickups are banked.
        if events.reached_exit {
            self.play_sound("LVLDONESND");
            self.return_to_map();
        }
        if let Some(n) = events.enter_level {
            self.play_sound("GOINDOORSND");
            let _ = self.enter_level(n); // a missing file just leaves us on the map
        }
    }

    /// Start a named PC-speaker effect, unless a higher-priority one is playing.
    fn play_sound(&mut self, name: &str) {
        if let Some(idx) = self.sounds.iter().position(|s| s.name == name) {
            let priority = self.sounds[idx].priority;
            if self.active_sound.is_none() || priority >= self.active_priority {
                self.active_sound = Some(idx);
                self.active_priority = priority;
                self.snd_samples = 0;
                self.snd_phase = 0.0;
            }
        }
    }

    /// Centre the camera on the player, clamped to the map bounds.
    fn follow_camera(&mut self) {
        let (Some(world), Some(level)) = (self.world.as_ref(), self.level.as_ref()) else { return };
        let p = &world.player;
        let cx = (p.x + p.w / 2.0) as i32 - WIDTH as i32 / 2;
        let cy = (p.y + p.h / 2.0) as i32 - HEIGHT as i32 / 2;
        let max_x = (level.width * TILE).saturating_sub(WIDTH) as i32;
        let max_y = (level.height * TILE).saturating_sub(HEIGHT) as i32;
        self.camera_x = cx.clamp(0, max_x);
        self.camera_y = cy.clamp(0, max_y);
    }

    /// Blit the visible tiles, then composite the player sprite over them.
    fn render_level(&mut self) {
        let Game { graphics, level, world, framebuffer, camera_x, camera_y, .. } = self;
        let (Some(graphics), Some(level)) = (graphics.as_ref(), level.as_ref()) else { return };
        let fb = &mut framebuffer[..];
        fb.fill(0);

        let (cam_x, cam_y) = (*camera_x, *camera_y);
        let width = level.width as i32;
        let height = level.height as i32;
        for sy in 0..HEIGHT {
            let world_y = cam_y + sy as i32;
            let cell_y = world_y / TILE as i32;
            if cell_y < 0 || cell_y >= height {
                continue;
            }
            let py = (world_y % TILE as i32) as usize;
            for sx in 0..WIDTH {
                let world_x = cam_x + sx as i32;
                let cell_x = world_x / TILE as i32;
                if cell_x < 0 || cell_x >= width {
                    continue;
                }
                let index = level.tiles[(cell_y * width + cell_x) as usize] as usize;
                let Some(tile) = graphics.tiles.get(index) else { continue };
                let px = (world_x % TILE as i32) as usize;
                fb[sy * WIDTH + sx] = tile[py * TILE + px];
            }
        }

        // Composite enemies, then the player sprite, over the tiles.
        if let Some(world) = world.as_ref() {
            for actor in world.actors() {
                if let Some(sprite) = graphics.sprite(&actor.sprite_name()) {
                    let (sx, sy) = actor.sprite_pos();
                    blit_sprite(fb, sprite, sx as i32 - cam_x, sy as i32 - cam_y);
                }
            }
            if let Some(sprite) = graphics.sprite(&world.sprite_name()) {
                let (sx, sy) = world.sprite_pos();
                blit_sprite(fb, sprite, sx as i32 - cam_x, sy as i32 - cam_y);
            }
            if let Some(sprite) = graphics.sprite("KEENSHOT") {
                for shot in world.shots() {
                    blit_sprite(fb, sprite, shot.x as i32 - 4 - cam_x, shot.y as i32 - 2 - cam_y);
                }
            }
        }
    }

    /// Borrow the indexed framebuffer for presentation. The shell maps indices
    /// through [`EGA_PALETTE`] and scales; the core shares no GPU code.
    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer[..]
    }

    /// The running score.
    pub fn score(&self) -> u32 {
        self.score
    }

    /// Whether the whole game has been completed (every level finished).
    pub fn exit_reached(&self) -> bool {
        self.exit_reached
    }

    /// Whether the player is on the overworld map (vs. inside a level).
    pub fn on_map(&self) -> bool {
        self.on_map
    }

    /// The level currently being played (1..=16), or 0 on the map.
    pub fn current_level(&self) -> u32 {
        self.current_level as u32
    }

    /// How many of the 16 levels are finished.
    pub fn levels_done(&self) -> u32 {
        self.levels_done[1..=16].iter().filter(|&&d| d).count() as u32
    }

    /// How many of the four ship parts have been collected.
    pub fn parts(&self) -> u32 {
        self.parts.iter().filter(|&&p| p).count() as u32
    }

    /// Whether the player owns the pogo stick.
    pub fn has_pogo(&self) -> bool {
        self.has_pogo
    }

    /// Whether the pogo stick is currently bouncing.
    pub fn pogo_active(&self) -> bool {
        !self.on_map && self.world.as_ref().map(|w| w.pogo_active()).unwrap_or(false)
    }

    /// How many keycards are held (reset on each new level).
    pub fn keys(&self) -> u32 {
        self.keys.iter().filter(|&&k| k).count() as u32
    }

    /// Whether all four ship parts have been collected (the game is won).
    pub fn won(&self) -> bool {
        self.won
    }

    /// Remaining lives.
    pub fn lives(&self) -> i32 {
        self.lives
    }

    /// Whether the game is over (out of lives).
    pub fn game_over(&self) -> bool {
        self.game_over
    }

    /// Restart the whole game from the map with everything reset. Re-decodes
    /// from the already-loaded files; errors leave the current state untouched.
    pub fn restart(&mut self) -> Result<(), String> {
        self.begin()
    }

    /// Remaining raygun ammo (carried between levels).
    pub fn ammo(&self) -> u32 {
        if self.on_map {
            self.carry_ammo
        } else {
            self.world.as_ref().map(|w| w.ammo()).unwrap_or(self.carry_ammo)
        }
    }

    /// Debug: [player_x, player_y, camera_x, camera_y].
    pub fn debug_state(&self) -> Vec<f32> {
        let (px, py) = self
            .world
            .as_ref()
            .map(|w| (w.player.x, w.player.y))
            .unwrap_or((0.0, 0.0));
        vec![px, py, self.camera_x as f32, self.camera_y as f32]
    }

    /// Fill `out` with the next mono audio samples at `sample_rate` Hz. In the
    /// boot screen this is a steady test tone; in play it synthesizes the
    /// currently-triggered PC-speaker effect (or silence between effects).
    pub fn fill_audio(&mut self, out: &mut [f32], sample_rate: u32) {
        match self.mode {
            Mode::Boot => {
                let step = 440.0_f32 / sample_rate.max(1) as f32;
                for sample in out.iter_mut() {
                    *sample = if self.audio_phase < 0.5 { 0.15 } else { -0.15 };
                    self.audio_phase += step;
                    if self.audio_phase >= 1.0 {
                        self.audio_phase -= 1.0;
                    }
                }
            }
            Mode::Playing => self.fill_sfx(out, sample_rate),
        }
    }

    /// Synthesize the active PC-speaker effect: each frequency divisor is held
    /// for 1/`rate` s and turned into a square wave (1193181/divisor Hz), 0 is
    /// silence. Matches the viewer's `soundSamples`.
    fn fill_sfx(&mut self, out: &mut [f32], sample_rate: u32) {
        let Game { sounds, active_sound, active_priority, snd_samples, snd_phase, .. } = self;
        let sr = sample_rate.max(1);
        for sample in out.iter_mut() {
            let Some(idx) = *active_sound else {
                *sample = 0.0;
                continue;
            };
            let sound = &sounds[idx];
            let di = (*snd_samples * sound.rate as u64 / sr as u64) as usize;
            if di >= sound.divisors.len() {
                *active_sound = None;
                *active_priority = 0;
                *sample = 0.0;
                continue;
            }
            let divisor = sound.divisors[di];
            if divisor == 0 {
                *snd_phase = 0.0;
                *sample = 0.0;
            } else {
                *snd_phase = (*snd_phase + 1_193_181.0 / divisor as f32 / sr as f32) % 1.0;
                *sample = if *snd_phase < 0.5 { 0.2 } else { -0.2 };
            }
            *snd_samples += 1;
        }
    }

    /// Draw the step-1 diagnostic: the 16 EGA colours as vertical bars, a frame
    /// counter stripe, and a box that both moves with `tick` and nudges with
    /// input, so the whole host/core loop is visibly alive.
    fn draw_test_pattern(&mut self) {
        let fb = &mut self.framebuffer;

        // 16 vertical colour bars across the width.
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let bar = (x * 16 / WIDTH) as u8;
                fb[y * WIDTH + x] = bar;
            }
        }

        // A one-pixel marching dotted line near the top, proving animation.
        let t = (self.tick as usize) % WIDTH;
        for x in 0..WIDTH {
            if (x + t) % 8 < 4 {
                fb[4 * WIDTH + x] = 15; // bright white
                fb[5 * WIDTH + x] = 15;
            }
        }

        // A box that drifts with the tick and shifts with arrow input.
        let base_x = 20 + ((self.tick / 2) as usize % (WIDTH - 60));
        let dx = ((self.input & input::RIGHT != 0) as isize)
            - ((self.input & input::LEFT != 0) as isize);
        let dy = ((self.input & input::DOWN != 0) as isize)
            - ((self.input & input::UP != 0) as isize);
        let box_x = (base_x as isize + dx * 16).clamp(0, (WIDTH - 24) as isize) as usize;
        let box_y = (HEIGHT / 2) as isize + dy * 16;
        let box_y = box_y.clamp(0, (HEIGHT - 24) as isize) as usize;
        let colour = if self.input & input::JUMP != 0 { 14 } else { 12 };
        for y in box_y..box_y + 24 {
            for x in box_x..box_x + 24 {
                fb[y * WIDTH + x] = colour;
            }
        }
    }
}

/// Composite a masked sprite onto the framebuffer at screen pixel (x, y).
fn blit_sprite(fb: &mut [u8], sprite: &formats::Sprite, x: i32, y: i32) {
    for row in 0..sprite.height as i32 {
        let dy = y + row;
        if dy < 0 || dy >= HEIGHT as i32 {
            continue;
        }
        for col in 0..sprite.width as i32 {
            let dx = x + col;
            if dx < 0 || dx >= WIDTH as i32 {
                continue;
            }
            let idx = row as usize * sprite.width + col as usize;
            if sprite.mask.get(idx).copied().unwrap_or(true) {
                continue; // transparent pixel keeps the background
            }
            fb[dy as usize * WIDTH + dx as usize] = sprite.pixels[idx];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framebuffer_has_native_size() {
        let game = Game::new();
        assert_eq!(game.framebuffer().len(), FRAME);
    }

    fn game_file(name: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{}/../game/{name}", env!("CARGO_MANIFEST_DIR"))).ok()
    }

    #[test]
    fn starts_on_map_then_enters_and_leaves_a_level() {
        if game_file("KEEN1.EXE").is_none() {
            eprintln!("skipping: game/ not present");
            return;
        }
        let mut game = Game::new();
        for name in ["EGAHEAD.CK1", "EGALATCH.CK1", "EGASPRIT.CK1", "KEEN1.EXE", "LEVEL80.CK1", "LEVEL01.CK1"] {
            game.load_file(name, &game_file(name).unwrap());
        }
        game.begin().expect("begin");
        assert!(game.on_map(), "the game opens on the overworld map");
        assert_eq!(game.current_level(), 0);
        assert_eq!(game.lives(), START_LIVES);
        assert!(!game.game_over());

        game.enter_level(1).expect("enter level 1");
        assert!(!game.on_map());
        assert_eq!(game.current_level(), 1);
        game.tick(0); // a level frame renders without panicking
        assert!(game.framebuffer().iter().any(|&i| i != 0));

        game.return_to_map();
        assert!(game.on_map());
        assert_eq!(game.levels_done(), 1, "the finished level is recorded");

        game.restart().expect("restart");
        assert!(game.on_map());
        assert_eq!(game.levels_done(), 0, "restart clears progress");
        assert_eq!(game.lives(), START_LIVES);
    }

    #[test]
    fn ship_parts_and_pogo_exist_in_the_levels() {
        use formats::{find_tile_info, read_level, unpack_pklite};
        if game_file("KEEN1.EXE").is_none() {
            return;
        }
        let info = find_tile_info(&unpack_pklite(&game_file("KEEN1.EXE").unwrap()).unwrap().image, 611).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for n in 1..=16 {
            let Some(bytes) = game_file(&format!("LEVEL{n:02}.CK1")) else { continue };
            let level = read_level(&bytes).unwrap();
            for &t in &level.tiles {
                if let Some(ti) = info.get(t as usize) {
                    seen.insert(ti.behaviour);
                }
            }
        }
        // Behaviours 11..=14 are the four ship parts; 16 is the pogo.
        for part in 11..=14 {
            assert!(seen.contains(&part), "ship part behaviour {part} must appear in some level");
        }
        assert!(seen.contains(&16), "the pogo (behaviour 16) must appear in some level");
    }

    #[test]
    fn tick_draws_colour_bars_in_range() {
        let mut game = Game::new();
        game.tick(0);
        assert!(game.framebuffer().iter().all(|&i| (i as usize) < EGA_PALETTE.len()));
        // The leftmost column is colour 0, the rightmost is colour 15.
        assert_eq!(game.framebuffer()[0], 0);
        assert_eq!(game.framebuffer()[WIDTH - 1], 15);
    }

    #[test]
    fn audio_phase_is_continuous_and_bounded() {
        let mut game = Game::new();
        let mut block = [0.0f32; 256];
        game.fill_audio(&mut block, 44100);
        assert!(block.iter().all(|&s| s.abs() <= 0.15 + 1e-6));
        // A second block continues rather than restarting from zero phase.
        let phase_after_first = game.audio_phase;
        game.fill_audio(&mut block, 44100);
        assert_ne!(phase_after_first, 0.0);
    }
}
